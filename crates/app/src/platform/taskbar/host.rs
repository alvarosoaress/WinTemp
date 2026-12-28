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

use monitor_core::config::{MAX_POSITION_DIP, MonitorChoice};
use monitor_core::domain::{IndicatorKind, PlacementMode};
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, ScreenToClient,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EndMenu, GWLP_USERDATA,
    GetCursorPos, GetMessageW, GetParent, GetWindowLongPtrW, HWND_TOP, IDC_ARROW, KillTimer,
    LoadCursorW, MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_POWERBROADCAST,
    WM_SETTINGCHANGE, WM_THEMECHANGED, WM_TIMER, WNDCLASS_STYLES, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

use crate::platform::monitor;
use crate::platform::taskbar::placement::{
    DragTracker, Placement, PlacementInput, PlacementStabilizer, Size, drag_gap_dip,
    place_with_offset,
};
use crate::platform::taskbar::probe::{GeometrySnapshot, ProbeHandle, spawn_probe};
use crate::platform::taskbar::strip;
use crate::platform::taskbar::{TaskbarEvent, TaskbarPlacement};
use crate::render::StripRender;
use crate::render::strip_view::{BarTheme, StripLayout, StripModel};

/// Classe da janela oculta que recebe mensagens da barra (TaskbarCreated, timer, energia).
pub const HOST_CLASS: &str = "MonitorDeBarra.Host";

/// `WM_APP` da thread da barra: drena comandos do canal.
const WM_APP_COMMAND: u32 = WM_APP + 40;
/// `WM_APP` da thread da barra: há snapshot novo no slot compartilhado.
const WM_APP_SNAPSHOT: u32 = WM_APP + 41;
/// `WM_APP` da janela da faixa: solta a captura do mouse fora de empréstimos do estado.
const WM_APP_RELEASE_CAPTURE: u32 = WM_APP + 42;

const TIMER_TICK: usize = 1;
const TIMER_RESUME: usize = 2;

/// `WM_MOUSELEAVE` (0x02A3); o windows-rs só expõe o valor em `UI::Controls`.
const WM_MOUSELEAVE: u32 = 675;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_CAPTURECHANGED: u32 = 0x0215;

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
    SetPlacement(TaskbarPlacement),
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
    /// probe em 5 s; `false` aplica o próximo snapshot fresco na hora no monitor
    /// escolhido.
    pub fn set_tray_only(&self, tray_only: bool) {
        self.post(HostCommand::SetTrayOnly(tray_only));
    }

    /// Define o monitor escolhido e as distâncias salvas por dispositivo.
    pub fn set_placement(&self, placement: TaskbarPlacement) {
        self.post(HostCommand::SetPlacement(placement));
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

/// Identidade de um snapshot de geometria: cada leitura do worker tem `captured_at`
/// próprio, então o par com o HWND da barra distingue snapshots mesmo se a geometria
/// for idêntica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SnapshotKey {
    captured_at: Instant,
    taskbar: isize,
}

/// Decisão da histerese num ciclo de avaliação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GateOutput {
    mode: PlacementMode,
    changed: bool,
    placement: Option<Placement>,
}

/// Máquina pura da histerese da faixa (sem Win32, testável).
///
/// Regras:
/// - `PlacementStabilizer::update` só é chamado para um snapshot novo (identidade
///   `SnapshotKey` diferente do último contabilizado); ticks de 1 s e reavaliações do
///   mesmo snapshot não incrementam contagem nem adiantam o relógio de Hidden.
/// - Sem snapshot fresco (candidato `None`), a histerese não é alimentada; a faixa
///   visível só cai para `Hidden` após 3 s contínuos sem posição válida.
/// - O primeiro snapshot fresco depois do arranque ou de troca de barra (`force_next`)
///   vale na hora, inclusive se for `Hidden`.
struct PlacementGate {
    stabilizer: PlacementStabilizer,
    mode: PlacementMode,
    reported: PlacementMode,
    force_next: bool,
    last_fed: Option<SnapshotKey>,
    no_position_since: Option<u64>,
}

impl PlacementGate {
    fn new() -> Self {
        Self {
            stabilizer: PlacementStabilizer::new(PlacementMode::Hidden),
            mode: PlacementMode::Hidden,
            reported: PlacementMode::Hidden,
            force_next: true,
            last_fed: None,
            no_position_since: None,
        }
    }

    /// `TrayOnly`: força `Hidden` na hora e zera os acumuladores; não mexe em `force_next`.
    fn force_hidden(&mut self) -> GateOutput {
        self.stabilizer.force(PlacementMode::Hidden);
        self.mode = PlacementMode::Hidden;
        self.no_position_since = None;
        let changed = self.reported != PlacementMode::Hidden;
        if changed {
            self.reported = PlacementMode::Hidden;
        }
        GateOutput {
            mode: PlacementMode::Hidden,
            changed,
            placement: None,
        }
    }

    /// Solta o forçamento do arranque/troca de barra: a histerese normal volta a valer.
    fn clear_force_next(&mut self) {
        self.force_next = false;
    }

    /// Ao sair do modo manual "Ícones da bandeja", o próximo snapshot fresco vale na
    /// hora, como no arranque ou na troca de barra. Se não houver vão, esse mesmo
    /// snapshot devolve `Hidden`; a volta automática posterior continua com histerese.
    fn release_tray_only(&mut self) {
        self.force_next = true;
    }

    /// Troca de barra (`TaskbarCreated` ou HWND novo): zera geometria, histerese e
    /// identidade do último snapshot; o próximo snapshot fresco posiciona na hora.
    fn reset_for_taskbar_change(&mut self) -> GateOutput {
        self.stabilizer.force(PlacementMode::Hidden);
        self.mode = PlacementMode::Hidden;
        self.no_position_since = None;
        self.last_fed = None;
        self.force_next = true;
        let changed = self.reported != PlacementMode::Hidden;
        if changed {
            self.reported = PlacementMode::Hidden;
        }
        GateOutput {
            mode: PlacementMode::Hidden,
            changed,
            placement: None,
        }
    }

