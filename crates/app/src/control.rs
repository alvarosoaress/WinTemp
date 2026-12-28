//! Janela oculta de controle, laço de mensagens e ligação entre bandeja, coordenador e painel.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use monitor_core::ui_ipc::AppSnapshot;
use windows::Win32::Foundation::{GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EndMenu, GWLP_USERDATA,
    GetMessageW, GetWindowLongPtrW, IDC_ARROW, IDI_APPLICATION, LoadCursorW, LoadIconW, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_HIDE,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DESTROY,
    WNDCLASS_STYLES, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, w};

use crate::backend::{self, BackendEvent, BackendOptions, BackendRuntime};
use crate::platform::panel::{PanelController, PanelEvent};
use crate::tray::{Tray, TrayCallback, run_menu};

/// Nome da janela oculta de controle (também usado pela instância única).
pub const CONTROL_CLASS_NAME: &str = "MonitorDeBarra.Control";

/// Segunda instância pediu para abrir o painel.
pub const WM_APP_OPEN_PANEL: u32 = WM_APP + 1;
/// Callback do ícone da bandeja.
pub const WM_APP_TRAY: u32 = WM_APP + 2;
/// Chegou `ControlMsg` do coordenador para a thread de controle.
pub const WM_APP_CONTROL_MSG: u32 = WM_APP + 3;

const WINDOW_TITLE: &str = "Monitor de Barra";
const UI_EXE_NAME: &str = "monitor-de-barra-ui.exe";

/// Mensagens do coordenador para a thread de controle.
#[derive(Debug)]
pub enum ControlMsg {
    /// Snapshot novo para a bandeja e o estado da janela.
    Snapshot(Box<AppSnapshot>),
    /// Encerrar o aplicativo (menu da faixa ou Sair).
    Quit,
}

/// Avisa a janela de controle sem bloquear o coordenador.
#[derive(Debug, Clone)]
pub struct ControlNotifier {
    tx: Sender<ControlMsg>,
    hwnd: isize,
}

impl ControlNotifier {
    pub fn new(tx: Sender<ControlMsg>, hwnd: isize) -> Self {
        Self { tx, hwnd }
    }

    pub fn send(&self, message: ControlMsg) {
        if self.tx.send(message).is_ok() && self.hwnd != 0 {
            let hwnd = HWND(self.hwnd as *mut c_void);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_CONTROL_MSG, WPARAM(0), LPARAM(0));
            }
        }
    }
}

struct ControlState {
    panel: Arc<PanelController>,
    tray: Tray,
    backend: BackendRuntime,
    control_rx: Receiver<ControlMsg>,
    last_snapshot: Option<Box<AppSnapshot>>,
    /// Profundidade de menus nativos modais abertos (`TrackPopupMenuEx`).
    modal_depth: u32,
    /// `WM_CLOSE` chegou durante um menu modal; destruir quando o último retornar.
    pending_close: bool,
    /// Mensagem registrada `TaskbarCreated` (0 se o registro falhou).
    taskbar_created: u32,
}

impl ControlState {
    fn drain_control(&mut self, hwnd: HWND) {
        let mut quit = false;
        while let Ok(message) = self.control_rx.try_recv() {
            match message {
                ControlMsg::Snapshot(snapshot) => {
                    // Mantém a bandeja sincronizada com o último snapshot (inclui o
                    // menu marcável e o plano de ícones).
                    self.tray.apply(&snapshot);
                    let changed = self.last_snapshot.as_ref().is_none_or(|previous| {
                        previous.save_status != snapshot.save_status
                            || previous.placement_mode != snapshot.placement_mode
                    });
                    if changed {
                        crate::debug_log("controle: snapshot atualizado");
                    }
                    self.last_snapshot = Some(snapshot);
                }
                ControlMsg::Quit => quit = true,
            }
        }
        if quit {
            // Posta (não chama DestroyWindow direto): se houver menu modal, o
            // WM_CLOSE será tratado com adiamento seguro pelo laço de mensagens.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Cria a janela oculta, registra a bandeja, sobe o coordenador e o controlador do painel.
///
/// Com `silent = false` (sem `--hidden` nem `--autostart`), abre o painel depois de criar a janela.
pub fn run(silent: bool) -> Result<(), crate::AppError> {
    let module = unsafe { GetModuleHandleW(None) }?;
    let instance = HINSTANCE(module.0);
    let class_name = to_wide(CONTROL_CLASS_NAME);
    let title = to_wide(WINDOW_TITLE);

    let class_icon = unsafe { LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1))) }
        .or_else(|_| unsafe { LoadIconW(None, IDI_APPLICATION) })
        .unwrap_or_default();
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }?;

    let window_class = WNDCLASSW {
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: class_icon,
        hCursor: cursor,
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(class_name.as_ptr()),
    };
    let atom = unsafe { RegisterClassW(&window_class) };
    if atom == 0 {
        let error = unsafe { GetLastError() };
        if error != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS {
            return Err(crate::AppError::Message(format!(
                "RegisterClassW falhou: {}",
                windows::core::Error::from(error)
            )));
        }
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }?;
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };

    let ui_exe = ui_executable_path()?;
    let (panel_tx, panel_rx) = mpsc::channel::<PanelEvent>();
    let panel = match PanelController::start(&ui_exe, panel_tx) {
        Ok(panel) => Arc::new(panel),
        Err(error) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(error.into());
        }
    };

    let (control_tx, control_rx) = mpsc::channel::<ControlMsg>();
    let notifier = ControlNotifier::new(control_tx, hwnd.0 as isize);
    let backend = match backend::spawn(BackendOptions {
        config_dir: crate::config_dir(),
        panel: Arc::clone(&panel),
        panel_events: panel_rx,
        control: notifier,
        fake: crate::is_fake_mode(),
    }) {
        Ok(backend) => backend,
        Err(error) => {
            panel.shutdown();
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(crate::AppError::Message(format!(
                "falha ao iniciar o coordenador: {error}"
            )));
        }
    };

    let state = Box::new(ControlState {
        panel,
        tray: Tray::new(hwnd),
        backend,
        control_rx,
        last_snapshot: None,
        modal_depth: 0,
        pending_close: false,
        taskbar_created,
    });
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        // Janela 0x0, oculta, usada só para receber mensagens.
        let _ = ShowWindow(hwnd, SW_HIDE);
    }

    if !silent {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_OPEN_PANEL, WPARAM(0), LPARAM(0));
        }
    }

    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    Ok(())
}

