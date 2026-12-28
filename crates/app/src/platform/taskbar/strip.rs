//! Janela filha em camadas da faixa (`MonitorDeBarra.Strip`), dica
//! (`MonitorDeBarra.Tip`) e menu nativo de contexto.
//!
//! A janela da faixa é criada diretamente com `parent = Shell_TrayWnd` (nunca
//! `SetParent`), com `WS_CHILD | WS_CLIPSIBLINGS` e `WS_EX_LAYERED | WS_EX_NOACTIVATE`.
//! As mensagens de mouse são repassadas para `host.rs`, que é dono do estado; aqui ficam
//! só os invólucros Win32. Nenhuma chamada síncrona vai para janelas do Explorer.

use monitor_core::config::Language;
use monitor_core::i18n::strings;
use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, HBRUSH, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    EnumChildWindows, EnumWindows, FindWindowW, GWLP_USERDATA, GetClassNameW, GetCursorPos, HMENU,
    IDC_ARROW, IsWindow, LoadCursorW, MENU_ITEM_FLAGS, MF_SEPARATOR, MF_STRING, PostMessageW,
    RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, ULW_ALPHA, UpdateLayeredWindow, WM_NULL, WNDCLASS_STYLES,
    WNDCLASSW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

use crate::platform::taskbar::TaskbarEvent;
use crate::platform::taskbar::host::{HostState, handle_strip_message};

/// Classe da janela filha da faixa.
pub const STRIP_CLASS: &str = "MonitorDeBarra.Strip";
/// Classe da janela da dica (tooltip).
pub const TIP_CLASS: &str = "MonitorDeBarra.Tip";
/// Título das janelas da faixa e da dica (aparece em ferramentas de inspeção).
pub const WINDOW_TITLE: &str = "Monitor de Barra";

/// Identificador do item "Abrir configurações" no menu de contexto.
pub const MENU_OPEN_SETTINGS: usize = 1;
/// Identificador do item "Atualizar agora" no menu de contexto.
pub const MENU_REFRESH_NOW: usize = 2;
/// Identificador do item "Sair" no menu de contexto.
pub const MENU_QUIT: usize = 3;
/// Identificador do item "Redefinir posição" no menu de contexto.
pub const MENU_RESET_POSITION: usize = 4;
/// Rótulos dos itens do menu, na ordem dos identificadores, no idioma escolhido.
pub fn menu_labels(language: Language) -> [&'static str; 4] {
    let t = strings(language);
    [t.open_settings, t.refresh_now, t.exit, t.reset_position]
}

/// Converte o identificador escolhido no menu nativo no evento do backend.
pub fn menu_event(id: usize) -> Option<TaskbarEvent> {
    match id {
        MENU_OPEN_SETTINGS => Some(TaskbarEvent::OpenSettingsRequested),
        MENU_REFRESH_NOW => Some(TaskbarEvent::RefreshRequested),
        MENU_QUIT => Some(TaskbarEvent::QuitRequested),
        MENU_RESET_POSITION => Some(TaskbarEvent::ResetPositionRequested),
        _ => None,
    }
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn module_instance() -> Option<HINSTANCE> {
    unsafe { GetModuleHandleW(None) }
        .ok()
        .map(|module| HINSTANCE(module.0))
}

/// `FindWindowW("Shell_TrayWnd")` validado com `IsWindow`.
pub fn find_taskbar() -> Option<HWND> {
    let taskbar = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
    if taskbar.0.is_null() || !unsafe { IsWindow(Some(taskbar)) }.as_bool() {
        return None;
    }
    Some(taskbar)
}

/// Nome da classe de uma janela (vazio se falhar).
fn window_class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buffer[..len as usize])
    }
}

fn register_class(
    class_name: PCWSTR,
    proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
) -> bool {
    let Some(instance) = module_instance() else {
        return false;
    };
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let class = WNDCLASSW {
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: Default::default(),
        hCursor: cursor,
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: class_name,
    };
    let atom = unsafe { RegisterClassW(&class) };
    if atom != 0 {
        return true;
    }
    if unsafe { GetLastError() } == ERROR_CLASS_ALREADY_EXISTS {
        return true;
    }
    false
}

