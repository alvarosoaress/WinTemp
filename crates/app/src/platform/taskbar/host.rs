//! Thread da barra: janela oculta `MonitorDeBarra.Host`, worker UIA, histerese de
//! colocação, janela da faixa, dica e interação.
//!
//! Regras da thread:
//! - nunca chama UIA, rede, driver ou disco (só o registro de tema em mudança/arranque);
//! - nunca usa `SendMessageW` para janelas de outro processo nem chamadas síncronas ao
//!   Explorer (`FindWindowW`, `EnumChildWindows`/`DestroyWindow` em janela própria e
//!   `PostMessageW` para si mesma são permitidos);
//! - nunca bloqueia no backend: eventos saem por canal `std::sync::mpsc` sem espera.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use monitor_core::domain::{IndicatorKind, PlacementMode};
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetMessageW,
    GetParent, GetWindowLongPtrW, HWND_TOP, IDC_ARROW, KillTimer, LoadCursorW, MSG,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
    WM_APP, WM_CLOSE, WM_DESTROY, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_THEMECHANGED, WM_TIMER,
    WNDCLASS_STYLES, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

use crate::platform::taskbar::TaskbarEvent;
use crate::platform::taskbar::placement::{
    Placement, PlacementInput, PlacementStabilizer, Size, place,
};
use crate::platform::taskbar::probe::{GeometrySnapshot, ProbeHandle, spawn_probe};
use crate::platform::taskbar::strip;
use crate::render::StripRender;
use crate::render::strip_view::{BarTheme, StripLayout, StripModel};

/// Classe da janela oculta que recebe mensagens da barra (TaskbarCreated, timer, energia).
pub const HOST_CLASS: &str = "MonitorDeBarra.Host";

/// `WM_APP` da thread da barra: drena comandos do canal.
const WM_APP_COMMAND: u32 = WM_APP + 40;
/// `WM_APP` da thread da barra: há snapshot novo no slot compartilhado.
const WM_APP_SNAPSHOT: u32 = WM_APP + 41;

const TIMER_TICK: usize = 1;
const TIMER_RESUME: usize = 2;

/// `WM_MOUSELEAVE` (0x02A3); o windows-rs só expõe o valor em `UI::Controls`.
const WM_MOUSELEAVE: u32 = 675;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;

/// Intervalo do timer de validação da janela e de posição, em milissegundos.
const TICK_INTERVAL_MS: u32 = 1000;
/// Espera após retomada de energia antes de forçar novo snapshot, em milissegundos.
const RESUME_DELAY_MS: u32 = 2000;
/// Idade máxima de um snapshot aceita como geometria válida, em milissegundos.
const SNAPSHOT_MAX_AGE_MS: u64 = 4000;
/// Tempo contínuo sem posição válida para esconder a faixa, em milissegundos.
const NO_POSITION_HIDE_MS: u64 = 3000;

const THEME_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const THEME_VALUE: PCWSTR = w!("SystemUsesLightTheme");

/// Lê `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\SystemUsesLightTheme`.
///
/// Ausência ou erro vira `false` (barra escura, padrão do Windows 11).
pub fn system_uses_light_theme() -> bool {
    let mut data: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            THEME_KEY,
            THEME_VALUE,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    status == ERROR_SUCCESS && data != 0
}

enum HostCommand {
    SetModel(StripModel),
    SetThemeBar(bool),
    RefreshProbe,
    SetTrayOnly(bool),
    Shutdown,
}

/// Controle da thread da barra.
///
/// Os métodos só enfileiram comandos e acordam a janela oculta com
/// `PostMessageW(WM_APP_COMMAND)`; nunca bloqueiam no backend.
pub struct TaskbarHandle {
    host_hwnd: isize,
    commands: Sender<HostCommand>,
    thread: Option<JoinHandle<()>>,
}