    fn evaluate(
        &mut self,
        now_ms: u64,
        tray_only: bool,
        candidate: Option<(Placement, SnapshotKey)>,
    ) -> GateOutput {
        if tray_only {
            return self.force_hidden();
        }
        let mode = match candidate {
            Some((placement, key)) => {
                self.no_position_since = None;
                if self.last_fed == Some(key) {
                    // Mesmo snapshot já contabilizado: não alimenta a histerese de novo.
                    self.mode
                } else {
                    self.last_fed = Some(key);
                    if self.force_next {
                        self.force_next = false;
                        self.stabilizer.force(placement.mode);
                        placement.mode
                    } else {
                        self.stabilizer.update(now_ms, placement.mode)
                    }
                }
            }
            None => {
                // Sem snapshot fresco: não alimenta a histerese com um Hidden falso (o
                // probe em fallback roda a cada 5 s e o snapshot vale 4 s; um Hidden falso
                // zeraria a contagem de recuperação a cada ciclo). Só esconde após 3 s
                // contínuos sem posição válida.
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
        };

        let changed = mode != self.reported;
        if changed {
            self.reported = mode;
        }
        self.mode = mode;
        let placement = match candidate {
            Some((placement, _)) if mode != PlacementMode::Hidden && placement.mode == mode => {
                Some(placement)
            }
            _ => None,
        };
        GateOutput {
            mode,
            changed,
            placement,
        }
    }
}

/// Ação da máquina de energia para um `WM_POWERBROADCAST`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PowerAction {
    /// Evento não tratado (ou retomada repetida do mesmo ciclo).
    Ignore,
    /// Suspensão: guarda o estado e limpa hover/dica.
    Suspend,
    /// Primeira retomada do ciclo: emite `Resumed` e arma o timer.
    Resume,
}

/// Ciclo de suspensão/retomada: o Windows manda `PBT_APMRESUMEAUTOMATIC` e
/// `PBT_APMRESUMESUSPEND` em sequência na mesma retomada. Só a primeira retomada
/// depois de cada suspensão vale; se apenas um dos eventos chegar, ele ainda vale.
#[derive(Debug, Default)]
struct PowerCycle {
    suspended: bool,
    resume_emitted: bool,
}

impl PowerCycle {
    fn on_event(&mut self, event: u32) -> PowerAction {
        if event == PBT_APMSUSPEND {
            self.suspended = true;
            self.resume_emitted = false;
            return PowerAction::Suspend;
        }
        if event == PBT_APMRESUMEAUTOMATIC || event == PBT_APMRESUMESUSPEND {
            self.suspended = false;
            if self.resume_emitted {
                return PowerAction::Ignore;
            }
            self.resume_emitted = true;
            return PowerAction::Resume;
        }
        PowerAction::Ignore
    }
}

/// Decisão sobre um pedido de encerramento da janela oculta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShutdownDecision {
    /// Não há menu modal aberto: pode destruir a janela agora.
    DestroyNow,
    /// Há `TrackPopupMenuEx` em andamento na pilha: adiar a destruição e encerrar o menu.
    DeferAndEndMenu,
}

/// Guarda de vida útil do `HostState` durante o laço modal do menu de contexto.
///
/// `TrackPopupMenuEx` despacha mensagens da thread (inclusive `WM_CLOSE` e
/// `WM_APP_COMMAND(Shutdown)`) antes de retornar. Destruir a janela oculta nesse meio
/// liberaria o `HostState` que `strip_proc` ainda vai usar ao voltar do menu. Enquanto
/// `depth > 0`, o encerramento é adiado (`pending_shutdown`) e só vira destruição quando
/// o último nível modal retorna.
#[derive(Debug, Default)]
struct ModalState {
    depth: u32,
    pending_shutdown: bool,
}

impl ModalState {
    fn enter(&mut self) {
        self.depth = self.depth.saturating_add(1);
    }

    fn request_shutdown(&mut self) -> ShutdownDecision {
        if self.depth > 0 {
            self.pending_shutdown = true;
            ShutdownDecision::DeferAndEndMenu
        } else {
            ShutdownDecision::DestroyNow
        }
    }

    #[cfg(test)]
    fn is_pending(&self) -> bool {
        self.pending_shutdown
    }