/// Registra a classe `MonitorDeBarra.Strip` (idempotente no processo).
pub fn register_strip_class() -> bool {
    register_class(w!("MonitorDeBarra.Strip"), strip_proc)
}

/// Registra a classe `MonitorDeBarra.Tip` (idempotente no processo).
pub fn register_tip_class() -> bool {
    register_class(w!("MonitorDeBarra.Tip"), tip_proc)
}

/// Cria a janela filha em camadas com `parent = taskbar` e guarda o estado em `GWLP_USERDATA`.
pub fn create_strip(taskbar: HWND, state_ptr: isize) -> windows::core::Result<HWND> {
    let Some(instance) = module_instance() else {
        return Err(windows::core::Error::from_thread());
    };
    let title = to_wide(WINDOW_TITLE);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE,
            w!("MonitorDeBarra.Strip"),
            PCWSTR(title.as_ptr()),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(taskbar),
            None,
            Some(instance),
            None,
        )
    }?;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
    }
    Ok(hwnd)
}

/// Cria a janela da dica (camadas, topmost, sem ativação, oculta).
pub fn create_tip() -> windows::core::Result<HWND> {
    let Some(instance) = module_instance() else {
        return Err(windows::core::Error::from_thread());
    };
    let title = to_wide(WINDOW_TITLE);
    unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("MonitorDeBarra.Tip"),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

/// Destrói uma janela criada por esta thread, se ainda existir.
pub fn destroy_window(hwnd: HWND) {
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

struct OrphanSearch {
    class_name: &'static str,
}

unsafe extern "system" fn orphan_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let search = unsafe { &*(lparam.0 as *const OrphanSearch) };
    if window_class(hwnd).eq_ignore_ascii_case(search.class_name) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    BOOL(1)
}

/// Destrói janelas `MonitorDeBarra.Strip` órfãs filhas da barra atual.
pub fn destroy_orphans(taskbar: HWND) {
    let search = OrphanSearch {
        class_name: STRIP_CLASS,
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(taskbar),
            Some(orphan_proc),
            LPARAM(&search as *const OrphanSearch as isize),
        );
    }
}

unsafe extern "system" fn top_level_orphan_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let class_name = unsafe { &*(lparam.0 as *const &'static str) };
    if window_class(hwnd).eq_ignore_ascii_case(class_name) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    BOOL(1)
}

/// Destrói janelas `MonitorDeBarra.Tip` órfãs de topo (após reinício do Explorer).
pub fn destroy_orphan_tips() {
    let class_name: &'static str = TIP_CLASS;
    unsafe {
        let _ = EnumWindows(
            Some(top_level_orphan_proc),
            LPARAM(&class_name as *const &'static str as isize),
        );
    }
}

/// Publica um DIB pré-multiplicado na janela em camadas com `UpdateLayeredWindow`.
pub fn update_layered(
    hwnd: HWND,
    hdc: HDC,
    destination: POINT,
    size: SIZE,
) -> windows::core::Result<()> {
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let source = POINT { x: 0, y: 0 };
    unsafe {
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&destination),
            Some(&size),
            Some(hdc),
            Some(&source),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        )
    }
}

/// Abre o menu de contexto nativo e devolve o evento escolhido.
///
/// Bloqueia em `TrackPopupMenuEx` (laço modal do Windows, que continua despachando
/// mensagens para as janelas desta thread). Quem chama não pode manter empréstimo
/// mutável do estado enquanto espera.
pub fn show_context_menu(owner: HWND, language: Language) -> Option<TaskbarEvent> {
    let labels = menu_labels(language);
    unsafe {
        let menu: HMENU = CreatePopupMenu().ok()?;
        append_item(menu, MF_STRING, MENU_OPEN_SETTINGS, labels[0]);
        append_item(menu, MF_STRING, MENU_REFRESH_NOW, labels[1]);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        append_item(menu, MF_STRING, MENU_RESET_POSITION, labels[3]);
        append_item(menu, MF_STRING, MENU_QUIT, labels[2]);

        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(owner);

        let flags = TPM_RETURNCMD.0 | TPM_NONOTIFY.0 | TPM_RIGHTBUTTON.0;
        let chosen = TrackPopupMenuEx(menu, flags, point.x, point.y, owner, None).0 as usize;
        // Documentado pela Microsoft: garante que o menu feche ao clicar fora.
        let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        menu_event(chosen)
    }
}

