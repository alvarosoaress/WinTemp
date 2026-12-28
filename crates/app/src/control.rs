//! Janela oculta de controle, laço de mensagens e ligação entre bandeja, coordenador e painel.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use monitor_core::ui_ipc::{AppSnapshot, PanelTab};
use windows::Win32::Foundation::{GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW,
    GetWindowLongPtrW, IDC_ARROW, IDI_APPLICATION, LoadCursorW, LoadIconW, MSG, PostMessageW,
    PostQuitMessage, RegisterClassW, SW_HIDE, SetWindowLongPtrW, ShowWindow, TranslateMessage,
    WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WNDCLASS_STYLES, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::PCWSTR;

use crate::backend::{self, BackendOptions, BackendRuntime};
use crate::platform::panel::{PanelController, PanelEvent};
use crate::tray::{Tray, TrayAction};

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
}

impl ControlState {
    fn drain_control(&mut self, hwnd: HWND) {
        let mut quit = false;
        while let Ok(message) = self.control_rx.try_recv() {
            match message {
                ControlMsg::Snapshot(snapshot) => {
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

    let tray = match Tray::new(hwnd) {
        Ok(tray) => tray,
        Err(error) => {
            drop(backend);
            panel.shutdown();
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(error.into());
        }
    };

    let state = Box::new(ControlState {
        panel,
        tray,
        backend,
        control_rx,
        last_snapshot: None,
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

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_APP_OPEN_PANEL => {
            if let Some(state) = state(hwnd) {
                state.panel.open(PanelTab::Panel);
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
            if let Some(state) = state(hwnd) {
                match state.tray.on_callback(lparam) {
                    Some(TrayAction::OpenPanel) => state.panel.open(PanelTab::Panel),
                    Some(TrayAction::RefreshNow) => {
                        // A Task 11 troca a bandeja e liga este item ao coordenador.
                        crate::debug_log("bandeja: Atualizar agora (a ligar na Task 11)");
                    }
                    Some(TrayAction::Exit) => unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    },
                    None => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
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