fn ui_executable_path() -> Result<PathBuf, crate::AppError> {
    let current = std::env::current_exe()?;
    let directory = current.parent().ok_or_else(|| {
        crate::AppError::Message(format!(
            "não foi possível descobrir a pasta do executável: {}",
            current.display()
        ))
    })?;
    Ok(directory.join(UI_EXE_NAME))
}

fn state(hwnd: HWND) -> Option<&'static ControlState> {
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const ControlState;
    if pointer.is_null() {
        None
    } else {
        Some(unsafe { &*pointer })
    }
}

fn state_mut(hwnd: HWND) -> Option<&'static mut ControlState> {
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ControlState;
    if pointer.is_null() {
        None
    } else {
        Some(unsafe { &mut *pointer })
    }
}

/// Trata `WM_APP_TRAY` sem manter empréstimo de `ControlState` durante o menu modal.
///
/// `TrackPopupMenuEx` despacha mensagens da thread (inclusive `WM_APP_CONTROL_MSG` e
/// `WM_CLOSE`). O estado é emprestado só antes/depois do menu; se um `WM_CLOSE` chegar
/// durante o menu, `close_or_defer` marca `pending_close` e encerra o menu, e a janela
/// só é destruída depois que o último `run_menu` retorna e o empréstimo termina.
unsafe fn handle_tray_callback(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    let callback = match state_mut(hwnd) {
        Some(state) => state.tray.on_callback(wparam, lparam),
        None => TrayCallback::None,
    };
    let mut destroy_now = false;
    let mut closing = false;
    let chosen = match callback {
        TrayCallback::None => None,
        TrayCallback::Command(command) => Some(command),
        TrayCallback::ShowMenu(menu) => {
            if let Some(state) = state_mut(hwnd) {
                state.modal_depth = state.modal_depth.saturating_add(1);
            }
            // Sem empréstimo de `ControlState` durante o laço modal.
            let chosen = run_menu(menu);
            if let Some(state) = state_mut(hwnd) {
                state.modal_depth = state.modal_depth.saturating_sub(1);
                if state.modal_depth == 0 && state.pending_close {
                    state.pending_close = false;
                    destroy_now = true;
                }
                closing = state.pending_close;
            }
            chosen
        }
    };
    if destroy_now {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    }
    if closing {
        return;
    }
    if let Some(command) = chosen
        && let Some(state) = state(hwnd)
    {
        let _ = state
            .backend
            .handle()
            .send(BackendEvent::TrayCommand(command));
    }
}

/// Fecha a janela agora, ou adia até o menu modal retornar.
unsafe fn close_or_defer(hwnd: HWND) {
    let mut destroy_now = true;
    let mut end_menu = false;
    if let Some(state) = state_mut(hwnd)
        && state.modal_depth > 0
    {
        state.pending_close = true;
        destroy_now = false;
        end_menu = true;
    }
    if end_menu {
        unsafe {
            let _ = EndMenu();
        }
    }
    if destroy_now {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Explorer reiniciou: recria os ícones do plano atual.
    if let Some(state) = state(hwnd) {
        let taskbar_created = state.taskbar_created;
        if taskbar_created != 0 && message == taskbar_created {
            if let Some(state) = state_mut(hwnd) {
                state.tray.re_add_all();
            }
            return LRESULT(0);
        }
    }
    match message {
        WM_APP_OPEN_PANEL => {
            if let Some(state) = state(hwnd) {
                // Abertura padrão (início ou segunda instância): sem `--tab`, o
                // painel escolhe Clima na primeira execução e Painel depois.
                state.panel.open(None);
            }
            LRESULT(0)
        }
        WM_APP_CONTROL_MSG => {
            if let Some(state) = state_mut(hwnd) {
                state.drain_control(hwnd);
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            unsafe {
                handle_tray_callback(hwnd, wparam, lparam);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                close_or_defer(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ControlState;
            if !pointer.is_null() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    let mut state = Box::from_raw(pointer);
                    // Coordenador primeiro (ele também pede o encerramento do painel).
                    state.backend.shutdown();
                    state.panel.shutdown();
                    // Dropar `state` remove os ícones da bandeja e destrói os HICONs.
                    drop(state);
                }
            }
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