unsafe fn append_item(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
    let wide = to_wide(text);
    unsafe {
        let _ = AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()));
    }
}

unsafe extern "system" fn strip_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state =
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(hwnd, GWLP_USERDATA) }
            as *mut HostState;
    if state.is_null() {
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    }
    unsafe { handle_strip_message(state, hwnd, message, wparam, lparam) }
}

unsafe extern "system" fn tip_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::domain::{IndicatorKind, PlacementMode};

    #[test]
    fn menu_items_map_to_backend_events() {
        assert_eq!(
            menu_event(MENU_OPEN_SETTINGS),
            Some(TaskbarEvent::OpenSettingsRequested)
        );
        assert_eq!(
            menu_event(MENU_REFRESH_NOW),
            Some(TaskbarEvent::RefreshRequested)
        );
        assert_eq!(menu_event(MENU_QUIT), Some(TaskbarEvent::QuitRequested));
        assert_eq!(
            menu_event(MENU_RESET_POSITION),
            Some(TaskbarEvent::ResetPositionRequested)
        );
        assert_eq!(menu_event(0), None);
        assert_eq!(menu_event(5), None);
        assert_eq!(menu_event(usize::MAX), None);
    }

    #[test]
    fn menu_labels_follow_language() {
        assert_eq!(MENU_OPEN_SETTINGS, 1);
        assert_eq!(MENU_REFRESH_NOW, 2);
        assert_eq!(MENU_QUIT, 3);
        assert_eq!(MENU_RESET_POSITION, 4);
        assert_eq!(
            menu_labels(Language::English),
            ["Open settings", "Refresh now", "Exit", "Reset position"]
        );
        assert_eq!(
            menu_labels(Language::PortugueseBrazil),
            [
                "Abrir configurações",
                "Atualizar agora",
                "Sair",
                "Redefinir posição"
            ]
        );
    }

    #[test]
    fn taskbar_event_variants_are_comparable() {
        let events = [
            TaskbarEvent::PlacementChanged(PlacementMode::Hidden),
            TaskbarEvent::SegmentClicked(IndicatorKind::Gpu),
            TaskbarEvent::OpenSettingsRequested,
            TaskbarEvent::RefreshRequested,
            TaskbarEvent::QuitRequested,
            TaskbarEvent::HoverChanged(Some(IndicatorKind::Cpu)),
            TaskbarEvent::HoverChanged(None),
            TaskbarEvent::PositionChanged {
                monitor: "\\\\.\\DISPLAY2".into(),
                gap_dip: 240,
            },
            TaskbarEvent::ResetPositionRequested,
            TaskbarEvent::DisplayChanged,
            TaskbarEvent::Resumed,
        ];
        assert_eq!(
            events[0],
            TaskbarEvent::PlacementChanged(PlacementMode::Hidden)
        );
        assert_ne!(
            events[0],
            TaskbarEvent::PlacementChanged(PlacementMode::Full)
        );
        assert_ne!(events[1], TaskbarEvent::SegmentClicked(IndicatorKind::Cpu));
        assert_eq!(events[6], TaskbarEvent::HoverChanged(None));
        assert_eq!(
            events[7],
            TaskbarEvent::PositionChanged {
                monitor: "\\\\.\\DISPLAY2".into(),
                gap_dip: 240,
            }
        );
        assert_ne!(
            events[7],
            TaskbarEvent::PositionChanged {
                monitor: "\\\\.\\DISPLAY2".into(),
                gap_dip: 241,
            }
        );
        assert_ne!(
            events[7],
            TaskbarEvent::PositionChanged {
                monitor: "\\\\.\\DISPLAY1".into(),
                gap_dip: 240,
            }
        );
        assert_eq!(events[8], TaskbarEvent::ResetPositionRequested);
        assert_ne!(events[8], TaskbarEvent::DisplayChanged);
        assert_eq!(events[9], TaskbarEvent::DisplayChanged);
        assert_ne!(events[9], TaskbarEvent::Resumed);
        assert_eq!(events[10], TaskbarEvent::Resumed);
    }
}