    /// Sai de um nível modal; devolve `true` quando o último nível retornou com um
    /// encerramento adiado pendente (quem chama deve destruir a janela depois de soltar
    /// o estado).
    fn leave(&mut self) -> bool {
        self.depth = self.depth.saturating_sub(1);
        if self.depth == 0 && self.pending_shutdown {
            self.pending_shutdown = false;
            true
        } else {
            false
        }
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
    target_device: Option<String>,
    taskbar_created: u32,
    model: StripModel,
    theme: BarTheme,
    scale: f32,
    measured: Option<(Size, Size)>,
    layout: Option<StripLayout>,
    gate: PlacementGate,
    mode: PlacementMode,
    placement: Placement,
    has_placement: bool,
    placement_settings: TaskbarPlacement,
    last_geometry: Option<GeometrySnapshot>,
    tray_only: bool,
    modal: ModalState,
    started: Instant,
    hovered: Option<usize>,
    hovered_kind: Option<IndicatorKind>,
    tracking_mouse: bool,
    drag: Option<DragTracker>,
    drag_gap_dip: Option<i32>,
    power: PowerCycle,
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

/// Resultado da soltura do botão esquerdo sobre a faixa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragRelease {
    /// Não havia gesto de arrasto ativo (por exemplo, gesto cancelado): ignora.
    Ignore,
    /// Pressão abaixo do limiar: é clique, sujeito ao hit-test.
    Click,
    /// Arrasto concluído: salva a distância em DIP até a bandeja.
    Commit { gap_dip: i32 },
}

impl DragRelease {
    fn releases_capture(self) -> bool {
        !matches!(self, Self::Ignore)
    }
}

/// Decide o que fazer ao soltar o botão esquerdo, já com o rastreador tomado do estado.
fn classify_drag_release(tracker: Option<DragTracker>, drag_gap_dip: Option<i32>) -> DragRelease {
    let Some(tracker) = tracker else {
        return DragRelease::Ignore;
    };
    if !tracker.is_dragging() {
        return DragRelease::Click;
    }
    DragRelease::Commit {
        gap_dip: drag_gap_dip.unwrap_or(0).clamp(0, MAX_POSITION_DIP),
    }
}

/// Entrada de colocação montada a partir de um snapshot de geometria, com a idade
/// calculada no instante da chamada.
fn placement_input(snapshot: &GeometrySnapshot) -> PlacementInput {
    let age_ms = snapshot
        .captured_at
        .elapsed()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64;
    PlacementInput {
        bar: snapshot.bar,
        tray_left: snapshot.tray_left,
        buttons_right: snapshot.buttons_right,
        occupied: snapshot.occupied.clone(),
        orientation: snapshot.orientation,
        snapshot_age_ms: age_ms,
    }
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
    let initial_target = monitor::resolve_taskbar(&MonitorChoice::Primary);
    let initial_taskbar = initial_target.as_ref().map(|target| target.hwnd);
    let target_device = initial_target.map(|target| target.device);
    let state = HostState {
        host,
        commands,
        backend,
        probe: None,
        snapshots,
        renderer,
        strip: None,
        tip: None,
        taskbar: initial_taskbar,
        target_device,
        taskbar_created,
        model: StripModel::empty(),
        theme: BarTheme::from_light(system_uses_light_theme()),
        scale: 1.0,
        measured: None,
        layout: None,
        gate: PlacementGate::new(),
        mode: PlacementMode::Hidden,
        placement: hidden_placement(),
        has_placement: false,
        placement_settings: TaskbarPlacement::default(),
        last_geometry: None,
        tray_only: false,
        modal: ModalState::default(),
        started: Instant::now(),
        hovered: None,
        hovered_kind: None,
        tracking_mouse: false,
        drag: None,
        drag_gap_dip: None,
        power: PowerCycle::default(),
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
            probe.set_taskbar(state.taskbar.map(|taskbar| taskbar.0 as isize));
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
        let mut destroy_now = false;
        let mut end_menu = false;
        if let Some(state) = unsafe { ptr.as_mut() }
            && state.drain_commands()
        {
            match state.modal.request_shutdown() {
                ShutdownDecision::DestroyNow => destroy_now = true,
                ShutdownDecision::DeferAndEndMenu => end_menu = true,
            }
        }
        // EndMenu/DestroyWindow fora do empréstimo de `state`: podem reentrar na thread.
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
    if message == WM_DISPLAYCHANGE {
        if let Some(state) = unsafe { ptr.as_mut() } {
            state.on_display_change();
        }
        return LRESULT(0);
    }
    if message == WM_CLOSE {
        // Com o menu de contexto aberto (laço modal), adia a destruição para não liberar
        // o `HostState` que `strip_proc` ainda usa ao voltar de `TrackPopupMenuEx`.
        let mut destroy_now = true;
        let mut end_menu = false;
        if let Some(state) = unsafe { ptr.as_mut() } {
            match state.modal.request_shutdown() {
                ShutdownDecision::DestroyNow => destroy_now = true,
                ShutdownDecision::DeferAndEndMenu => {
                    destroy_now = false;
                    end_menu = true;
                }
            }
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
        WM_LBUTTONDOWN => {
            if let Some(state) = unsafe { state_ptr.as_mut() } {
                state.on_left_button_down(hwnd, lparam);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let release = match unsafe { state_ptr.as_mut() } {
                Some(state) => state.on_left_button_up(),
                None => DragRelease::Ignore,
            };
            if release.releases_capture() {
                // Fora do empréstimo de `HostState`: `ReleaseCapture` envia
                // `WM_CAPTURECHANGED` sincronamente para a própria faixa.
                let _ = unsafe { ReleaseCapture() };
            }
            if release != DragRelease::Ignore
                && let Some(state) = unsafe { state_ptr.as_mut() }
            {
                state.finish_left_button_up(release, lparam);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(state) = unsafe { state_ptr.as_mut() } {
                state.on_capture_changed();
            }
            LRESULT(0)
        }
        WM_APP_RELEASE_CAPTURE => {
            // Sem emprestar `HostState`: `ReleaseCapture` pode enviar
            // `WM_CAPTURECHANGED` sincronamente e reentrar neste procedimento.
            let _ = unsafe { ReleaseCapture() };
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            // `TrackPopupMenuEx` roda um laço modal que despacha mensagens desta thread
            // (inclusive WM_CLOSE/Shutdown). `modal.enter()` faz esses pedidos serem
            // adiados e encerrarem o menu via EndMenu; o `HostState` continua vivo até
            // `leave()` e só então a janela oculta é destruída, depois de soltar o
            // empréstimo e sem tocar no estado de novo.
            let (owner, language) = match unsafe { state_ptr.as_mut() } {
                Some(state) => {
                    state.before_context_menu();
                    state.modal.enter();
                    (Some(state.host), state.model.language)
                }
                None => (None, Default::default()),
            };
            let event = owner.and_then(|owner| strip::show_context_menu(owner, language));
            let mut destroy_host: Option<HWND> = None;
            if let Some(state) = unsafe { state_ptr.as_mut() } {
                let shutdown_pending = state.modal.leave();
                if let Some(event) = event
                    && !shutdown_pending
                {
                    match event {
                        TaskbarEvent::ResetPositionRequested => state.reset_position(),
                        other => state.send_event(other),
                    }
                }
                if shutdown_pending {
                    destroy_host = Some(state.host);
                }
            }
            if let Some(host_hwnd) = destroy_host {
                unsafe {
                    let _ = DestroyWindow(host_hwnd);
                }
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
        self.cancel_drag();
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
                Ok(HostCommand::SetPlacement(placement)) => self.apply_placement(placement),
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

    fn apply_placement(&mut self, placement: TaskbarPlacement) {
        if placement == self.placement_settings {
            return;
        }
        self.placement_settings = placement;
        self.cancel_drag();
        self.validate_taskbar_and_strip();
        let now = self.now_ms();
        self.evaluate(now);
    }

    /// Cancela um gesto de arrasto em andamento e agenda a liberação da captura
    /// fora de qualquer empréstimo de `HostState`.
    fn cancel_drag(&mut self) {
        let had_drag = self.drag.take().is_some();
        self.drag_gap_dip = None;
        if !had_drag {
            return;
        }
        if let Some(strip_hwnd) = self.strip
            && unsafe { is_window_alive(strip_hwnd) }
        {
            let _ = unsafe {
                PostMessageW(
                    Some(strip_hwnd),
                    WM_APP_RELEASE_CAPTURE,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
    }

    fn effective_offset_dip(&self) -> i32 {
        if let Some(gap) = self.drag_gap_dip {
            return gap.clamp(0, MAX_POSITION_DIP);
        }
        self.target_device
            .as_ref()
            .and_then(|device| self.placement_settings.positions.get(device))
            .copied()
            .unwrap_or(0)
    }

    fn set_tray_only(&mut self, tray_only: bool) {
        if self.tray_only == tray_only {
            return;
        }
        self.tray_only = tray_only;
        if tray_only {
            // Enquanto o modo manual estiver ativo, a histerese automática não deve
            // saltar a recuperação caso o host volte a avaliar antes de soltar.
            self.gate.clear_force_next();
        } else {
            // Volta manual: aplica o próximo snapshot fresco na hora, no monitor
            // escolhido; se o vão sumiu, o candidato Hidden mantém a faixa oculta.
            self.gate.release_tray_only();
            if let Some(probe) = &self.probe {
                probe.set_active(false);
                probe.wake();
            }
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
            self.cancel_drag();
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

    /// Colocação candidata e identidade do snapshot que a produziu.
    ///
    /// `None` = não há snapshot fresco desta barra (ausente, vencido com mais de 4 s,
    /// de outra barra, ou sem renderizador). `Some((placement, key))` = o snapshot é
    /// válido; o modo `Hidden` pode significar que a geometria não comporta a faixa.
    fn compute_candidate(&mut self) -> Option<(Placement, SnapshotKey)> {
        self.last_geometry = None;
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
        self.last_geometry = Some(snapshot.clone());
        let bar_height = snapshot.bar.bottom.saturating_sub(snapshot.bar.top);
        let input = placement_input(&snapshot);
        let placement = place_with_offset(
            &input,
            full,
            compact,
            bar_height,
            self.scale,
            self.effective_offset_dip(),
        );
        let key = SnapshotKey {
            captured_at: snapshot.captured_at,
            taskbar: snapshot.taskbar,
        };
        Some((placement, key))
    }

    fn evaluate(&mut self, now_ms: u64) {
        let candidate = self.compute_candidate();
        let output = self.gate.evaluate(now_ms, self.tray_only, candidate);

        if output.changed {
            self.send_event(TaskbarEvent::PlacementChanged(output.mode));
            if let Some(probe) = &self.probe {
                probe.set_active(matches!(
                    output.mode,
                    PlacementMode::Full | PlacementMode::Compact
                ));
            }
        }
        self.mode = output.mode;

        if output.mode == PlacementMode::Hidden {
            self.placement = hidden_placement();
            self.has_placement = true;
            self.hide_strip_and_tip();
            return;
        }
        let Some(placement) = output.placement else {
            // Sem snapshot novo ou histerese segurando o modo anterior: mantém o que já
            // está na tela (o limite de 3 s sem posição é tratado no gate).
            return;
        };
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
        if self.power.suspended {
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
        if self.power.suspended {
            return;
        }
        let now = self.now_ms();
        self.evaluate(now);
    }

    fn on_tick(&mut self) {
        if self.power.suspended {
            return;
        }
        if self.validate_taskbar_and_strip() {
            self.send_event(TaskbarEvent::DisplayChanged);
        }
        let now = self.now_ms();
        self.evaluate(now);
    }

    fn on_display_change(&mut self) {
        self.measured = None;
        self.dirty = true;
        if let Ok(mut slot) = self.snapshots.lock() {
            *slot = None;
        }
        self.last_geometry = None;
        self.validate_taskbar_and_strip();
        if let Some(probe) = &self.probe {
            probe.wake();
        }
        if !self.power.suspended {
            let now = self.now_ms();
            self.evaluate(now);
        }
        self.send_event(TaskbarEvent::DisplayChanged);
    }

    fn on_resume_timer(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.host), TIMER_RESUME);
        }
        if let Some(probe) = &self.probe {
            probe.wake();
        }
        self.dirty = true;
        if !self.power.suspended {
            let now = self.now_ms();
            self.evaluate(now);
        }
    }

    fn on_power(&mut self, event: u32) -> bool {
        match self.power.on_event(event) {
            PowerAction::Suspend => {
                self.cancel_drag();
                self.hide_tip();
                self.clear_hover();
                true
            }
            PowerAction::Resume => {
                self.dirty = true;
                // Fluxo de retomada: a barra avisa o coordenador uma vez (`Resumed`) por
                // ciclo; ele espera 2 s e publica um único `RefreshRequested`, que atualiza
                // sensores e clima (respeitando o descanso de 5 min do clima). A barra
                // acorda o probe agora e de novo no timer de 2 s para forçar um snapshot
                // novo. `PBT_APMRESUMEAUTOMATIC` + `PBT_APMRESUMESUSPEND` são o mesmo
                // ciclo: o segundo evento não reemite nem rearma o timer.
                self.send_event(TaskbarEvent::Resumed);
                if let Some(probe) = &self.probe {
                    probe.wake();
                }
                unsafe {
                    SetTimer(Some(self.host), TIMER_RESUME, RESUME_DELAY_MS, None);
                }
                true
            }
            PowerAction::Ignore => matches!(
                event,
                PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND
            ),
        }
    }

    fn on_system_theme_message(&mut self) {
        let theme = BarTheme::from_light(system_uses_light_theme());
        if theme == self.theme {
            return;
        }
        self.theme = theme;
        self.dirty = true;
        self.hide_tip();
        if self.mode != PlacementMode::Hidden && self.has_placement && !self.power.suspended {
            self.apply_visible();
        }
    }

    fn on_taskbar_created(&mut self) {
        let target = monitor::resolve_taskbar(&self.placement_settings.monitor);
        let taskbar = target.as_ref().map(|target| target.hwnd);
        let device = target.map(|target| target.device);
        self.adopt_taskbar(taskbar, device);
    }

    /// Explorer reiniciou ou a barra mudou de HWND: limpa órfãs, zera geometria e histerese,
    /// recria a faixa (oculta) e emite `PlacementChanged(Hidden)` se preciso.
    fn adopt_taskbar(&mut self, new_taskbar: Option<HWND>, device: Option<String>) {
        self.destroy_strip_and_tip();
        self.taskbar = new_taskbar;
        self.target_device = device;
        if let Some(bar) = new_taskbar {
            strip::destroy_orphans(bar);
            strip::destroy_orphan_tips();
        }
        if let Ok(mut slot) = self.snapshots.lock() {
            *slot = None;
        }
        self.last_geometry = None;
        self.measured = None;
        self.layout = None;
        self.hovered = None;
        if self.hovered_kind.take().is_some() {
            self.send_event(TaskbarEvent::HoverChanged(None));
        }
        self.has_placement = false;
        self.placement = hidden_placement();
        self.dirty = true;
        let output = self.gate.reset_for_taskbar_change();
        self.mode = output.mode;
        if output.changed {
            self.send_event(TaskbarEvent::PlacementChanged(output.mode));
        }
        if let Some(probe) = &self.probe {
            probe.set_taskbar(new_taskbar.map(|taskbar| taskbar.0 as isize));
            probe.set_active(false);
            probe.wake();
        }
        if new_taskbar.is_some() {
            let _ = self.ensure_strip();
        }
    }

    fn validate_taskbar_and_strip(&mut self) -> bool {
        let target = monitor::resolve_taskbar(&self.placement_settings.monitor);
        let live = target.as_ref().map(|target| target.hwnd);
        let device = target.map(|target| target.device);
        if live != self.taskbar || device != self.target_device {
            self.adopt_taskbar(live, device);
            return true;
        }
        if let Some(strip_hwnd) = self.strip {
            let alive = unsafe { is_window_alive(strip_hwnd) };
            let parent = if alive {
                unsafe { GetParent(strip_hwnd) }.ok()
            } else {
                None
            };
            if !alive || parent != self.taskbar {
                self.cancel_drag();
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
                if self.mode != PlacementMode::Hidden && self.has_placement && !self.power.suspended
                {
                    self.apply_visible();
                }
            }
        } else if self.taskbar.is_some() {
            let _ = self.ensure_strip();
        }
        false
    }

    fn on_mouse_move(&mut self, hwnd: HWND, lparam: LPARAM) {
        if self.power.suspended || self.mode == PlacementMode::Hidden {
            return;
        }
        if self.drag.is_some() {
            let Some(taskbar) = self.taskbar else {
                return;
            };
            let mut cursor = POINT::default();
            if unsafe { GetCursorPos(&mut cursor) }.is_err() {
                return;
            }
            if !unsafe { ScreenToClient(taskbar, &mut cursor) }.as_bool() {
                return;
            }
            let Some(tracker) = self.drag.as_mut() else {
                return;
            };
            if !tracker.update(cursor.x, cursor.y) {
                return;
            }
            let desired_left = tracker.desired_left(cursor.x);
            let size = Size {
                width: self.placement.width,
                height: self.placement.height,
            };
            let gap = self.last_geometry.as_ref().and_then(|geometry| {
                drag_gap_dip(&placement_input(geometry), size, desired_left, self.scale)
            });
            if let Some(gap) = gap {
                self.drag_gap_dip = Some(gap.clamp(0, MAX_POSITION_DIP));
            }
            let now = self.now_ms();
            self.evaluate(now);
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
        if self.mode != PlacementMode::Hidden && self.has_placement && !self.power.suspended {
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
        if self.mode != PlacementMode::Hidden && self.has_placement && !self.power.suspended {
            self.dirty = true;
            self.apply_visible();
        }
        self.update_tooltip();
    }

    fn on_left_button_down(&mut self, hwnd: HWND, lparam: LPARAM) {
        if self.power.suspended || self.mode == PlacementMode::Hidden || !self.has_placement {
            return;
        }
        let (x, y) = mouse_position(lparam);
        let px = self.placement.x.saturating_add(x);
        let py = self.placement.y.saturating_add(y);
        let _ = unsafe { SetCapture(hwnd) };
        self.drag = Some(DragTracker::new(px, py, self.placement.x, self.scale));
        self.drag_gap_dip = None;
        self.clear_hover();
        self.hide_tip();
        self.apply_visible();
    }

    /// Toma o rastreador do estado e decide a soltura sem tocar na captura.
    fn on_left_button_up(&mut self) -> DragRelease {
        self.hide_tip();
        let release = classify_drag_release(self.drag.take(), self.drag_gap_dip);
        self.drag_gap_dip = None;
        release
    }

    /// Aplica a soltura depois que a captura já foi liberada, sem empréstimo ativo.
    fn finish_left_button_up(&mut self, release: DragRelease, lparam: LPARAM) {
        match release {
            DragRelease::Ignore => {}
            DragRelease::Click => {
                let (x, y) = mouse_position(lparam);
                let hit = self
                    .layout
                    .as_ref()
                    .and_then(|layout| layout.hit_test(x, y));
                if let Some(kind) = hit.and_then(|index| self.model.kind_at(index)) {
                    self.send_event(TaskbarEvent::SegmentClicked(kind));
                }
            }
            DragRelease::Commit { gap_dip } => {
                if let Some(device) = self.target_device.clone() {
                    self.placement_settings
                        .positions
                        .insert(device.clone(), gap_dip);
                    self.send_event(TaskbarEvent::PositionChanged {
                        monitor: device,
                        gap_dip,
                    });
                }
                let now = self.now_ms();
                self.evaluate(now);
            }
        }
    }

    fn on_capture_changed(&mut self) {
        if self.drag.take().is_some() {
            self.drag_gap_dip = None;
            let now = self.now_ms();
            self.evaluate(now);
        }
    }

    fn reset_position(&mut self) {
        self.cancel_drag();
        let device = self.target_device.clone();
        if let Some(device) = &device {
            self.placement_settings.positions.insert(device.clone(), 0);
        }
        let now = self.now_ms();
        self.evaluate(now);
        if let Some(device) = device {
            self.send_event(TaskbarEvent::PositionChanged {
                monitor: device,
                gap_dip: 0,
            });
        }
    }

    fn before_context_menu(&mut self) {
        self.hide_tip();
    }

    fn update_tooltip(&mut self) {
        if self.power.suspended || self.mode == PlacementMode::Hidden {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn full() -> Placement {
        Placement {
            x: 100,
            y: 8,
            width: 234,
            height: 32,
            mode: PlacementMode::Full,
        }
    }

    fn compact() -> Placement {
        Placement {
            x: 200,
            y: 8,
            width: 162,
            height: 32,
            mode: PlacementMode::Compact,
        }
    }

    fn hidden() -> Placement {
        hidden_placement()
    }

    fn key_at(t0: Instant, ms: u64) -> SnapshotKey {
        SnapshotKey {
            captured_at: t0 + Duration::from_millis(ms),
            taskbar: 1,
        }
    }

    /// Regressão do achado 1: ticks de 1 s não podem inflar a contagem de snapshots.
    /// Um ciclo do probe que falha durante a recuperação adia a volta para o 3º snapshot
    /// distinto; com o comportamento antigo (update a cada tick) o 2º snapshot bastava.
    #[test]
    fn recovery_needs_three_distinct_snapshots_and_missing_cycle_does_not_recover_early() {
        let t0 = Instant::now();
        let k = |ms: u64| key_at(t0, ms);
        let mut gate = PlacementGate::new();

        // Arranque: o primeiro snapshot fresco posiciona na hora.
        let out = gate.evaluate(0, false, Some((full(), k(0))));
        assert_eq!(out.mode, PlacementMode::Full);
        assert!(out.changed);
        assert_eq!(out.placement, Some(full()));

        // TrayOnly força Hidden; com force_next desligado, a recuperação automática
        // continua exigindo 3 snapshots distintos em pelo menos 10 s.
        let out = gate.evaluate(1_000, true, Some((full(), k(1_000))));
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(out.changed);
        gate.clear_force_next();

        // Snapshot S1 depois de soltar: 1ª contagem (em 2 000 ms).
        let out = gate.evaluate(2_000, false, Some((full(), k(2_000))));
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(!out.changed);
        assert_eq!(out.placement, None);

        // Ticks de 1 s reavaliam o MESMO snapshot: não podem contar nem recuperar.
        for tick in 1..=4u64 {
            let out = gate.evaluate(2_000 + tick * 1_000, false, Some((full(), k(2_000))));
            assert_eq!(
                out.mode,
                PlacementMode::Hidden,
                "tick {tick} com snapshot repetido não pode recuperar"
            );
            assert_eq!(out.placement, None);
        }

        // O ciclo do probe em 7 s falha; o próximo snapshot válido (S2) só chega em 12 s.
        // Mesmo com 10 s de intervalo, só há 2 snapshots distintos: continua Hidden.
        let out = gate.evaluate(12_000, false, Some((full(), k(12_000))));
        assert_eq!(
            out.mode,
            PlacementMode::Hidden,
            "2 snapshots distintos não podem recuperar"
        );
        assert_eq!(out.placement, None);

        // Terceiro snapshot distinto (S3) em 17 s fecha a sequência (3 snapshots, 15 s).
        let out = gate.evaluate(17_000, false, Some((full(), k(17_000))));
        assert_eq!(out.mode, PlacementMode::Full);
        assert!(out.changed);
        assert_eq!(out.placement, Some(full()));

        // Documenta o bug antigo: alimentar o estabilizador a cada tick (mesmo sem
        // snapshot novo) recuperava já em S2, com apenas 2 snapshots distintos.
        let mut legacy = PlacementStabilizer::new(PlacementMode::Hidden);
        for now in [2_000u64, 3_000, 4_000, 5_000, 6_000] {
            legacy.update(now, PlacementMode::Full);
        }
        assert_eq!(
            legacy.update(12_000, PlacementMode::Full),
            PlacementMode::Full
        );
    }

    /// Sair do modo manual "Ícones da bandeja" deve aplicar o próximo snapshot fresco
    /// na hora, sem esperar a histerese de 3 snapshots/10 s da recuperação automática.
    #[test]
    fn releasing_tray_only_applies_first_fresh_snapshot_immediately() {
        let t0 = Instant::now();
        let k = |ms: u64| key_at(t0, ms);
        let mut gate = PlacementGate::new();
        assert_eq!(
            gate.evaluate(0, false, Some((full(), k(0)))).mode,
            PlacementMode::Full
        );
        let hidden = gate.evaluate(1_000, true, Some((full(), k(1_000))));
        assert_eq!(hidden.mode, PlacementMode::Hidden);
        assert!(hidden.changed);

        gate.release_tray_only();
        let out = gate.evaluate(1_500, false, Some((full(), k(1_500))));
        assert_eq!(out.mode, PlacementMode::Full);
        assert!(
            out.changed,
            "volta manual precisa emitir PlacementChanged(Full)"
        );
        assert_eq!(out.placement, Some(full()));
    }

    #[test]
    fn releasing_tray_only_with_no_room_stays_hidden_and_keeps_automatic_hysteresis() {
        let t0 = Instant::now();
        let k = |ms: u64| key_at(t0, ms);
        let mut gate = PlacementGate::new();
        gate.evaluate(0, false, Some((full(), k(0))));
        gate.evaluate(1_000, true, Some((full(), k(1_000))));

        gate.release_tray_only();
        let out = gate.evaluate(1_500, false, Some((hidden(), k(1_500))));
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(!out.changed);
        assert_eq!(out.placement, None);

        // O snapshot sem vão consumiu o forçamento; a volta automática continua lenta.
        let out = gate.evaluate(2_500, false, Some((full(), k(2_500))));
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(!out.changed);
        assert_eq!(out.placement, None);
    }

    #[test]
    fn releasing_tray_only_waits_for_a_new_snapshot_key() {
        let t0 = Instant::now();
        let k = |ms: u64| key_at(t0, ms);
        let mut gate = PlacementGate::new();
        gate.evaluate(0, false, Some((full(), k(0))));
        gate.evaluate(1_000, true, Some((full(), k(1_000))));

        gate.release_tray_only();
        // Snapshot repetido do último contabilizado não pode consumir o forçamento.
        let out = gate.evaluate(1_200, false, Some((full(), k(0))));
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(!out.changed);
        let out = gate.evaluate(1_600, false, Some((full(), k(1_600))));
        assert_eq!(out.mode, PlacementMode::Full);
        assert!(out.changed);
        assert_eq!(out.placement, Some(full()));
    }

    /// Sem snapshot fresco, a faixa visível só cai para Hidden após 3 s contínuos; o
    /// relógio reinicia quando um snapshot novo chega.
    #[test]
    fn ticks_without_fresh_snapshot_keep_strip_then_hide_after_three_seconds() {
        let t0 = Instant::now();
        let k = |ms: u64| key_at(t0, ms);
        let mut gate = PlacementGate::new();
        assert_eq!(
            gate.evaluate(0, false, Some((full(), k(0)))).mode,
            PlacementMode::Full
        );

        let out = gate.evaluate(5_000, false, None);
        assert_eq!(out.mode, PlacementMode::Full);
        assert!(!out.changed);
        assert_eq!(out.placement, None);
        assert_eq!(gate.evaluate(7_999, false, None).mode, PlacementMode::Full);

        let out = gate.evaluate(8_000, false, None);
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(out.changed);
        assert_eq!(out.placement, None);

        // Já oculto: ticks sem snapshot não mexem na histerese.
        let out = gate.evaluate(9_000, false, None);
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(!out.changed);

        // Um snapshot novo interrompe o relógio de "sem posição".
        let mut gate = PlacementGate::new();
        gate.evaluate(0, false, Some((full(), k(0))));
        assert_eq!(gate.evaluate(5_000, false, None).mode, PlacementMode::Full);
        assert_eq!(
            gate.evaluate(6_000, false, Some((full(), k(6_000)))).mode,
            PlacementMode::Full
        );
        // O primeiro tick sem snapshot depois do snapshot novo (em 9 000 ms) reinicia o
        // relógio: esconde só em 12 000 ms.
        assert_eq!(gate.evaluate(9_000, false, None).mode, PlacementMode::Full);
        assert_eq!(gate.evaluate(11_999, false, None).mode, PlacementMode::Full);
        assert_eq!(
            gate.evaluate(12_000, false, None).mode,
            PlacementMode::Hidden
        );
    }

    /// Lacunas sem snapshot entre snapshots válidos não zeram a recuperação: a contagem
    /// continua valendo 3 snapshots distintos em pelo menos 10 s.
    #[test]
    fn absent_snapshot_gap_does_not_reset_recovery() {
        let t0 = Instant::now();
        let k = |ms: u64| key_at(t0, ms);
        let mut gate = PlacementGate::new();
        gate.evaluate(0, false, Some((full(), k(0))));
        gate.evaluate(1_000, true, Some((full(), k(1_000))));
        gate.clear_force_next();

        assert_eq!(
            gate.evaluate(2_000, false, Some((full(), k(2_000)))).mode,
            PlacementMode::Hidden
        );
        assert_eq!(
            gate.evaluate(4_000, false, None).mode,
            PlacementMode::Hidden
        );
        assert_eq!(
            gate.evaluate(6_000, false, None).mode,
            PlacementMode::Hidden
        );
        assert_eq!(
            gate.evaluate(7_000, false, Some((full(), k(7_000)))).mode,
            PlacementMode::Hidden
        );
        assert_eq!(
            gate.evaluate(9_000, false, None).mode,
            PlacementMode::Hidden
        );
        let out = gate.evaluate(12_000, false, Some((full(), k(12_000))));
        assert_eq!(out.mode, PlacementMode::Full);
        assert!(out.changed);
    }

    /// Esconder exige 3 s contínuos de snapshots Hidden distintos; repetir o mesmo
    /// snapshot não adianta o relógio. Um snapshot de outro modo visível zera a
    /// recuperação em andamento.
    #[test]
    fn duplicate_ticks_do_not_hide_early_and_conflicting_snapshot_resets_recovery() {
        let t0 = Instant::now();
        let k = |ms: u64| key_at(t0, ms);
        let mut gate = PlacementGate::new();
        assert_eq!(
            gate.evaluate(0, false, Some((full(), k(0)))).mode,
            PlacementMode::Full
        );

        let first_hidden = gate.evaluate(1_000, false, Some((hidden(), k(1_000))));
        assert_eq!(first_hidden.mode, PlacementMode::Full);
        assert_eq!(first_hidden.placement, None);

        // Tick com o mesmo snapshot Hidden não conta como novo candidato Hidden.
        assert_eq!(
            gate.evaluate(3_500, false, Some((hidden(), k(1_000)))).mode,
            PlacementMode::Full
        );
        let out = gate.evaluate(4_000, false, Some((hidden(), k(4_000))));
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(out.changed);

        let mut gate = PlacementGate::new();
        gate.evaluate(0, false, Some((full(), k(0))));
        gate.evaluate(1_000, true, Some((full(), k(1_000))));
        gate.clear_force_next();
        assert_eq!(
            gate.evaluate(2_000, false, Some((full(), k(2_000)))).mode,
            PlacementMode::Hidden
        );
        assert_eq!(
            gate.evaluate(7_000, false, Some((full(), k(7_000)))).mode,
            PlacementMode::Hidden
        );
        // Compact no meio zera a sequência de Full.
        assert_eq!(
            gate.evaluate(8_000, false, Some((compact(), k(8_000))))
                .mode,
            PlacementMode::Hidden
        );
        assert_eq!(
            gate.evaluate(12_000, false, Some((compact(), k(12_000))))
                .mode,
            PlacementMode::Hidden
        );
        let out = gate.evaluate(18_000, false, Some((compact(), k(18_000))));
        assert_eq!(out.mode, PlacementMode::Compact);
        assert!(out.changed);
        assert_eq!(out.placement, Some(compact()));
    }

    /// Troca de barra: força Hidden, emite a mudança e o próximo snapshot fresco vale
    /// na hora, sem esperar 10 s.
    #[test]
    fn reset_for_taskbar_change_forces_hidden_and_forces_first_new_snapshot() {
        let t0 = Instant::now();
        let k = |ms: u64| key_at(t0, ms);
        let mut gate = PlacementGate::new();
        assert_eq!(
            gate.evaluate(0, false, Some((full(), k(0)))).mode,
            PlacementMode::Full
        );

        let out = gate.reset_for_taskbar_change();
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(out.changed);
        assert_eq!(out.placement, None);

        let out = gate.evaluate(2_000, false, None);
        assert_eq!(out.mode, PlacementMode::Hidden);
        assert!(!out.changed);

        let out = gate.evaluate(3_000, false, Some((compact(), k(3_000))));
        assert_eq!(out.mode, PlacementMode::Compact);
        assert!(out.changed);
        assert_eq!(out.placement, Some(compact()));
    }

    #[test]
    fn power_resume_emits_once_for_automatic_followed_by_suspend_event() {
        let mut cycle = PowerCycle::default();
        assert_eq!(cycle.on_event(PBT_APMRESUMEAUTOMATIC), PowerAction::Resume);
        // O mesmo ciclo de retomada continua com PBT_APMRESUMESUSPEND: não reemite.
        assert_eq!(cycle.on_event(PBT_APMRESUMESUSPEND), PowerAction::Ignore);
        assert!(!cycle.suspended);

        // Nova suspensão reabre o ciclo; a retomada seguinte volta a valer uma vez.
        assert_eq!(cycle.on_event(PBT_APMSUSPEND), PowerAction::Suspend);
        assert!(cycle.suspended);
        assert_eq!(cycle.on_event(PBT_APMRESUMEAUTOMATIC), PowerAction::Resume);
        assert_eq!(cycle.on_event(PBT_APMRESUMESUSPEND), PowerAction::Ignore);
        assert_eq!(cycle.on_event(PBT_APMRESUMESUSPEND), PowerAction::Ignore);
        assert!(!cycle.suspended);
    }

    #[test]
    fn power_resume_works_with_a_lone_suspend_event_and_lone_automatic() {
        // Sistema que só manda PBT_APMRESUMESUSPEND: ainda emite uma vez por ciclo.
        let mut cycle = PowerCycle::default();
        assert_eq!(cycle.on_event(PBT_APMSUSPEND), PowerAction::Suspend);
        assert_eq!(cycle.on_event(PBT_APMRESUMESUSPEND), PowerAction::Resume);
        assert_eq!(cycle.on_event(PBT_APMRESUMESUSPEND), PowerAction::Ignore);

        // Sistema que só manda PBT_APMRESUMEAUTOMATIC depois de suspender.
        assert_eq!(cycle.on_event(PBT_APMSUSPEND), PowerAction::Suspend);
        assert_eq!(cycle.on_event(PBT_APMRESUMEAUTOMATIC), PowerAction::Resume);
        assert_eq!(cycle.on_event(PBT_APMRESUMEAUTOMATIC), PowerAction::Ignore);

        // Retomada sem suspensão observada (ex.: evento perdido) ainda vale uma vez.
        let mut lone = PowerCycle::default();
        assert_eq!(lone.on_event(PBT_APMRESUMESUSPEND), PowerAction::Resume);
        assert_eq!(lone.on_event(PBT_APMRESUMESUSPEND), PowerAction::Ignore);
        assert_eq!(lone.on_event(0x9999), PowerAction::Ignore);
        // Suspender depois de uma retomada solta continua funcionando.
        assert_eq!(lone.on_event(PBT_APMSUSPEND), PowerAction::Suspend);
        assert_eq!(lone.on_event(PBT_APMRESUMEAUTOMATIC), PowerAction::Resume);
    }

    #[test]
    fn shutdown_outside_menu_destroys_now() {
        let mut modal = ModalState::default();
        assert_eq!(modal.request_shutdown(), ShutdownDecision::DestroyNow);
        assert!(!modal.is_pending());
    }

    /// Regressão do achado 2: com o menu modal aberto, o encerramento é adiado e só
    /// vira destruição quando o último nível modal retorna (o `HostState` continua vivo
    /// durante `TrackPopupMenuEx`).
    #[test]
    fn shutdown_inside_menu_defers_until_menu_returns() {
        let mut modal = ModalState::default();
        modal.enter();
        assert_eq!(modal.request_shutdown(), ShutdownDecision::DeferAndEndMenu);
        assert!(modal.is_pending());
        // Um segundo pedido durante o mesmo menu continua adiando.
        assert_eq!(modal.request_shutdown(), ShutdownDecision::DeferAndEndMenu);
        assert!(modal.is_pending());
        // O retorno do menu sinaliza a destruição adiada e limpa o pendente.
        assert!(modal.leave());
        assert!(!modal.is_pending());
        // Fora do menu, um novo pedido destrói na hora.
        assert_eq!(modal.request_shutdown(), ShutdownDecision::DestroyNow);
    }

    #[test]
    fn nested_modal_levels_only_destroy_when_last_returns() {
        let mut modal = ModalState::default();
        modal.enter();
        modal.enter();
        assert_eq!(modal.request_shutdown(), ShutdownDecision::DeferAndEndMenu);
        assert!(!modal.leave());
        assert!(modal.is_pending());
        assert!(modal.leave());
        assert!(!modal.is_pending());
        assert!(!modal.leave());
    }

    /// Sem rastreador não há clique; abaixo do limiar é clique; acima vira commit com
    /// gap limitado a `0..=MAX_POSITION_DIP`. Só Click/Commit liberam a captura.
    #[test]
    fn drag_release_classifies_click_commit_ignore_and_clamps_gap() {
        assert_eq!(classify_drag_release(None, Some(240)), DragRelease::Ignore);
        assert!(!DragRelease::Ignore.releases_capture());

        let pending = DragTracker::new(100, 10, 50, 1.0);
        let click = classify_drag_release(Some(pending), Some(240));
        assert_eq!(click, DragRelease::Click);
        assert!(click.releases_capture());

        let mut dragged = DragTracker::new(100, 10, 50, 1.0);
        assert!(dragged.update(120, 10));
        for (gap, expected) in [
            (Some(240), 240),
            (Some(-5), 0),
            (Some(MAX_POSITION_DIP + 1), MAX_POSITION_DIP),
            (None, 0),
        ] {
            let release = classify_drag_release(Some(dragged), gap);
            assert_eq!(release, DragRelease::Commit { gap_dip: expected });
            assert!(release.releases_capture());
        }
    }
}