impl TaskbarHandle {
    /// Sobe a thread da barra e devolve o controle assim que a janela oculta existe.
    pub fn spawn(backend_tx: Sender<TaskbarEvent>) -> Self {
        let (command_tx, command_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<isize>(1);
        let thread = thread::Builder::new()
            .name("monitor-taskbar-host".to_owned())
            .spawn(move || host_thread(backend_tx, command_rx, ready_tx))
            .map_err(|error| {
                crate::debug_log(&format!("faixa: falha ao criar thread da barra: {error}"));
            })
            .ok();
        let host_hwnd = if thread.is_some() {
            ready_rx.recv().unwrap_or(0)
        } else {
            0
        };
        Self {
            host_hwnd,
            commands: command_tx,
            thread,
        }
    }

    /// Define os segmentos exibidos na faixa (substitui o modelo inteiro).
    pub fn set_model(&self, model: StripModel) {
        self.post(HostCommand::SetModel(model));
    }

    /// Atualiza o tema da barra (`true` = barra clara, `SystemUsesLightTheme`).
    pub fn set_theme_bar(&self, light: bool) {
        self.post(HostCommand::SetThemeBar(light));
    }

    /// Força um snapshot UIA imediato no worker.
    pub fn refresh_probe(&self) {
        self.post(HostCommand::RefreshProbe);
    }

    /// Modo manual "Ícones da bandeja": `true` força `Hidden` na hora e mantém o
    /// probe em 5 s; `false` solta a histerese normal.
    pub fn set_tray_only(&self, tray_only: bool) {
        self.post(HostCommand::SetTrayOnly(tray_only));
    }

    /// Encerra a thread da barra, destrói a faixa e a dica e espera a thread terminar.
    pub fn shutdown(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        if self.host_hwnd != 0 {
            let _ = self.commands.send(HostCommand::Shutdown);
            post_command_message(self.host_hwnd);
        }
        let _ = thread.join();
        self.host_hwnd = 0;
    }

    fn post(&self, command: HostCommand) {
        if self.host_hwnd == 0 {
            return;
        }
        if self.commands.send(command).is_ok() {
            post_command_message(self.host_hwnd);
        }
    }
}

impl Drop for TaskbarHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn post_command_message(host_hwnd: isize) {
    let hwnd = HWND(host_hwnd as *mut c_void);
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_COMMAND, WPARAM(0), LPARAM(0));
    }
}

pub(crate) struct HostState {
    host: HWND,
    commands: Receiver<HostCommand>,
    backend: Sender<TaskbarEvent>,
    probe: Option<ProbeHandle>,
    snapshots: Arc<Mutex<Option<GeometrySnapshot>>>,
    renderer: Option<StripRender>,
    strip: Option<HWND>,
    tip: Option<HWND>,
    taskbar: Option<HWND>,
    taskbar_created: u32,
    model: StripModel,
    theme: BarTheme,
    scale: f32,
    measured: Option<(Size, Size)>,
    layout: Option<StripLayout>,
    stabilizer: PlacementStabilizer,
    mode: PlacementMode,
    reported: PlacementMode,
    placement: Placement,
    has_placement: bool,
    tray_only: bool,
    force_next: bool,
    /// Início do período contínuo sem snapshot fresco (para esconder após 3 s).
    no_position_since: Option<u64>,
    started: Instant,
    hovered: Option<usize>,
    hovered_kind: Option<IndicatorKind>,
    tracking_mouse: bool,
    suspended: bool,
    dirty: bool,
    window_rect: Option<(i32, i32, i32, i32)>,
    painted_size: Option<(i32, i32)>,
}

fn hidden_placement() -> Placement {
    Placement {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        mode: PlacementMode::Hidden,
    }
}

fn mouse_position(lparam: LPARAM) -> (i32, i32) {
    let raw = lparam.0 as u32;
    let x = (raw & 0xFFFF) as i16 as i32;
    let y = ((raw >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn module_instance() -> Option<HINSTANCE> {
    unsafe { GetModuleHandleW(None) }
        .ok()
        .map(|module| HINSTANCE(module.0))
}

fn register_host_class() -> bool {
    let Some(instance) = module_instance() else {
        return false;
    };
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let class = WNDCLASSW {
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(host_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: Default::default(),
        hCursor: cursor,
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: w!("MonitorDeBarra.Host"),
    };
    let atom = unsafe { RegisterClassW(&class) };
    atom != 0 || unsafe { GetLastError() } == ERROR_CLASS_ALREADY_EXISTS
}

fn create_host_window() -> windows::core::Result<HWND> {
    let Some(instance) = module_instance() else {
        return Err(windows::core::Error::from_thread());
    };
    let title = "Monitor de Barra\0".encode_utf16().collect::<Vec<u16>>();
    unsafe {
        CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            w!("MonitorDeBarra.Host"),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED,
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

fn host_thread(
    backend: Sender<TaskbarEvent>,
    commands: Receiver<HostCommand>,
    ready: SyncSender<isize>,
) {
    // DPI: melhor esforço; num processo que já criou janelas antes (Task 11), a chamada
    // falha sem efeito e o processo continua com a consciência de DPI que já tinha.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    if !register_host_class() {
        crate::debug_log("faixa: RegisterClassW(MonitorDeBarra.Host) falhou");
        let _ = ready.send(0);
        return;
    }
    let host = match create_host_window() {
        Ok(host) => host,
        Err(error) => {
            crate::debug_log(&format!("faixa: CreateWindowExW(Host) falhou: {error}"));
            let _ = ready.send(0);
            return;
        }
    };
    unsafe {
        let _ = ShowWindow(host, SW_HIDE);
    }

    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if !strip::register_strip_class() {
        crate::debug_log("faixa: RegisterClassW(MonitorDeBarra.Strip) falhou");
    }
    if !strip::register_tip_class() {
        crate::debug_log("faixa: RegisterClassW(MonitorDeBarra.Tip) falhou");
    }

    let renderer = match StripRender::new() {
        Ok(renderer) => Some(renderer),
        Err(error) => {
            crate::debug_log(&format!(
                "faixa: Direct2D/DirectWrite indisponível: {error}"
            ));
            None
        }
    };
    let snapshots: Arc<Mutex<Option<GeometrySnapshot>>> = Arc::new(Mutex::new(None));
    let sink_snapshots = Arc::clone(&snapshots);
    let state = HostState {
        host,
        commands,
        backend,
        probe: None,
        snapshots,
        renderer,
        strip: None,
        tip: None,
        taskbar: strip::find_taskbar(),
        taskbar_created,
        model: StripModel::empty(),
        theme: BarTheme::from_light(system_uses_light_theme()),
        scale: 1.0,
        measured: None,
        layout: None,
        stabilizer: PlacementStabilizer::new(PlacementMode::Hidden),
        mode: PlacementMode::Hidden,
        reported: PlacementMode::Hidden,
        placement: hidden_placement(),
        has_placement: false,
        tray_only: false,
        // O primeiro snapshot válido posiciona a faixa na hora; a histerese de retorno
        // (3 snapshots/10 s) vale depois de um Hidden estabilizado.
        force_next: true,
        no_position_since: None,
        started: Instant::now(),
        hovered: None,
        hovered_kind: None,
        tracking_mouse: false,
        suspended: false,
        dirty: true,
        window_rect: None,
        painted_size: None,
    };
    let mut state = Box::new(state);
    if state.taskbar.is_some() {
        let _ = state.ensure_strip();
    }
    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(host, GWLP_USERDATA, state_ptr as isize);
    }

    // Worker UIA: escreve no slot mais recente e acorda a thread da barra por PostMessageW.
    let host_raw = host.0 as isize;
    let probe = spawn_probe(move |snapshot| {
        if let Ok(mut slot) = sink_snapshots.lock() {
            *slot = Some(snapshot);
        }
        let hwnd = HWND(host_raw as *mut c_void);
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_APP_SNAPSHOT, WPARAM(0), LPARAM(0));
        }
    });
    if let Some(state) = unsafe { state_ptr.as_mut() } {
        state.probe = Some(probe);
        // Começa oculto: probe em fallback (5 s). O primeiro snapshot é imediato.
        if let Some(probe) = &state.probe {
            probe.set_active(false);
        }
    }
    unsafe {
        SetTimer(Some(host), TIMER_TICK, TICK_INTERVAL_MS, None);
    }
    let _ = ready.send(host.0 as isize);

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
}

unsafe extern "system" fn host_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut HostState;

    if message == WM_APP_COMMAND {
        let mut shutdown = false;
        if let Some(state) = unsafe { ptr.as_mut() } {
            shutdown = state.drain_commands();
        }
        if shutdown {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        return LRESULT(0);
    }
    if message == WM_APP_SNAPSHOT {
        if let Some(state) = unsafe { ptr.as_mut() } {
            state.on_snapshot_available();
        }
        return LRESULT(0);
    }
    if message == WM_TIMER {
        if let Some(state) = unsafe { ptr.as_mut() } {
            match wparam.0 {
                TIMER_TICK => state.on_tick(),
                TIMER_RESUME => state.on_resume_timer(),
                _ => {}
            }
        }
        return LRESULT(0);
    }
    if message == WM_POWERBROADCAST {
        if let Some(state) = unsafe { ptr.as_mut() }
            && state.on_power(wparam.0 as u32)
        {
            return LRESULT(1);
        }
        return LRESULT(0);
    }
    if message == WM_SETTINGCHANGE || message == WM_THEMECHANGED {
        if let Some(state) = unsafe { ptr.as_mut() } {
            state.on_system_theme_message();
        }
        return LRESULT(0);
    }
    if message == WM_CLOSE {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return LRESULT(0);
    }
    if message == WM_DESTROY {
        unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HostState;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let mut state = Box::from_raw(ptr);
                state.cleanup();
                drop(state);
            }
            PostQuitMessage(0);
        }
        return LRESULT(0);
    }
    if !ptr.is_null() && message != 0 {
        let created = unsafe { (*ptr).taskbar_created };
        if message == created {
            if let Some(state) = unsafe { ptr.as_mut() } {
                state.on_taskbar_created();
            }
            return LRESULT(0);
        }
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Mensagens de mouse repassadas pela janela da faixa (`strip_proc`).
///
/// Para o menu de contexto, o empréstimo do estado termina antes de
/// `TrackPopupMenuEx` (que roda laço modal) e é retomado depois.
pub(crate) unsafe fn handle_strip_message(
    state_ptr: *mut HostState,
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let _ = wparam;
    match message {
        WM_MOUSEMOVE => {
            if let Some(state) = unsafe { state_ptr.as_mut() } {
                state.on_mouse_move(hwnd, lparam);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(state) = unsafe { state_ptr.as_mut() } {
                state.on_mouse_leave();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(state) = unsafe { state_ptr.as_mut() } {
                state.on_left_button_up(lparam);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let owner = match unsafe { state_ptr.as_mut() } {
                Some(state) => {
                    state.before_context_menu();
                    Some(state.host)
                }
                None => None,
            };
            if let Some(owner) = owner
                && let Some(event) = strip::show_context_menu(owner)
                && let Some(state) = unsafe { state_ptr.as_mut() }
            {
                state.send_event(event);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

impl HostState {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }

    fn send_event(&self, event: TaskbarEvent) {
        let _ = self.backend.send(event);
    }

    fn destroy_strip_and_tip(&mut self) {
        if let Some(tip) = self.tip.take() {
            strip::destroy_window(tip);
        }
        if let Some(strip_hwnd) = self.strip.take() {
            strip::destroy_window(strip_hwnd);
        }
        self.window_rect = None;
        self.painted_size = None;
        self.layout = None;
    }

    fn cleanup(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.host), TIMER_TICK);
            let _ = KillTimer(Some(self.host), TIMER_RESUME);
        }
        self.destroy_strip_and_tip();
        // Junta o worker UIA antes de soltar o renderer (COM/Direct2D).
        self.probe = None;
        self.renderer = None;
        if let Ok(mut slot) = self.snapshots.lock() {
            *slot = None;
        }
    }

    fn drain_commands(&mut self) -> bool {
        loop {
            match self.commands.try_recv() {
                Ok(HostCommand::SetModel(model)) => self.apply_model(model),
                Ok(HostCommand::SetThemeBar(light)) => {
                    self.apply_theme(BarTheme::from_light(light))
                }
                Ok(HostCommand::RefreshProbe) => {
                    if let Some(probe) = &self.probe {
                        probe.wake();
                    }
                }
                Ok(HostCommand::SetTrayOnly(tray_only)) => self.set_tray_only(tray_only),
                Ok(HostCommand::Shutdown) => return true,
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    fn apply_model(&mut self, model: StripModel) {
        if model == self.model {
            return;
        }
        self.model = model;
        self.measured = None;
        self.dirty = true;
        // Hover pode ter mudado de tipo ou deixado de existir.
        if let Some(index) = self.hovered {
            let kind = self.model.kind_at(index);
            if kind.is_none() || kind != self.hovered_kind {
                self.hovered = None;
                if self.hovered_kind.take().is_some() {
                    self.send_event(TaskbarEvent::HoverChanged(None));
                }
                self.hide_tip();
            }
        }
        let now = self.now_ms();
        self.evaluate(now);
        if self.hovered.is_some() {
            self.update_tooltip();
        }
    }

    fn apply_theme(&mut self, theme: BarTheme) {
        if theme == self.theme {
            return;
        }
        self.theme = theme;
        self.dirty = true;
        self.hide_tip();
        let now = self.now_ms();
        self.evaluate(now);
    }

    fn set_tray_only(&mut self, tray_only: bool) {
        if self.tray_only == tray_only {
            return;
        }
        self.tray_only = tray_only;
        // O modo manual sempre usa a histerese normal: nem o arranque/troca de barra
        // pode saltar a recuperação de 3 snapshots em 10 s ao soltar o TrayOnly.
        self.force_next = false;
        if tray_only {
            self.stabilizer.force(PlacementMode::Hidden);
        } else if let Some(probe) = &self.probe {
            // Volta a histerese normal: pede um snapshot já e continua em 5 s até recuperar.
            probe.set_active(false);
            probe.wake();
        }
        let now = self.now_ms();
        self.evaluate(now);
    }

    fn ensure_strip(&mut self) -> bool {
        let Some(taskbar) = self.taskbar else {
            return false;
        };
        if let Some(strip_hwnd) = self.strip {
            let alive = unsafe { is_window_alive(strip_hwnd) };
            let parent = if alive {
                unsafe { GetParent(strip_hwnd) }.ok()
            } else {
                None
            };
            if alive && parent == Some(taskbar) {
                return true;
            }
            if alive {
                strip::destroy_window(strip_hwnd);
            }
            self.strip = None;
            self.window_rect = None;
            self.painted_size = None;
            self.layout = None;
            self.dirty = true;
            self.clear_hover();
        }
        let state_ptr = self as *mut HostState as isize;
        match strip::create_strip(taskbar, state_ptr) {
            Ok(hwnd) => {
                self.strip = Some(hwnd);
                self.window_rect = None;
                self.painted_size = None;
                self.dirty = true;
                true
            }
            Err(error) => {
                crate::debug_log(&format!("faixa: CreateWindowExW(Strip) falhou: {error}"));
                false
            }
        }
    }

    fn ensure_tip(&mut self) -> Option<HWND> {
        if let Some(tip) = self.tip
            && unsafe { is_window_alive(tip) }
        {
            return Some(tip);
        }
        match strip::create_tip() {
            Ok(tip) => {
                self.tip = Some(tip);
                Some(tip)
            }
            Err(error) => {
                crate::debug_log(&format!("faixa: CreateWindowExW(Tip) falhou: {error}"));
                None
            }
        }
    }

    fn hide_tip(&mut self) {
        if let Some(tip) = self.tip
            && unsafe { is_window_alive(tip) }
        {
            unsafe {
                let _ = ShowWindow(tip, SW_HIDE);
            }
        }
    }

    fn clear_hover(&mut self) {
        self.hide_tip();
        self.hovered = None;
        if self.hovered_kind.take().is_some() {
            self.send_event(TaskbarEvent::HoverChanged(None));
            self.dirty = true;
        }
    }

    fn refresh_scale(&mut self, taskbar: HWND) {
        let dpi = unsafe { GetDpiForWindow(taskbar) };
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        if (scale - self.scale).abs() > 0.001 {
            self.scale = scale;
            self.measured = None;
            self.dirty = true;
        }
    }

    /// Colocação candidata a partir do snapshot mais recente.
    ///
    /// `None` = não há snapshot fresco desta barra (ausente, vencido com mais de 4 s,
    /// de outra barra, ou sem renderizador). `Some(Hidden)` = o snapshot é válido mas a
    /// geometria não comporta a faixa.
    fn compute_candidate(&mut self) -> Option<Placement> {
        let taskbar = self.taskbar?;
        self.refresh_scale(taskbar);
        if self.measured.is_none() {
            let renderer = self.renderer.as_mut()?;
            self.measured = Some(renderer.measure(&self.model, self.scale));
        }
        let (full, compact) = self.measured?;
        let snapshot = self
            .snapshots
            .lock()
            .ok()
            .and_then(|slot| slot.as_ref().cloned())?;
        if snapshot.taskbar != taskbar.0 as isize {
            return None;
        }
        let age_ms = snapshot
            .captured_at
            .elapsed()
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        if age_ms > SNAPSHOT_MAX_AGE_MS {
            return None;
        }
        let bar_height = snapshot.bar.bottom.saturating_sub(snapshot.bar.top);
        let input = PlacementInput {
            bar: snapshot.bar,
            tray_left: snapshot.tray_left,
            buttons_right: snapshot.buttons_right,
            occupied: snapshot.occupied,
            orientation: snapshot.orientation,
            snapshot_age_ms: age_ms,
        };
        Some(place(&input, full, compact, bar_height, self.scale))
    }

    fn evaluate(&mut self, now_ms: u64) {
        if self.tray_only {
            self.stabilizer.force(PlacementMode::Hidden);
        }
        let candidate = self.compute_candidate();
        let mode = if self.tray_only {
            self.no_position_since = None;
            PlacementMode::Hidden
        } else {
            match candidate {
                Some(placement) => {
                    self.no_position_since = None;
                    if self.force_next {
                        // Arranque ou troca de barra: o primeiro snapshot válido vale na
                        // hora, inclusive se for Hidden (sem espaço); depois a histerese
                        // normal governa.
                        self.force_next = false;
                        self.stabilizer.force(placement.mode);
                        placement.mode
                    } else {
                        self.stabilizer.update(now_ms, placement.mode)
                    }
                }
                None => {
                    // Sem snapshot fresco: não alimenta a histerese com um Hidden falso,
                    // senão o intervalo de 5 s do probe em fallback (> 4 s de validade)
                    // zeraria a contagem de recuperação a cada ciclo. Só cai para Hidden
                    // após 3 s contínuos sem posição válida.
                    let since = *self.no_position_since.get_or_insert(now_ms);
                    if self.mode != PlacementMode::Hidden
                        && now_ms.saturating_sub(since) >= NO_POSITION_HIDE_MS
                    {
                        self.stabilizer.force(PlacementMode::Hidden);
                        PlacementMode::Hidden
                    } else {
                        self.mode
                    }
                }
            }
        };

        if mode != self.reported {
            self.reported = mode;
            self.send_event(TaskbarEvent::PlacementChanged(mode));
            if let Some(probe) = &self.probe {
                probe.set_active(matches!(mode, PlacementMode::Full | PlacementMode::Compact));
            }
        }
        self.mode = mode;

        if mode == PlacementMode::Hidden {
            self.placement = hidden_placement();
            self.has_placement = true;
            self.hide_strip_and_tip();
            return;
        }
        let Some(placement) = candidate else {
            // Sem posição nova: mantém o que já está na tela até o limite de 3 s acima.
            return;
        };
        if placement.mode != mode {
            // Histerese segurando o modo anterior: mantém a última posição.
            return;
        }
        if !self.has_placement || self.placement != placement {
            self.placement = placement;
            self.has_placement = true;
            self.clear_hover();
            self.dirty = true;
        }
        self.apply_visible();
    }

    fn hide_strip_and_tip(&mut self) {
        self.clear_hover();
        if let Some(strip_hwnd) = self.strip
            && unsafe { is_window_alive(strip_hwnd) }
        {
            unsafe {
                let _ = ShowWindow(strip_hwnd, SW_HIDE);
            }
        }
        self.window_rect = None;
        self.painted_size = None;
        self.layout = None;
        self.dirty = true;
    }

    fn strip_screen_point(&self) -> Option<POINT> {
        let taskbar = self.taskbar?;
        let mut origin = POINT::default();
        if !unsafe { ClientToScreen(taskbar, &mut origin) }.as_bool() {
            return None;
        }
        Some(POINT {
            x: origin.x + self.placement.x,
            y: origin.y + self.placement.y,
        })
    }

    fn apply_visible(&mut self) {
        if self.suspended {
            return;
        }
        let placement = self.placement;
        if placement.width <= 0 || placement.height <= 0 {
            return;
        }
        if !self.ensure_strip() {
            return;
        }
        let Some(strip_hwnd) = self.strip else {
            return;
        };
        let target_rect = (placement.x, placement.y, placement.width, placement.height);
        if self.window_rect != Some(target_rect) {
            let placed = unsafe {
                SetWindowPos(
                    strip_hwnd,
                    Some(HWND_TOP),
                    placement.x,
                    placement.y,
                    placement.width,
                    placement.height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            };
            if let Err(error) = placed {
                crate::debug_log(&format!("faixa: SetWindowPos falhou: {error}"));
            } else {
                self.window_rect = Some(target_rect);
            }
        }
        let need_paint =
            self.dirty || self.painted_size != Some((placement.width, placement.height));
        if !need_paint {
            return;
        }
        let rendered = match self.renderer.as_mut() {
            Some(renderer) => {
                let bytes = renderer.render_with_hover(
                    &self.model,
                    self.mode,
                    self.theme,
                    self.scale,
                    self.hovered,
                );
                if bytes.is_empty() {
                    None
                } else {
                    Some((
                        renderer.hdc(),
                        renderer.dib_size(),
                        renderer.layout().cloned(),
                    ))
                }
            }
            None => None,
        };
        let Some((hdc, dib_size, layout)) = rendered else {
            self.dirty = false;
            return;
        };
        self.layout = layout;
        let Some(hdc) = hdc else {
            return;
        };
        if dib_size.width <= 0 || dib_size.height <= 0 {
            return;
        }
        // Janela filha: o `pptDst` do UpdateLayeredWindow é relativo ao cliente do pai
        // (medido nesta máquina: somava-se a origem da barra de novo com coordenada de tela).
        let dst = POINT {
            x: placement.x,
            y: placement.y,
        };
        let size = SIZE {
            cx: dib_size.width,
            cy: dib_size.height,
        };
        match strip::update_layered(strip_hwnd, hdc, dst, size) {
            Ok(()) => {
                self.dirty = false;
                self.painted_size = Some((dib_size.width, dib_size.height));
            }
            Err(error) => {
                crate::debug_log(&format!("faixa: UpdateLayeredWindow falhou: {error}"));
            }
        }
    }

    fn on_snapshot_available(&mut self) {
        if self.suspended {
            return;
        }
        let now = self.now_ms();
        self.evaluate(now);
    }

    fn on_tick(&mut self) {
        if self.suspended {
            return;
        }
        self.validate_taskbar_and_strip();
        let now = self.now_ms();
        self.evaluate(now);
    }

    fn on_resume_timer(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.host), TIMER_RESUME);
        }
        if let Some(probe) = &self.probe {
            probe.wake();
        }
        self.dirty = true;
        if !self.suspended {
            let now = self.now_ms();
            self.evaluate(now);
        }
    }

    fn on_power(&mut self, event: u32) -> bool {
        if event == PBT_APMSUSPEND {
            self.suspended = true;
            self.hide_tip();
            self.clear_hover();
            return true;
        }
        if event == PBT_APMRESUMEAUTOMATIC || event == PBT_APMRESUMESUSPEND {
            self.suspended = false;
            self.dirty = true;
            // Pede atualização ao backend e força um snapshot agora; repete em 2 s.
            self.send_event(TaskbarEvent::RefreshRequested);
            if let Some(probe) = &self.probe {
                probe.wake();
            }
            unsafe {
                SetTimer(Some(self.host), TIMER_RESUME, RESUME_DELAY_MS, None);
            }
            return true;
        }
        false
    }

    fn on_system_theme_message(&mut self) {
        let theme = BarTheme::from_light(system_uses_light_theme());
        if theme == self.theme {
            return;
        }
        self.theme = theme;
        self.dirty = true;
        self.hide_tip();
        if self.mode != PlacementMode::Hidden && self.has_placement && !self.suspended {
            self.apply_visible();
        }
    }

    fn on_taskbar_created(&mut self) {
        let taskbar = strip::find_taskbar();
        self.adopt_taskbar(taskbar);
    }

    /// Explorer reiniciou ou a barra mudou de HWND: limpa órfãs, zera geometria e histerese,
    /// recria a faixa (oculta) e emite `PlacementChanged(Hidden)` se preciso.
    fn adopt_taskbar(&mut self, new_taskbar: Option<HWND>) {
        self.destroy_strip_and_tip();
        self.taskbar = new_taskbar;
        if let Some(bar) = new_taskbar {
            strip::destroy_orphans(bar);
            strip::destroy_orphan_tips();
        }
        if let Ok(mut slot) = self.snapshots.lock() {
            *slot = None;
        }
        self.measured = None;
        self.layout = None;
        self.hovered = None;
        if self.hovered_kind.take().is_some() {
            self.send_event(TaskbarEvent::HoverChanged(None));
        }
        self.has_placement = false;
        self.no_position_since = None;
        self.placement = hidden_placement();
        self.dirty = true;
        self.stabilizer.force(PlacementMode::Hidden);
        self.force_next = true;
        self.mode = PlacementMode::Hidden;
        if self.reported != PlacementMode::Hidden {
            self.reported = PlacementMode::Hidden;
            self.send_event(TaskbarEvent::PlacementChanged(PlacementMode::Hidden));
        }
        if let Some(probe) = &self.probe {
            probe.set_active(false);
            probe.wake();
        }
        if new_taskbar.is_some() {
            let _ = self.ensure_strip();
        }
    }

    fn validate_taskbar_and_strip(&mut self) {
        let live = strip::find_taskbar();
        if live != self.taskbar {
            self.adopt_taskbar(live);
            return;
        }
        if let Some(strip_hwnd) = self.strip {
            let alive = unsafe { is_window_alive(strip_hwnd) };
            let parent = if alive {
                unsafe { GetParent(strip_hwnd) }.ok()
            } else {
                None
            };
            if !alive || parent != self.taskbar {
                if alive {
                    strip::destroy_window(strip_hwnd);
                }
                self.strip = None;
                self.window_rect = None;
                self.painted_size = None;
                self.layout = None;
                self.dirty = true;
                self.clear_hover();
                let _ = self.ensure_strip();
                if self.mode != PlacementMode::Hidden && self.has_placement && !self.suspended {
                    self.apply_visible();
                }
            }
        } else if self.taskbar.is_some() {
            let _ = self.ensure_strip();
        }
    }

    fn on_mouse_move(&mut self, hwnd: HWND, lparam: LPARAM) {
        if self.suspended || self.mode == PlacementMode::Hidden {
            return;
        }
        if !self.tracking_mouse {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                self.tracking_mouse = true;
            }
        }
        let (x, y) = mouse_position(lparam);
        let hit = self
            .layout
            .as_ref()
            .and_then(|layout| layout.hit_test(x, y));
        self.set_hover(hit);
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        self.clear_hover();
        if self.mode != PlacementMode::Hidden && self.has_placement && !self.suspended {
            self.apply_visible();
        }
    }

    fn set_hover(&mut self, hover: Option<usize>) {
        if hover == self.hovered {
            return;
        }
        let kind = hover.and_then(|index| self.model.kind_at(index));
        let previous = self.hovered_kind;
        self.hovered = hover;
        self.hovered_kind = kind;
        if kind != previous {
            self.send_event(TaskbarEvent::HoverChanged(kind));
        }
        if self.mode != PlacementMode::Hidden && self.has_placement && !self.suspended {
            self.dirty = true;
            self.apply_visible();
        }
        self.update_tooltip();
    }

    fn on_left_button_up(&mut self, lparam: LPARAM) {
        self.hide_tip();
        let (x, y) = mouse_position(lparam);
        let hit = self
            .layout
            .as_ref()
            .and_then(|layout| layout.hit_test(x, y));
        if let Some(kind) = hit.and_then(|index| self.model.kind_at(index)) {
            self.send_event(TaskbarEvent::SegmentClicked(kind));
        }
    }

    fn before_context_menu(&mut self) {
        self.hide_tip();
    }

    fn update_tooltip(&mut self) {
        if self.suspended || self.mode == PlacementMode::Hidden {
            self.hide_tip();
            return;
        }
        let Some(index) = self.hovered else {
            self.hide_tip();
            return;
        };
        let Some(view) = self.model.segment(index) else {
            self.hide_tip();
            return;
        };
        let detail = if view.detail.trim().is_empty() {
            view.text.clone()
        } else {
            view.detail.clone()
        };
        let Some(segment) = self
            .layout
            .as_ref()
            .and_then(|layout| layout.segment(index))
            .cloned()
        else {
            self.hide_tip();
            return;
        };
        let rendered = match self.renderer.as_mut() {
            Some(renderer) => {
                let bytes = renderer.render_tooltip(&detail, self.theme, self.scale);
                if bytes.is_empty() {
                    None
                } else {
                    renderer.hdc().map(|hdc| (hdc, renderer.dib_size()))
                }
            }
            None => None,
        };
        let Some((hdc, tip_size)) = rendered else {
            self.hide_tip();
            return;
        };
        let Some(tip) = self.ensure_tip() else {
            return;
        };
        let Some(taskbar) = self.taskbar else {
            return;
        };
        let Some(strip_point) = self.strip_screen_point() else {
            self.hide_tip();
            return;
        };
        let center_x = strip_point.x + (segment.rect.0 + segment.rect.2) / 2;
        let monitor = unsafe { MonitorFromWindow(taskbar, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            info.rcWork
        } else {
            RECT {
                left: i32::MIN / 2,
                top: i32::MIN / 2,
                right: i32::MAX / 2,
                bottom: i32::MAX / 2,
            }
        };
        let max_x = (work.right - tip_size.width).max(work.left);
        let x = (center_x - tip_size.width / 2).clamp(work.left, max_x);
        let mut y = strip_point.y - tip_size.height - 4;
        if y < work.top {
            y = strip_point.y + self.placement.height + 4;
        }
        let dst = POINT { x, y };
        let size = SIZE {
            cx: tip_size.width,
            cy: tip_size.height,
        };
        match strip::update_layered(tip, hdc, dst, size) {
            Ok(()) => unsafe {
                let _ = ShowWindow(tip, SW_SHOWNOACTIVATE);
            },
            Err(error) => {
                crate::debug_log(&format!("faixa: dica UpdateLayeredWindow falhou: {error}"));
            }
        }
    }
}

/// `IsWindow` com `Option` explícito para legibilidade nas checagens de ciclo de vida.
unsafe fn is_window_alive(hwnd: HWND) -> bool {
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)) }.as_bool()
}
