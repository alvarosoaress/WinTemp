//! Coordenador do processo principal: dono de `Config`, leituras, clima, auxiliar,
//! colocação, status de gravação/carga e da conexão do painel.
//!
//! Roda numa thread própria e só conversa por canais `std::sync::mpsc`. Toda
//! gravação acontece na thread de persistência; o coordenador só aplica a
//! configuração candidata depois de `SaveResult(Ok)`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use monitor_core::config::{
    Config, Language, LocationSetting, PlaceSource, RefreshConfig, TrayMode,
};
use monitor_core::config_store::{ConfigLoad, LoadStatus, StoreError};
use monitor_core::cpu_ipc::{CpuIpcError, CpuReading};
use monitor_core::domain::{IndicatorKind, MonitorInfo, PlacementMode, ReadingState};
use monitor_core::i18n::{fill, strings};
use monitor_core::net::WinHttpClient;
use monitor_core::sensors::CpuClient;
use monitor_core::ui_ipc::{
    AppSnapshot, ConfigLoadStatus, HelperStatus, PanelTab, ReadingsView, SaveStatus,
    UI_PROTOCOL_VERSION, UiClientMessage, UiCommand, UiError, UiErrorCode, UiServerMessage,
    UiValue, WeatherView,
};
use monitor_core::weather::WeatherError;

use crate::control::{ControlMsg, ControlNotifier};
use crate::platform::autostart::{self, FakeRegistryOps, RegistryOps, WinRegistryOps};
use crate::platform::panel::{PanelController, PanelEvent, UiSink};
use crate::platform::taskbar::{StripModel, TaskbarEvent, TaskbarHandle, TaskbarPlacement};
use crate::setup_cpu::{self, SetupMode};
use crate::state::{
    AppSnapshotInput, ConfigChange, HelperAction, HelperRequestOutcome, build_snapshot,
    derive_helper_status, helper_status_from_reading, plan_helper_request, validate_command,
    weather_loading, weather_needs_location,
};
use crate::tray::TrayCommand;
use crate::workers::{
    persistence, persistence::PersistenceWorker, sensors, sensors::SensorWorker, weather,
    weather::WeatherWorker,
};

/// Máximo de alterações de configuração pendentes no coordenador.
pub const MAX_PENDING_SAVES: usize = 16;

/// Relógio injetável do coordenador (unix em segundos e milissegundos).
pub trait Clock: Send {
    fn now_unix(&self) -> i64;
    fn now_unix_ms(&self) -> i64;
}

/// Relógio do sistema.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix(&self) -> i64 {
        self.now_unix_ms() / 1000
    }

    fn now_unix_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis().min(i64::MAX as u128) as i64)
            .unwrap_or(0)
    }
}

/// Eventos que chegam ao coordenador.
#[derive(Debug)]
pub enum BackendEvent {
    Panel(PanelEvent),
    Sensors(monitor_core::sensors::SensorUpdate),
    Weather(WeatherView),
    PlacesResult {
        conn_id: u64,
        request_id: u64,
        result: Result<Vec<monitor_core::config::Place>, WeatherError>,
    },
    SaveResult {
        request_id: u64,
        result: Result<(), StoreError>,
    },
    PlacementChanged(PlacementMode),
    Taskbar(TaskbarEvent),
    TrayCommand(crate::tray::TrayCommand),
    /// O processo elevado de instalação/remoção do auxiliar terminou.
    HelperFinished {
        action: HelperAction,
        exit_code: i32,
    },
    Resumed,
    Shutdown,
}

/// Envio de eventos ao coordenador.
#[derive(Debug, Clone)]
pub struct BackendHandle {
    pub tx: Sender<BackendEvent>,
}

impl BackendHandle {
    pub fn send(&self, event: BackendEvent) -> bool {
        self.tx.send(event).is_ok()
    }
}

/// Portas de saída do coordenador (workers, barra, painel, bandeja e shell).
///
/// A trait permite testar o coordenador com portas falsas, sem Win32.
pub trait BackendPorts {
    fn sensor_refresh(&mut self);
    fn sensor_set_interval(&mut self, interval: Duration);
    fn weather_configure(
        &mut self,
        location: LocationSetting,
        refresh: RefreshConfig,
        language: Language,
    );
    fn weather_refresh_now(&mut self);
    fn weather_search(&mut self, conn_id: u64, request_id: u64, query: String);
    fn persist_save(&mut self, request_id: u64, config: Config);
    fn taskbar_set_model(&mut self, model: StripModel);
    fn monitors(&mut self, language: Language) -> Vec<MonitorInfo>;
    fn taskbar_set_placement(&mut self, placement: TaskbarPlacement);
    fn taskbar_set_tray_only(&mut self, tray_only: bool);
    fn panel_open(&mut self, tab: Option<PanelTab>);
    fn notify_control(&mut self, message: ControlMsg);
    fn open_external(&mut self, url: &str) -> Result<(), String>;
    fn open_logs(&mut self) -> Result<(), String>;
    /// Estado efetivo do início com o Windows, lido do registro a cada snapshot.
    fn startup_effective(&mut self) -> bool;
    /// Aplica `autostart::set` no registro (falha vira `SaveFailed` sem salvar config).
    fn autostart_set(&mut self, enabled: bool) -> Result<(), String>;
    fn schedule_resume_refresh(&mut self);
    /// Dispara o auxiliar elevado (ShellExecuteExW `runas`) sem bloquear o coordenador;
    /// o resultado chega depois como `BackendEvent::HelperFinished`.
    fn launch_helper_setup(&mut self, action: HelperAction);
    /// Lê a memória compartilhada da CPU uma vez (após instalação bem-sucedida).
    fn sample_cpu_reading(&mut self) -> Result<CpuReading, CpuIpcError>;
    fn shutdown(&mut self);
}

/// Opções para subir o coordenador real.
pub struct BackendOptions {
    pub config_dir: PathBuf,
    pub panel: Arc<PanelController>,
    pub panel_events: Receiver<PanelEvent>,
    pub control: ControlNotifier,
    pub fake: bool,
}

/// Dono da thread do coordenador.
pub struct BackendRuntime {
    handle: BackendHandle,
    join: Option<JoinHandle<()>>,
}

impl BackendRuntime {
    pub fn handle(&self) -> BackendHandle {
        self.handle.clone()
    }

    /// Encerra o coordenador e seus workers. Idempotente.
    pub fn shutdown(&mut self) {
        let _ = self.handle.tx.send(BackendEvent::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for BackendRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Sobe a thread do coordenador e todos os workers/barra.
pub fn spawn(options: BackendOptions) -> std::io::Result<BackendRuntime> {
    let (tx, rx) = mpsc::channel::<BackendEvent>();
    let handle = BackendHandle { tx: tx.clone() };
    let join = thread::Builder::new()
        .name("monitor-backend".to_owned())
        .spawn(move || backend_thread(options, tx, rx))?;
    Ok(BackendRuntime {
        handle,
        join: Some(join),
    })
}

fn forward<T: Send + 'static>(
    name: &str,
    rx: Receiver<T>,
    tx: Sender<BackendEvent>,
    wrap: impl Fn(T) -> BackendEvent + Send + 'static,
) {
    let _ = thread::Builder::new().name(name.to_owned()).spawn(move || {
        while let Ok(value) = rx.recv() {
            if tx.send(wrap(value)).is_err() {
                break;
            }
        }
    });
}

fn backend_thread(options: BackendOptions, tx: Sender<BackendEvent>, rx: Receiver<BackendEvent>) {
    let BackendOptions {
        config_dir,
        panel,
        panel_events,
        control,
        fake,
    } = options;

    // Ponte do painel: PanelEvent -> BackendEvent::Panel.
    {
        let tx = tx.clone();
        let _ = thread::Builder::new()
            .name("monitor-panel-bridge".to_owned())
            .spawn(move || {
                for event in panel_events {
                    if tx.send(BackendEvent::Panel(event)).is_err() {
                        break;
                    }
                }
            });
    }

    let store = monitor_core::config_store::ConfigStore::new(config_dir.clone());
    let load = store.load();
    let load_status = map_load_status(&load.status);

    // Sensores.
    let (sensor_tx, sensor_rx) = mpsc::channel();
    forward(
        "monitor-sensors-bridge",
        sensor_rx,
        tx.clone(),
        BackendEvent::Sensors,
    );
    let initial_interval = Duration::from_secs(load.config.refresh.sensors_secs.max(1) as u64);
    let sensors = sensors::spawn(initial_interval, fake, sensor_tx);

    // Clima.
    let (weather_tx, weather_rx) = mpsc::channel();
    forward(
        "monitor-weather-bridge",
        weather_rx,
        tx.clone(),
        BackendEvent::Weather,
    );
    let weather_worker = if fake {
        weather::spawn_fake(weather_tx)
    } else {
        weather::spawn(
            Arc::new(WinHttpClient::default()),
            config_dir.join("weather-cache.json"),
            weather_tx,
        )
    };

    // Persistência.
    let persistence = persistence::spawn(config_dir.clone());

    // Barra.
    let (taskbar_tx, taskbar_rx) = mpsc::channel::<TaskbarEvent>();
    {
        let tx = tx.clone();
        let _ = thread::Builder::new()
            .name("monitor-taskbar-bridge".to_owned())
            .spawn(move || {
                while let Ok(event) = taskbar_rx.recv() {
                    if tx.send(map_taskbar_event(event)).is_err() {
                        break;
                    }
                }
            });
    }
    let taskbar = TaskbarHandle::spawn(taskbar_tx);
    // Em modo fake o registro é em memória: nenhum teste ou execução fake toca HKCU.
    let exe_path = std::env::current_exe().ok();
    let registry: Box<dyn RegistryOps> = if fake {
        Box::new(FakeRegistryOps::shared())
    } else {
        Box::new(WinRegistryOps)
    };

    let mut ports = RealPorts {
        sensors,
        weather: weather_worker,
        persistence,
        taskbar,
        panel,
        control,
        config_dir,
        registry,
        exe_path,
        fake,
        events: tx.clone(),
    };

    let mut coordinator = Coordinator::new(load, load_status, Box::new(SystemClock));
    coordinator.boot(&mut ports);

    while let Ok(event) = rx.recv() {
        let shutdown = matches!(event, BackendEvent::Shutdown);
        coordinator.handle_event(event, &mut ports);
        if shutdown {
            break;
        }
    }
    ports.shutdown();
}

/// Traduz eventos da thread da barra nos eventos do coordenador.
///
/// `Resumed` vira o evento próprio do coordenador (que agenda a atualização
/// coordenada depois de 2 s); os demais seguem como `Taskbar`.
fn map_taskbar_event(event: TaskbarEvent) -> BackendEvent {
    match event {
        TaskbarEvent::PlacementChanged(mode) => BackendEvent::PlacementChanged(mode),
        TaskbarEvent::Resumed => BackendEvent::Resumed,
        other => BackendEvent::Taskbar(other),
    }
}

/// Converte o status de carga do `ConfigStore` no tipo do protocolo.
pub fn map_load_status(status: &LoadStatus) -> ConfigLoadStatus {
    match status {
        LoadStatus::Normal => ConfigLoadStatus::Normal,
        LoadStatus::FromBackup => ConfigLoadStatus::FromBackup,
        LoadStatus::DefaultsAfterCorruption { quarantined } => {
            ConfigLoadStatus::DefaultsAfterCorruption {
                quarantined_path: quarantined.display().to_string(),
            }
        }
        LoadStatus::FutureVersion => ConfigLoadStatus::FutureVersion,
    }
}

struct RealPorts {
    sensors: SensorWorker,
    weather: WeatherWorker,
    persistence: PersistenceWorker,
    taskbar: TaskbarHandle,
    panel: Arc<PanelController>,
    control: ControlNotifier,
    config_dir: PathBuf,
    registry: Box<dyn RegistryOps>,
    exe_path: Option<PathBuf>,
    fake: bool,
    events: Sender<BackendEvent>,
}

impl RealPorts {
    fn open_logs_dir(&self) -> Result<(), String> {
        let logs = self.config_dir.join("logs");
        std::fs::create_dir_all(&logs)
            .map_err(|error| format!("não foi possível criar a pasta de logs: {error}"))?;
        let target = std::fs::canonicalize(&logs).unwrap_or(logs);
        // `canonicalize` devolve `\\?\C:\...`; o Explorer não abre bem caminhos
        // verbatim, então remove o prefixo antes de chamar ShellExecuteW("explore").
        let target = strip_verbatim_prefix(&target);
        shell_execute("explore", &target.to_string_lossy())
    }
}

/// Remove o prefixo verbatim `\\?\` de um caminho absoluto (`\\?\C:\...` vira
/// `C:\...`; `\\?\UNC\servidor\share` vira `\\servidor\share`). Caminhos sem
/// prefixo, relativos ou de dispositivo sem unidade ficam inalterados.
pub fn strip_verbatim_prefix(path: &std::path::Path) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return std::path::PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return std::path::PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

impl BackendPorts for RealPorts {
    fn sensor_refresh(&mut self) {
        self.sensors.refresh();
    }

    fn sensor_set_interval(&mut self, interval: Duration) {
        self.sensors.set_interval(interval);
    }

    fn weather_configure(
        &mut self,
        location: LocationSetting,
        refresh: RefreshConfig,
        language: Language,
    ) {
        self.weather.configure(location, refresh, language);
    }

    fn weather_refresh_now(&mut self) {
        self.weather.refresh_now();
    }

    fn weather_search(&mut self, conn_id: u64, request_id: u64, query: String) {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.weather.search(query, reply_tx);
        let events = self.events.clone();
        let _ = thread::Builder::new()
            .name("monitor-places-waiter".to_owned())
            .spawn(move || {
                let result = reply_rx.recv().unwrap_or_else(|_| {
                    Err(WeatherError::InvalidResponse(
                        "weather worker unavailable".to_string(),
                    ))
                });
                let _ = events.send(BackendEvent::PlacesResult {
                    conn_id,
                    request_id,
                    result,
                });
            });
    }

    fn persist_save(&mut self, request_id: u64, config: Config) {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.persistence.save(config, reply_tx);
        let events = self.events.clone();
        let _ = thread::Builder::new()
            .name("monitor-save-waiter".to_owned())
            .spawn(move || {
                let result = reply_rx.recv().unwrap_or_else(|_| {
                    Err(StoreError::Io(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        "thread de persistência encerrada",
                    )))
                });
                let _ = events.send(BackendEvent::SaveResult { request_id, result });
            });
    }

    fn taskbar_set_model(&mut self, model: StripModel) {
        self.taskbar.set_model(model);
    }

    fn monitors(&mut self, language: Language) -> Vec<MonitorInfo> {
        crate::platform::monitor::enumerate_monitors(language)
    }

    fn taskbar_set_placement(&mut self, placement: TaskbarPlacement) {
        self.taskbar.set_placement(placement);
    }

    fn taskbar_set_tray_only(&mut self, tray_only: bool) {
        self.taskbar.set_tray_only(tray_only);
    }

    fn panel_open(&mut self, tab: Option<PanelTab>) {
        self.panel.open(tab);
    }

    fn notify_control(&mut self, message: ControlMsg) {
        self.control.send(message);
    }

    fn open_external(&mut self, url: &str) -> Result<(), String> {
        shell_execute("open", url)
    }

    fn open_logs(&mut self) -> Result<(), String> {
        self.open_logs_dir()
    }

    fn startup_effective(&mut self) -> bool {
        match &self.exe_path {
            Some(exe_path) => autostart::is_enabled_with_ops(self.registry.as_ref(), exe_path),
            None => false,
        }
    }

    fn autostart_set(&mut self, enabled: bool) -> Result<(), String> {
        let Some(exe_path) = &self.exe_path else {
            return Err("não foi possível descobrir o executável atual".to_string());
        };
        autostart::set_with_ops(self.registry.as_ref(), enabled, exe_path)
            .map_err(|error| error.to_string())
    }

    /// Retomada de energia: uma única atualização coordenada depois de 2 s
    /// (sensores e clima via `RefreshRequested`, que respeita o descanso do clima).
    /// O probe da barra é acordado pela própria thread da barra no timer de 2 s.
    fn schedule_resume_refresh(&mut self) {
        let events = self.events.clone();
        let _ = thread::Builder::new()
            .name("monitor-resume-delay".to_owned())
            .spawn(move || {
                thread::sleep(Duration::from_secs(2));
                let _ = events.send(BackendEvent::Taskbar(TaskbarEvent::RefreshRequested));
            });
    }

    fn launch_helper_setup(&mut self, action: HelperAction) {
        if self.fake {
            // Modo fake nunca abre UAC nem toca no SCM: simula a conclusão.
            let exit_code = match action {
                HelperAction::Activate => setup_cpu::EXIT_OK_INSTALL,
                HelperAction::Remove => setup_cpu::EXIT_OK_REMOVE,
            };
            let _ = self
                .events
                .send(BackendEvent::HelperFinished { action, exit_code });
            return;
        }
        let events = self.events.clone();
        let _ = thread::Builder::new()
            .name("monitor-cpu-setup".to_owned())
            .spawn(move || {
                let mode = match action {
                    HelperAction::Activate => SetupMode::Install,
                    HelperAction::Remove => SetupMode::Remove,
                };
                let exit_code = setup_cpu::run_elevated(mode);
                let _ = events.send(BackendEvent::HelperFinished { action, exit_code });
            });
    }

    fn sample_cpu_reading(&mut self) -> Result<CpuReading, CpuIpcError> {
        if self.fake {
            return Ok(CpuReading {
                temp_c: 52.0,
                at_unix_ms: SystemClock.now_unix_ms(),
            });
        }
        let now_ms = SystemClock.now_unix_ms();
        CpuClient::open().and_then(|client| client.read(now_ms))
    }

    fn shutdown(&mut self) {
        self.sensors.shutdown();
        self.weather.shutdown();
        self.persistence.shutdown();
        self.taskbar.shutdown();
        self.panel.shutdown();
    }
}

fn shell_execute(verb: &str, target: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;

    let verb_wide: Vec<u16> = verb.encode_utf16().chain(std::iter::once(0)).collect();
    let target_wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb_wide.as_ptr()),
            PCWSTR(target_wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!(
            "ShellExecuteW falhou (código {})",
            result.0 as isize
        ))
    }
}

struct ActiveConnection {
    conn_id: u64,
    sink: UiSink,
}

struct PendingSave {
    request_id: u64,
    /// Comando do painel que espera resposta; `None` em saves silenciosos (boot/bandeja).
    command_id: Option<u64>,
    sink: Option<UiSink>,
    candidate: Config,
    /// `true` depois de entregue à thread de persistência (inclusive se ainda em voo).
    submitted: bool,
}

struct PendingHelper {
    action: HelperAction,
    command_id: u64,
    /// Conexão que enviou o comando; a resposta é descartada se ela desconectar.
    sink: UiSink,
}

/// Núcleo do coordenador, testável com portas falsas.
pub struct Coordinator {
    config: Config,
    save_status: SaveStatus,
    config_load_status: ConfigLoadStatus,
    readings: ReadingsView,
    weather: WeatherView,
    helper: monitor_core::ui_ipc::HelperStatus,
    placement: PlacementMode,
    monitors: Vec<MonitorInfo>,
    last_manual_refresh: Option<i64>,
    conn: Option<ActiveConnection>,
    pending_saves: VecDeque<PendingSave>,
    pending_helper: Option<PendingHelper>,
    next_save_request: u64,
    last_indicators: Option<Vec<monitor_core::domain::IndicatorView>>,
    last_strip_language: Option<Language>,
    startup_effective: bool,
    clock: Box<dyn Clock>,
}

impl Coordinator {
    pub fn new(
        load: ConfigLoad,
        config_load_status: ConfigLoadStatus,
        clock: Box<dyn Clock>,
    ) -> Self {
        let language = load.config.language;
        Self {
            config: load.config,
            save_status: SaveStatus::Idle,
            config_load_status,
            readings: ReadingsView {
                gpu: ReadingState::Loading,
                cpu: ReadingState::Loading,
            },
            weather: weather_loading(language),
            helper: monitor_core::ui_ipc::HelperStatus::NotInstalled,
            placement: PlacementMode::Hidden,
            monitors: Vec::new(),
            last_manual_refresh: None,
            conn: None,
            pending_saves: VecDeque::new(),
            pending_helper: None,
            next_save_request: 1,
            last_indicators: None,
            last_strip_language: None,
            startup_effective: false,
            clock,
        }
    }

    /// Efeitos iniciais: configura workers e barra, reconcilia o autostart com o
    /// registro e publica o primeiro snapshot.
    pub fn boot(&mut self, ports: &mut dyn BackendPorts) {
        ports.sensor_set_interval(Duration::from_secs(
            self.config.refresh.sensors_secs.max(1) as u64
        ));
        ports.weather_configure(
            self.config.weather.location.clone(),
            self.config.refresh,
            self.config.language,
        );
        if matches!(self.config.tray.mode, TrayMode::TrayOnly) {
            ports.taskbar_set_tray_only(true);
        }
        self.startup_effective = ports.startup_effective();
        if autostart::reconcile_startup(&mut self.config, self.startup_effective) {
            // Persiste o valor reconciliado pelo fluxo normal (save silencioso).
            self.enqueue_background_save(self.config.clone(), ports);
        }
        self.monitors = ports.monitors(self.config.language);
        ports.taskbar_set_placement((&self.config.tray).into());
        self.publish(ports);
    }

    pub fn snapshot(&self) -> AppSnapshot {
        build_snapshot(&AppSnapshotInput {
            version: env!("CARGO_PKG_VERSION"),
            save_status: &self.save_status,
            config_load_status: &self.config_load_status,
            config: &self.config,
            monitors: &self.monitors,
            readings: &self.readings,
            weather: &self.weather,
            helper: &self.helper,
            placement_mode: self.placement,
            startup_effective: self.startup_effective,
        })
    }

    pub fn handle_event(&mut self, event: BackendEvent, ports: &mut dyn BackendPorts) {
        match event {
            BackendEvent::Panel(event) => self.on_panel_event(event, ports),
            BackendEvent::Sensors(update) => {
                if !update.changed {
                    return;
                }
                self.readings.gpu = update.gpu;
                self.readings.cpu = update.cpu;
                // Durante Installing/Removing o estado transitório prevalece até HelperFinished.
                if self.pending_helper.is_none() {
                    self.helper = derive_helper_status(&self.readings.cpu, self.config.language);
                }
                self.publish(ports);
            }
            BackendEvent::Weather(view) => {
                // Descarta resultado atrasado de outra localização (ex.: evento que já
                // estava no canal quando a configuração nova foi aplicada).
                if !weather_matches_location(&self.config.weather.location, &view) {
                    return;
                }
                if self.weather != view {
                    self.weather = view;
                    self.publish(ports);
                }
            }
            BackendEvent::PlacesResult {
                conn_id,
                request_id,
                result,
            } => self.on_places_result(conn_id, request_id, result),
            BackendEvent::SaveResult { request_id, result } => {
                self.on_save_result(request_id, result, ports);
            }
            BackendEvent::PlacementChanged(mode) => self.set_placement(mode, ports),
            BackendEvent::Taskbar(event) => self.on_taskbar_event(event, ports),
            BackendEvent::TrayCommand(command) => self.on_tray_command(command, ports),
            BackendEvent::HelperFinished { action, exit_code } => {
                self.on_helper_finished(action, exit_code, ports);
            }
            BackendEvent::Resumed => ports.schedule_resume_refresh(),
            BackendEvent::Shutdown => self.flush_pending_saves_on_shutdown(ports),
        }
    }

    fn publish(&mut self, ports: &mut dyn BackendPorts) {
        // O estado efetivo do autostart é lido do registro em todo snapshot publicado.
        self.startup_effective = ports.startup_effective();
        self.monitors = ports.monitors(self.config.language);
        let snapshot = self.snapshot();
        if let Some(conn) = &self.conn {
            let _ = conn.sink.send(UiServerMessage::Snapshot(snapshot.clone()));
        }
        let strip_model =
            StripModel::with_language(snapshot.indicators.clone(), self.config.language);
        let indicators_changed = self.last_indicators.as_ref() != Some(&snapshot.indicators);
        let strip_language_changed = self.last_strip_language != Some(self.config.language);
        if indicators_changed || strip_language_changed {
            ports.taskbar_set_model(strip_model);
            self.last_indicators = Some(snapshot.indicators.clone());
            self.last_strip_language = Some(self.config.language);
        }
        ports.notify_control(ControlMsg::Snapshot(Box::new(snapshot)));
    }

    fn reply(&self, sink: &UiSink, id: u64, result: Result<UiValue, UiError>) {
        let _ = sink.send(UiServerMessage::CommandResult { id, result });
    }

    fn on_panel_event(&mut self, event: PanelEvent, ports: &mut dyn BackendPorts) {
        match event {
            PanelEvent::Connected { conn_id, sink, .. } => {
                self.conn = Some(ActiveConnection {
                    conn_id,
                    sink: sink.clone(),
                });
                self.startup_effective = ports.startup_effective();
                let snapshot = self.snapshot();
                let _ = sink.send(UiServerMessage::Welcome {
                    protocol_version: UI_PROTOCOL_VERSION,
                    snapshot,
                });
            }
            PanelEvent::Message { conn_id, message } => {
                let Some(conn) = self.conn.as_ref().filter(|conn| conn.conn_id == conn_id) else {
                    return;
                };
                let sink = conn.sink.clone();
                match message {
                    UiClientMessage::Hello(_) => {
                        // A thread do painel já rejeita um segundo Hello; defesa extra.
                        let _ = sink.send(UiServerMessage::ProtocolMismatch {
                            supported: UI_PROTOCOL_VERSION,
                        });
                    }
                    UiClientMessage::Command { id, command } => {
                        self.on_command(conn_id, sink, id, command, ports);
                    }
                }
            }
            PanelEvent::Disconnected { conn_id } => {
                if self
                    .conn
                    .as_ref()
                    .is_some_and(|conn| conn.conn_id == conn_id)
                {
                    self.conn = None;
                }
            }
        }
    }

    fn on_command(
        &mut self,
        conn_id: u64,
        sink: UiSink,
        id: u64,
        command: UiCommand,
        ports: &mut dyn BackendPorts,
    ) {
        let now = self.clock.now_unix();
        let base = self
            .pending_saves
            .back()
            .map(|pending| &pending.candidate)
            .unwrap_or(&self.config);
        match validate_command(base, &command, now, self.last_manual_refresh) {
            Err(error) => self.reply(&sink, id, Err(error)),
            Ok(ConfigChange::Config(candidate)) => {
                // `SetStartup` altera o registro primeiro; se falhar, responde erro e
                // não grava config nem aplica `with_windows`.
                if let UiCommand::SetStartup { enabled } = command
                    && let Err(message) = ports.autostart_set(enabled)
                {
                    let message = fill(
                        strings(self.config.language).error_autostart,
                        &[("message", &message)],
                    );
                    self.reply(
                        &sink,
                        id,
                        Err(UiError::new(UiErrorCode::SaveFailed, message)),
                    );
                    return;
                }
                self.enqueue_save(sink, id, candidate, ports);
            }
            Ok(ConfigChange::SearchPlaces { query }) => {
                ports.weather_search(conn_id, id, query);
            }
            Ok(ConfigChange::RefreshNow { result }) => {
                if let UiValue::Refreshed {
                    sensors_updated,
                    weather_updated,
                    ..
                } = &result
                {
                    if *sensors_updated {
                        ports.sensor_refresh();
                    }
                    if *weather_updated {
                        ports.weather_refresh_now();
                        self.last_manual_refresh = Some(now);
                    }
                }
                self.reply(&sink, id, Ok(result));
            }
            Ok(ConfigChange::OpenExternal { url }) => {
                let response = match ports.open_external(&url) {
                    Ok(()) => Ok(UiValue::None),
                    Err(message) => Err(UiError::new(
                        UiErrorCode::Internal,
                        fill(
                            strings(self.config.language).error_open_external,
                            &[("message", &message)],
                        ),
                    )),
                };
                self.reply(&sink, id, response);
            }
            Ok(ConfigChange::OpenLogs) => {
                let response = match ports.open_logs() {
                    Ok(()) => Ok(UiValue::None),
                    Err(message) => Err(UiError::new(
                        UiErrorCode::Internal,
                        fill(
                            strings(self.config.language).error_open_logs,
                            &[("message", &message)],
                        ),
                    )),
                };
                self.reply(&sink, id, response);
            }
            Ok(ConfigChange::Helper(action)) => {
                self.on_helper_command(sink, id, action, ports);
            }
        }
    }

    fn on_helper_command(
        &mut self,
        sink: UiSink,
        command_id: u64,
        action: HelperAction,
        ports: &mut dyn BackendPorts,
    ) {
        match plan_helper_request(&self.helper, action) {
            HelperRequestOutcome::Busy => self.reply(
                &sink,
                command_id,
                Err(UiError::new(
                    UiErrorCode::Busy,
                    strings(self.config.language).error_helper_busy,
                )),
            ),
            HelperRequestOutcome::NoOp => {
                self.reply(&sink, command_id, Ok(UiValue::None));
            }
            HelperRequestOutcome::Start(action) => {
                self.helper = match action {
                    HelperAction::Activate => HelperStatus::Installing,
                    HelperAction::Remove => HelperStatus::Removing,
                };
                self.pending_helper = Some(PendingHelper {
                    action,
                    command_id,
                    sink,
                });
                self.publish(ports);
                ports.launch_helper_setup(action);
            }
        }
    }

    fn on_helper_finished(
        &mut self,
        action: HelperAction,
        exit_code: i32,
        ports: &mut dyn BackendPorts,
    ) {
        let Some(pending) = self.pending_helper.take() else {
            return;
        };
        if pending.action != action {
            self.pending_helper = Some(pending);
            return;
        }
        let result = match (action, exit_code) {
            (HelperAction::Activate, setup_cpu::EXIT_OK_INSTALL) => {
                let reading = ports.sample_cpu_reading();
                self.helper = helper_status_from_reading(reading, self.config.language);
                ports.sensor_refresh();
                Ok(UiValue::None)
            }
            (HelperAction::Remove, setup_cpu::EXIT_OK_REMOVE) => {
                self.helper = HelperStatus::NotInstalled;
                ports.sensor_refresh();
                Ok(UiValue::None)
            }
            _ => {
                let language = self.config.language;
                self.helper = setup_cpu::exit_code_to_status(exit_code, language);
                Err(UiError::new(
                    UiErrorCode::Internal,
                    setup_cpu::exit_code_message(language, exit_code),
                ))
            }
        };
        self.publish(ports);
        let _ = pending.sink.send(UiServerMessage::CommandResult {
            id: pending.command_id,
            result,
        });
    }

    fn enqueue_save(
        &mut self,
        sink: UiSink,
        command_id: u64,
        candidate: Config,
        ports: &mut dyn BackendPorts,
    ) {
        if self.pending_saves.len() >= MAX_PENDING_SAVES {
            self.reply(
                &sink,
                command_id,
                Err(UiError::new(
                    UiErrorCode::Busy,
                    strings(self.config.language).error_too_many_pending,
                )),
            );
            return;
        }
        let request_id = self.next_save_request;
        self.next_save_request = self.next_save_request.wrapping_add(1).max(1);
        let send_now = self.pending_saves.is_empty();
        self.pending_saves.push_back(PendingSave {
            request_id,
            command_id: Some(command_id),
            sink: Some(sink),
            candidate,
            submitted: false,
        });
        if send_now {
            let front = self.pending_saves.front_mut().expect("fila não vazia");
            front.submitted = true;
            ports.persist_save(front.request_id, front.candidate.clone());
        }
    }

    /// Enfileira um save sem painel/UI esperando resposta (boot ou menu da bandeja).
    fn enqueue_background_save(&mut self, candidate: Config, ports: &mut dyn BackendPorts) {
        if self.pending_saves.len() >= MAX_PENDING_SAVES {
            return;
        }
        let request_id = self.next_save_request;
        self.next_save_request = self.next_save_request.wrapping_add(1).max(1);
        let send_now = self.pending_saves.is_empty();
        self.pending_saves.push_back(PendingSave {
            request_id,
            command_id: None,
            sink: None,
            candidate,
            submitted: false,
        });
        if send_now {
            let front = self.pending_saves.front_mut().expect("fila não vazia");
            front.submitted = true;
            ports.persist_save(front.request_id, front.candidate.clone());
        }
    }

    /// Encerramento: entrega à persistência, em ordem, os candidatos que ainda não
    /// tinham sido enviados (a fila é limitada a [`MAX_PENDING_SAVES`]). A thread de
    /// persistência processa os `Save` antes do `Shutdown`, então o último candidato
    /// (o mais recente) vence em disco.
    fn flush_pending_saves_on_shutdown(&mut self, ports: &mut dyn BackendPorts) {
        for pending in self.pending_saves.drain(..) {
            if !pending.submitted {
                ports.persist_save(pending.request_id, pending.candidate);
            }
        }
    }

    fn on_tray_command(&mut self, command: TrayCommand, ports: &mut dyn BackendPorts) {
        match command {
            TrayCommand::OpenSettings(tab) => ports.panel_open(tab),
            TrayCommand::RefreshNow => self.refresh_all_without_ui(ports),
            TrayCommand::SetIndicatorVisible(kind, visible) => {
                let now = self.clock.now_unix();
                let outcome = {
                    let base = self
                        .pending_saves
                        .back()
                        .map(|pending| &pending.candidate)
                        .unwrap_or(&self.config);
                    validate_command(
                        base,
                        &UiCommand::SetIndicatorVisible { kind, visible },
                        now,
                        self.last_manual_refresh,
                    )
                };
                match outcome {
                    Ok(ConfigChange::Config(candidate)) => {
                        self.enqueue_background_save(candidate, ports);
                    }
                    Ok(_) => {}
                    Err(error) => {
                        crate::debug_log(&format!(
                            "bandeja: alteração de indicador recusada: {}",
                            error.message
                        ));
                    }
                }
            }
            TrayCommand::Quit => ports.notify_control(ControlMsg::Quit),
        }
    }

    fn on_save_result(
        &mut self,
        request_id: u64,
        result: Result<(), StoreError>,
        ports: &mut dyn BackendPorts,
    ) {
        let Some(front) = self.pending_saves.front() else {
            return;
        };
        if front.request_id != request_id {
            // Resultado de pedido já descartado (por exemplo, depois de falha).
            return;
        }
        match result {
            Ok(()) => {
                let pending = self.pending_saves.pop_front().expect("frente existe");
                let old = std::mem::replace(&mut self.config, pending.candidate);
                self.save_status = SaveStatus::Saved {
                    at_unix_ms: self.clock.now_unix_ms(),
                };
                self.apply_config_effects(&old, ports);
                self.publish(ports);
                if let (Some(sink), Some(command_id)) = (&pending.sink, pending.command_id) {
                    self.reply(sink, command_id, Ok(UiValue::None));
                }
                if let Some(next) = self.pending_saves.front_mut() {
                    next.submitted = true;
                    ports.persist_save(next.request_id, next.candidate.clone());
                }
            }
            Err(error) => {
                let message = error.localized(self.config.language);
                let failed: Vec<PendingSave> = self.pending_saves.drain(..).collect();
                self.save_status = SaveStatus::Failed {
                    message: message.clone(),
                };
                self.publish(ports);
                for pending in failed {
                    if let (Some(sink), Some(command_id)) = (&pending.sink, pending.command_id) {
                        self.reply(
                            sink,
                            command_id,
                            Err(UiError::new(UiErrorCode::SaveFailed, message.clone())),
                        );
                    }
                }
            }
        }
    }

    fn apply_config_effects(&mut self, old: &Config, ports: &mut dyn BackendPorts) {
        if old.refresh.sensors_secs != self.config.refresh.sensors_secs {
            ports.sensor_set_interval(Duration::from_secs(
                self.config.refresh.sensors_secs.max(1) as u64
            ));
        }
        let language_changed = old.language != self.config.language;
        if old.weather.location != self.config.weather.location {
            // Troca de localização (ou limpeza): o clima da localização anterior deixa
            // de ser exibido na hora; o worker publica Loading/needs-location ou o cache
            // da nova localização antes de qualquer HTTP.
            self.weather = if matches!(self.config.weather.location, LocationSetting::Unset) {
                weather_needs_location(self.config.language)
            } else {
                weather_loading(self.config.language)
            };
        }
        if old.weather.location != self.config.weather.location
            || old.refresh.weather_mins != self.config.refresh.weather_mins
            || language_changed
        {
            ports.weather_configure(
                self.config.weather.location.clone(),
                self.config.refresh,
                self.config.language,
            );
        }
        let old_tray_only = matches!(old.tray.mode, TrayMode::TrayOnly);
        let new_tray_only = matches!(self.config.tray.mode, TrayMode::TrayOnly);
        if old_tray_only != new_tray_only {
            ports.taskbar_set_tray_only(new_tray_only);
        }
        // Posições só mudam pelo arrasto/reset no host, que já aplicou localmente antes de
        // avisar; empurrar posições de um save antigo depois de outro arrasto faria a faixa
        // voltar. Troca de monitor envia a configuração mais recente inteira.
        if old.tray.monitor != self.config.tray.monitor {
            ports.taskbar_set_placement((&self.config.tray).into());
        }
    }

    fn on_places_result(
        &mut self,
        conn_id: u64,
        request_id: u64,
        result: Result<Vec<monitor_core::config::Place>, WeatherError>,
    ) {
        let Some(conn) = self.conn.as_ref().filter(|conn| conn.conn_id == conn_id) else {
            return;
        };
        let response = match result {
            Ok(places) => Ok(UiValue::Places(places)),
            Err(error) => Err(weather_error_to_ui_error(error, self.config.language)),
        };
        self.reply(&conn.sink, request_id, response);
    }

    fn set_placement(&mut self, mode: PlacementMode, ports: &mut dyn BackendPorts) {
        if self.placement != mode {
            self.placement = mode;
            self.publish(ports);
        }
    }

    fn on_taskbar_event(&mut self, event: TaskbarEvent, ports: &mut dyn BackendPorts) {
        match event {
            TaskbarEvent::PlacementChanged(mode) => self.set_placement(mode, ports),
            TaskbarEvent::SegmentClicked(kind) => {
                let tab = match kind {
                    IndicatorKind::Gpu | IndicatorKind::Cpu => PanelTab::Panel,
                    IndicatorKind::Weather => PanelTab::Climate,
                };
                ports.panel_open(Some(tab));
            }
            // Abertura padrão: sem `--tab`, o painel decide (Clima na primeira execução).
            TaskbarEvent::OpenSettingsRequested => ports.panel_open(None),
            TaskbarEvent::RefreshRequested => self.refresh_all_without_ui(ports),
            TaskbarEvent::QuitRequested => ports.notify_control(ControlMsg::Quit),
            TaskbarEvent::HoverChanged(_) => {}
            TaskbarEvent::PositionChanged { monitor, gap_dip } => {
                if gap_dip < 0 {
                    return;
                }
                let base = self
                    .pending_saves
                    .back()
                    .map(|pending| &pending.candidate)
                    .unwrap_or(&self.config);
                let mut candidate = base.clone();
                candidate.tray.positions.insert(monitor, gap_dip);
                if candidate.validate().is_ok() {
                    self.enqueue_background_save(candidate, ports);
                }
            }
            // O host converte o pedido em `PositionChanged { gap_dip: 0 }`.
            TaskbarEvent::ResetPositionRequested => {}
            TaskbarEvent::Resumed => ports.schedule_resume_refresh(),
            TaskbarEvent::DisplayChanged => self.publish(ports),
        }
    }

    fn refresh_all_without_ui(&mut self, ports: &mut dyn BackendPorts) {
        let now = self.clock.now_unix();
        if let Ok(ConfigChange::RefreshNow { result }) = validate_command(
            &self.config,
            &UiCommand::RefreshNow { kind: None },
            now,
            self.last_manual_refresh,
        ) && let UiValue::Refreshed {
            sensors_updated,
            weather_updated,
            ..
        } = result
        {
            if sensors_updated {
                ports.sensor_refresh();
            }
            if weather_updated {
                ports.weather_refresh_now();
                self.last_manual_refresh = Some(now);
            }
        }
    }
}

/// Diz se uma atualização de clima pertence à localização configurada no momento.
///
/// Estados sem lugar (`Loading`, `Localização não definida`, `Sem conexão`) são
/// sempre aceitos; um clima com lugar só é aceito se casar com a configuração.
fn weather_matches_location(location: &LocationSetting, view: &WeatherView) -> bool {
    let Some(place) = &view.place else {
        return true;
    };
    match location {
        LocationSetting::Unset => false,
        LocationSetting::Manual { place: wanted } => {
            place.name == wanted.name
                && (place.latitude - wanted.latitude).abs() < 1e-6
                && (place.longitude - wanted.longitude).abs() < 1e-6
        }
        LocationSetting::Ip => matches!(
            place.source,
            PlaceSource::IpWhoIs | PlaceSource::IpData | PlaceSource::FreeIpApi
        ),
    }
}

fn weather_error_to_ui_error(error: WeatherError, language: Language) -> UiError {
    let t = strings(language);
    match error {
        WeatherError::InvalidInput(message) => UiError::new(UiErrorCode::InvalidInput, message),
        WeatherError::NoLocation => UiError::new(UiErrorCode::NoLocation, t.error_location_not_set),
        WeatherError::RateLimited { retry_after_secs } => UiError {
            code: UiErrorCode::Internal,
            message: t.error_weather_rate_limited.to_string(),
            retry_after_secs,
        },
        other => UiError::new(UiErrorCode::Internal, other.localized_message(language)),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::time::Duration;

    use monitor_core::config::{
        CpuIconChoice, FallbackIconMode, GpuIconChoice, MonitorChoice, Place, PlaceSource,
        RefreshKind, Theme, WeatherIconChoice,
    };
    use monitor_core::config_store::StoreError;
    use monitor_core::cpu_ipc::{CpuIpcError, CpuReading};
    use monitor_core::domain::{IconKind, IndicatorKind, IndicatorState, UnavailableReason};
    use monitor_core::sensors::SensorUpdate;
    use monitor_core::ui_ipc::{HelperStatus, UiClientMessage, UiCommand, UiValue};

    use super::*;
    use crate::setup_cpu::{exit_code_message, exit_code_to_status};
    use crate::state::{HelperAction, weather_needs_location, weather_ready};

    #[derive(Clone)]
    struct TestClock {
        ms: Arc<AtomicI64>,
    }

    impl TestClock {
        fn new(unix_secs: i64) -> Self {
            Self {
                ms: Arc::new(AtomicI64::new(unix_secs * 1000)),
            }
        }

        fn set(&self, unix_secs: i64) {
            self.ms.store(unix_secs * 1000, Ordering::SeqCst);
        }

        fn advance(&self, secs: i64) {
            self.ms.fetch_add(secs * 1000, Ordering::SeqCst);
        }
    }

    impl Clock for TestClock {
        fn now_unix(&self) -> i64 {
            self.ms.load(Ordering::SeqCst) / 1000
        }

        fn now_unix_ms(&self) -> i64 {
            self.ms.load(Ordering::SeqCst)
        }
    }

    struct MockPorts {
        sensor_refresh_calls: usize,
        sensor_intervals: Vec<Duration>,
        weather_configured: Vec<(LocationSetting, RefreshConfig, Language)>,
        weather_refresh_calls: usize,
        searches: Vec<(u64, u64, String)>,
        saves: Vec<(u64, Config)>,
        taskbar_models: Vec<StripModel>,
        taskbar_placements: Vec<TaskbarPlacement>,
        monitors: Vec<MonitorInfo>,
        monitor_languages: Vec<Language>,
        tray_only: Vec<bool>,
        panel_opens: Vec<Option<PanelTab>>,
        control_msgs: Vec<ControlMsg>,
        opened_urls: Vec<String>,
        open_logs_calls: usize,
        external_result: Result<(), String>,
        logs_result: Result<(), String>,
        registry_enabled: bool,
        autostart_result: Result<(), String>,
        autostart_set_calls: Vec<bool>,
        resume_schedules: usize,
        shutdown_calls: usize,
        launched_helpers: Vec<HelperAction>,
        cpu_sample: Result<CpuReading, CpuIpcError>,
    }

    impl MockPorts {
        fn new() -> Self {
            Self {
                sensor_refresh_calls: 0,
                sensor_intervals: Vec::new(),
                weather_configured: Vec::new(),
                weather_refresh_calls: 0,
                searches: Vec::new(),
                saves: Vec::new(),
                taskbar_models: Vec::new(),
                taskbar_placements: Vec::new(),
                monitors: Vec::new(),
                monitor_languages: Vec::new(),
                tray_only: Vec::new(),
                panel_opens: Vec::new(),
                control_msgs: Vec::new(),
                opened_urls: Vec::new(),
                open_logs_calls: 0,
                external_result: Ok(()),
                logs_result: Ok(()),
                registry_enabled: false,
                autostart_result: Ok(()),
                autostart_set_calls: Vec::new(),
                resume_schedules: 0,
                shutdown_calls: 0,
                launched_helpers: Vec::new(),
                cpu_sample: Ok(CpuReading {
                    temp_c: 52.0,
                    at_unix_ms: 1_000_000,
                }),
            }
        }
    }

    impl BackendPorts for MockPorts {
        fn sensor_refresh(&mut self) {
            self.sensor_refresh_calls += 1;
        }
        fn sensor_set_interval(&mut self, interval: Duration) {
            self.sensor_intervals.push(interval);
        }
        fn weather_configure(
            &mut self,
            location: LocationSetting,
            refresh: RefreshConfig,
            language: Language,
        ) {
            self.weather_configured.push((location, refresh, language));
        }
        fn weather_refresh_now(&mut self) {
            self.weather_refresh_calls += 1;
        }
        fn weather_search(&mut self, conn_id: u64, request_id: u64, query: String) {
            self.searches.push((conn_id, request_id, query));
        }
        fn persist_save(&mut self, request_id: u64, config: Config) {
            self.saves.push((request_id, config));
        }
        fn taskbar_set_model(&mut self, model: StripModel) {
            self.taskbar_models.push(model);
        }
        fn monitors(&mut self, language: Language) -> Vec<MonitorInfo> {
            self.monitor_languages.push(language);
            self.monitors.clone()
        }
        fn taskbar_set_placement(&mut self, placement: TaskbarPlacement) {
            self.taskbar_placements.push(placement);
        }
        fn taskbar_set_tray_only(&mut self, tray_only: bool) {
            self.tray_only.push(tray_only);
        }
        fn panel_open(&mut self, tab: Option<PanelTab>) {
            self.panel_opens.push(tab);
        }
        fn notify_control(&mut self, message: ControlMsg) {
            self.control_msgs.push(message);
        }
        fn open_external(&mut self, url: &str) -> Result<(), String> {
            self.opened_urls.push(url.to_string());
            self.external_result.clone()
        }
        fn open_logs(&mut self) -> Result<(), String> {
            self.open_logs_calls += 1;
            self.logs_result.clone()
        }
        fn startup_effective(&mut self) -> bool {
            self.registry_enabled
        }
        fn autostart_set(&mut self, enabled: bool) -> Result<(), String> {
            self.autostart_set_calls.push(enabled);
            let result = self.autostart_result.clone();
            if result.is_ok() {
                self.registry_enabled = enabled;
            }
            result
        }
        fn schedule_resume_refresh(&mut self) {
            self.resume_schedules += 1;
        }
        fn shutdown(&mut self) {
            self.shutdown_calls += 1;
        }
        fn launch_helper_setup(&mut self, action: HelperAction) {
            self.launched_helpers.push(action);
        }
        fn sample_cpu_reading(&mut self) -> Result<CpuReading, CpuIpcError> {
            self.cpu_sample
        }
    }

    fn manual_place() -> Place {
        Place {
            name: "São Paulo".to_string(),
            admin1: Some("São Paulo".to_string()),
            country_code: Some("BR".to_string()),
            latitude: -23.55,
            longitude: -46.63,
            timezone: Some("America/Sao_Paulo".to_string()),
            source: PlaceSource::Manual,
        }
    }

    fn manual_config() -> Config {
        let mut config = Config::default();
        config.weather.location = LocationSetting::Manual {
            place: manual_place(),
        };
        config
    }

    fn setup(config: Config) -> (Coordinator, TestClock, MockPorts) {
        let clock = TestClock::new(1000);
        let coordinator = Coordinator::new(
            ConfigLoad {
                config,
                status: LoadStatus::Normal,
            },
            ConfigLoadStatus::Normal,
            Box::new(clock.clone()),
        );
        let mut ports = MockPorts::new();
        let mut coordinator = coordinator;
        coordinator.boot(&mut ports);
        (coordinator, clock, ports)
    }

    fn connect(
        coordinator: &mut Coordinator,
        ports: &mut MockPorts,
        conn_id: u64,
    ) -> Receiver<UiServerMessage> {
        let (tx, rx) = mpsc::channel();
        coordinator.handle_event(
            BackendEvent::Panel(PanelEvent::Connected {
                conn_id,
                pid: 4242,
                sink: UiSink::from_sender(tx),
            }),
            ports,
        );
        rx
    }

    fn send_command(
        coordinator: &mut Coordinator,
        ports: &mut MockPorts,
        conn_id: u64,
        id: u64,
        command: UiCommand,
    ) {
        coordinator.handle_event(
            BackendEvent::Panel(PanelEvent::Message {
                conn_id,
                message: UiClientMessage::Command { id, command },
            }),
            ports,
        );
    }

    fn recv(rx: &Receiver<UiServerMessage>) -> UiServerMessage {
        rx.recv_timeout(Duration::from_secs(2))
            .expect("mensagem do coordenador")
    }

    fn sensor_update(gpu: f32, cpu: f32) -> SensorUpdate {
        SensorUpdate {
            gpu: ReadingState::Ok {
                value_c: gpu,
                at_unix_ms: 1_000_000,
            },
            gpu_adapter: Some("GPU".to_string()),
            gpu_source: None,
            cpu: ReadingState::Ok {
                value_c: cpu,
                at_unix_ms: 1_000_000,
            },
            changed: true,
        }
    }

    fn monitor_info(device: &str, primary: bool) -> MonitorInfo {
        MonitorInfo {
            device: device.to_string(),
            label: format!("Monitor {} · 1920×1080", if primary { 1 } else { 2 }),
            primary,
            has_taskbar: true,
        }
    }

    #[test]
    fn boot_sends_placement_and_snapshot_lists_monitors() {
        let clock = TestClock::new(1000);
        let mut coordinator = Coordinator::new(
            ConfigLoad {
                config: Config::default(),
                status: LoadStatus::Normal,
            },
            ConfigLoadStatus::Normal,
            Box::new(clock),
        );
        let mut ports = MockPorts::new();
        ports.monitors = vec![
            monitor_info("\\\\.\\DISPLAY1", true),
            monitor_info("\\\\.\\DISPLAY2", false),
        ];
        let expected_monitors = ports.monitors.clone();
        coordinator.boot(&mut ports);

        assert!(
            ports.taskbar_placements.contains(&TaskbarPlacement {
                monitor: MonitorChoice::Primary,
                positions: Default::default(),
            }),
            "{:?}",
            ports.taskbar_placements
        );
        assert_eq!(coordinator.snapshot().monitors, expected_monitors);
    }

    #[test]
    fn set_monitor_command_saves_and_pushes_placement() {
        let mut config = Config::default();
        config
            .tray
            .positions
            .insert("\\\\.\\DISPLAY2".to_string(), 180);
        let (mut coordinator, _clock, mut ports) = setup(config);
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        let placements_before = ports.taskbar_placements.len();

        let chosen = MonitorChoice::Specific {
            device: "\\\\.\\DISPLAY2".to_string(),
        };
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            5,
            UiCommand::SetMonitor {
                monitor: chosen.clone(),
            },
        );
        assert_eq!(ports.saves.len(), 1);
        assert_eq!(ports.saves[0].1.tray.monitor, chosen);
        assert!(rx.try_recv().is_err(), "sem resposta antes de gravar");

        let request_id = ports.saves[0].0;
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let _ = recv(&rx); // Snapshot
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("esperado CommandResult");
        };
        assert_eq!(id, 5);
        assert_eq!(result, Ok(UiValue::None));
        assert_eq!(ports.taskbar_placements.len(), placements_before + 1);
        let placement = ports.taskbar_placements.last().expect("colocação enviada");
        assert_eq!(placement.monitor, chosen);
        assert_eq!(
            placement.positions.get("\\\\.\\DISPLAY2"),
            Some(&180),
            "troca de monitor envia a configuração mais recente com posições"
        );
    }

    #[test]
    fn display_changed_event_republishes_snapshot() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        assert!(coordinator.snapshot().monitors.is_empty());

        let monitors = vec![
            monitor_info("\\\\.\\DISPLAY1", true),
            monitor_info("\\\\.\\DISPLAY2", false),
        ];
        ports.monitors = monitors.clone();
        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::DisplayChanged),
            &mut ports,
        );
        assert_eq!(coordinator.snapshot().monitors, monitors);
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot após DisplayChanged");
        };
        assert_eq!(snapshot.monitors, monitors);
    }

    #[test]
    fn position_changed_saves_gap_per_monitor() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        let placements_before = ports.taskbar_placements.len();

        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::PositionChanged {
                monitor: "\\\\.\\DISPLAY2".into(),
                gap_dip: 240,
            }),
            &mut ports,
        );
        assert_eq!(ports.saves.len(), 1);
        let (request_id, candidate) = ports.saves.last().cloned().expect("save enfileirado");
        assert_eq!(candidate.tray.positions.get("\\\\.\\DISPLAY2"), Some(&240));

        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        assert_eq!(
            coordinator.config.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&240)
        );
        assert_eq!(
            ports.taskbar_placements.len(),
            placements_before,
            "posição já aplicada pelo host não gera nova colocação"
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        assert_eq!(
            snapshot.config.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&240)
        );
        assert_eq!(
            coordinator
                .snapshot()
                .config
                .tray
                .positions
                .get("\\\\.\\DISPLAY2"),
            Some(&240)
        );
    }

    #[test]
    fn position_changed_zero_gap_is_valid_and_overwrites_saved_offset() {
        let mut config = Config::default();
        config.tray.positions.insert("\\\\.\\DISPLAY2".into(), 240);
        let (mut coordinator, _clock, mut ports) = setup(config);
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        let placements_before = ports.taskbar_placements.len();

        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::PositionChanged {
                monitor: "\\\\.\\DISPLAY2".into(),
                gap_dip: 0,
            }),
            &mut ports,
        );
        assert_eq!(ports.saves.len(), 1);
        let (request_id, candidate) = ports.saves[0].clone();
        assert_eq!(candidate.tray.positions.get("\\\\.\\DISPLAY2"), Some(&0));

        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        assert_eq!(
            coordinator.config.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&0)
        );
        assert_eq!(
            snapshot.config.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&0)
        );
        assert_eq!(
            ports.taskbar_placements.len(),
            placements_before,
            "posição já aplicada pelo host não gera nova colocação"
        );
    }

    #[test]
    fn position_changed_rejects_negative_or_too_large_gap() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        for gap_dip in [-1, 10_001] {
            coordinator.handle_event(
                BackendEvent::Taskbar(TaskbarEvent::PositionChanged {
                    monitor: "\\\\.\\DISPLAY2".into(),
                    gap_dip,
                }),
                &mut ports,
            );
        }
        assert!(ports.saves.is_empty());
        assert!(coordinator.config.tray.positions.is_empty());
        assert_eq!(ports.taskbar_placements.len(), 1);
    }

    #[test]
    fn position_changed_after_pending_save_uses_latest_candidate() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        let placements_before = ports.taskbar_placements.clone();

        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::PositionChanged {
                monitor: "\\\\.\\DISPLAY2".into(),
                gap_dip: 240,
            }),
            &mut ports,
        );
        assert_eq!(ports.saves.len(), 1);
        assert_eq!(
            ports.saves[0].1.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&240)
        );

        // Segundo evento chega antes do primeiro SaveResult: parte do candidato pendente.
        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::PositionChanged {
                monitor: "\\\\.\\DISPLAY2".into(),
                gap_dip: 120,
            }),
            &mut ports,
        );
        assert_eq!(
            ports.saves.len(),
            1,
            "segundo save só sai depois do primeiro"
        );
        assert_eq!(coordinator.pending_saves.len(), 2);
        let second_candidate = coordinator
            .pending_saves
            .back()
            .expect("segundo pendente")
            .candidate
            .clone();
        assert_eq!(
            second_candidate.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&120)
        );

        let first_request = ports.saves[0].0;
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: first_request,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        assert_eq!(
            coordinator.config.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&240)
        );
        assert_eq!(
            snapshot.config.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&240)
        );
        assert_eq!(
            ports.taskbar_placements, placements_before,
            "SaveResult antigo (240) não pode empurrar posição para o host"
        );
        assert_eq!(ports.saves.len(), 2, "primeiro ok libera o segundo save");
        assert_eq!(
            ports.saves[1].1.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&120)
        );

        let second_request = ports.saves[1].0;
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: second_request,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        assert_eq!(
            coordinator.config.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&120)
        );
        assert_eq!(
            snapshot.config.tray.positions.get("\\\\.\\DISPLAY2"),
            Some(&120)
        );
        assert_eq!(
            ports.taskbar_placements, placements_before,
            "nenhum SaveResult de PositionChanged pode empurrar posição antiga"
        );
    }

    #[test]
    fn reset_position_requested_is_host_only_or_zero() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        let placements_before = ports.taskbar_placements.len();

        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::ResetPositionRequested),
            &mut ports,
        );
        assert!(ports.saves.is_empty());
        assert!(coordinator.config.tray.positions.is_empty());
        assert_eq!(ports.taskbar_placements.len(), placements_before);
        assert!(rx.try_recv().is_err(), "sem snapshot novo");
    }

    #[test]
    fn boot_configures_workers_and_publishes_initial_state() {
        let (coordinator, _clock, ports) = setup(manual_config());
        assert_eq!(ports.sensor_intervals, vec![Duration::from_secs(5)]);
        assert_eq!(ports.weather_configured.len(), 1);
        assert_eq!(
            ports.weather_configured[0].0,
            manual_config().weather.location
        );
        assert_eq!(ports.weather_configured[0].1.sensors_secs, 5);
        assert_eq!(ports.taskbar_models.len(), 1);
        assert_eq!(ports.taskbar_models[0].segments.len(), 3);
        assert!(matches!(
            ports.control_msgs.first(),
            Some(ControlMsg::Snapshot(_))
        ));
        assert!(coordinator.conn.is_none());
    }

    #[test]
    fn boot_applies_tray_only_mode() {
        let mut config = Config::default();
        config.tray.mode = TrayMode::TrayOnly;
        let (_coordinator, _clock, ports) = setup(config);
        assert_eq!(ports.tray_only, vec![true]);
    }

    #[test]
    fn connected_panel_receives_welcome_then_snapshots_on_changes() {
        let (mut coordinator, _clock, mut ports) = setup(manual_config());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let welcome = recv(&rx);
        let UiServerMessage::Welcome {
            protocol_version,
            snapshot,
        } = welcome
        else {
            panic!("esperado Welcome, veio {welcome:?}");
        };
        assert_eq!(protocol_version, UI_PROTOCOL_VERSION);
        assert!(!snapshot.first_run);
        assert_eq!(snapshot.version, env!("CARGO_PKG_VERSION"));

        coordinator.handle_event(BackendEvent::Sensors(sensor_update(45.0, 52.0)), &mut ports);
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        let kinds: Vec<IndicatorKind> = snapshot.indicators.iter().map(|i| i.kind).collect();
        assert_eq!(
            kinds,
            vec![
                IndicatorKind::Gpu,
                IndicatorKind::Cpu,
                IndicatorKind::Weather
            ]
        );
        assert_eq!(snapshot.indicators[0].text, "45°");
        assert_eq!(snapshot.indicators[1].text, "52°");
        assert_eq!(snapshot.indicators[2].text, "—");
        assert_eq!(
            snapshot.helper,
            HelperStatus::Active {
                temp_c: 52.0,
                at_unix_ms: 1_000_000
            }
        );
        assert_eq!(snapshot.weather.state, IndicatorState::Loading);

        coordinator.handle_event(
            BackendEvent::Weather(weather_needs_location(Language::English)),
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot sem localização");
        };
        assert_eq!(snapshot.weather.state, IndicatorState::Unavailable);
        assert_eq!(snapshot.indicators[2].text, "—");

        let weather = weather_ready(
            Language::English,
            Some(&manual_place()),
            &monitor_core::weather::WeatherNow {
                temp_c: 28.0,
                code: 0,
                is_day: true,
                observed_at_unix: 1000,
                utc_offset_seconds: -10800,
                timezone: "America/Sao_Paulo".to_string(),
                provider: monitor_core::weather::WeatherProviderId::OpenMeteo,
                attribution: monitor_core::weather::WEATHER_ATTRIBUTION,
            },
            1000,
            monitor_core::weather::Freshness::Fresh,
        );
        coordinator.handle_event(BackendEvent::Weather(weather.clone()), &mut ports);
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot do clima");
        };
        assert_eq!(snapshot.weather, weather);
        assert_eq!(snapshot.indicators[2].text, "28°");
        // Modelo da faixa só é reenviado quando os indicadores mudam.
        let models_before = ports.taskbar_models.len();
        coordinator.handle_event(BackendEvent::Weather(weather), &mut ports);
        assert_eq!(ports.taskbar_models.len(), models_before);
        // Atualização sem mudança não gera snapshot.
        coordinator.handle_event(
            BackendEvent::Sensors(SensorUpdate {
                changed: false,
                ..sensor_update(45.0, 52.0)
            }),
            &mut ports,
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn refresh_now_without_location_updates_sensors_only_and_replies_refreshed() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx); // Welcome
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            9,
            UiCommand::RefreshNow { kind: None },
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("esperado CommandResult");
        };
        assert_eq!(id, 9);
        assert_eq!(
            result,
            Ok(UiValue::Refreshed {
                sensors_updated: true,
                weather_updated: false,
                weather_retry_after_secs: None,
            })
        );
        assert_eq!(ports.sensor_refresh_calls, 1);
        assert_eq!(ports.weather_refresh_calls, 0);

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            10,
            UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("esperado CommandResult");
        };
        assert_eq!(id, 10);
        assert_eq!(result.unwrap_err().code, UiErrorCode::NoLocation);
        assert_eq!(ports.weather_refresh_calls, 0);
    }

    #[test]
    fn refresh_weather_respects_five_minute_cooldown() {
        let (mut coordinator, clock, mut ports) = setup(manual_config());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        clock.set(1_000_000);
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
        );
        let UiServerMessage::CommandResult { result, .. } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(
            result,
            Ok(UiValue::Refreshed {
                sensors_updated: false,
                weather_updated: true,
                weather_retry_after_secs: None,
            })
        );
        assert_eq!(ports.weather_refresh_calls, 1);
        assert_eq!(ports.sensor_refresh_calls, 0);

        clock.advance(100);
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            2,
            UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
        );
        let UiServerMessage::CommandResult { result, .. } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(
            result,
            Ok(UiValue::Refreshed {
                sensors_updated: false,
                weather_updated: false,
                weather_retry_after_secs: Some(200),
            })
        );
        assert_eq!(ports.weather_refresh_calls, 1);

        // "Atualizar tudo" em descanso ainda acorda os sensores.
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            3,
            UiCommand::RefreshNow { kind: None },
        );
        let UiServerMessage::CommandResult { result, .. } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(
            result,
            Ok(UiValue::Refreshed {
                sensors_updated: true,
                weather_updated: false,
                weather_retry_after_secs: Some(200),
            })
        );
        assert_eq!(ports.sensor_refresh_calls, 1);
        assert_eq!(ports.weather_refresh_calls, 1);

        clock.advance(200);
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            4,
            UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
        );
        let UiServerMessage::CommandResult { result, .. } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(
            result,
            Ok(UiValue::Refreshed {
                sensors_updated: false,
                weather_updated: true,
                weather_retry_after_secs: None,
            })
        );
        assert_eq!(ports.weather_refresh_calls, 2);
    }

    #[test]
    fn config_command_applies_only_after_save_result_ok() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            7,
            UiCommand::SetTheme { theme: Theme::Dark },
        );
        assert_eq!(ports.saves.len(), 1);
        let (request_id, candidate) = ports.saves[0].clone();
        assert_eq!(request_id, 1);
        assert_eq!(candidate.theme, Theme::Dark);
        assert_eq!(
            coordinator.config.theme,
            Theme::System,
            "só aplica no SaveResult"
        );
        assert!(rx.try_recv().is_err(), "sem resposta antes de gravar");

        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        assert_eq!(snapshot.config.theme, Theme::Dark);
        assert!(
            matches!(snapshot.save_status, SaveStatus::Saved { at_unix_ms } if at_unix_ms == 1_000_000)
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("esperado CommandResult");
        };
        assert_eq!(id, 7);
        assert_eq!(result, Ok(UiValue::None));
        assert_eq!(coordinator.config.theme, Theme::Dark);

        // Próximo candidato parte do config já aplicado.
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            8,
            UiCommand::SetIndicatorVisible {
                kind: IndicatorKind::Cpu,
                visible: false,
            },
        );
        assert_eq!(ports.saves.len(), 2);
        let candidate = &ports.saves[1].1;
        assert_eq!(candidate.theme, Theme::Dark);
        assert!(!candidate.indicators.is_visible(IndicatorKind::Cpu));
    }

    #[test]
    fn config_save_failure_keeps_previous_and_fails_queued() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::SetTheme { theme: Theme::Dark },
        );
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            2,
            UiCommand::SetRefresh {
                kind: RefreshKind::Sensors,
                value: 10,
            },
        );
        // Serializado: só o primeiro pedido foi para a persistência.
        assert_eq!(ports.saves.len(), 1);
        assert_eq!(ports.saves[0].1.theme, Theme::Dark);
        assert_eq!(ports.saves[0].1.refresh.sensors_secs, 5);

        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: 1,
                result: Err(StoreError::Io(std::io::Error::other("disco cheio"))),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        assert_eq!(
            snapshot.config,
            Config::default(),
            "config anterior mantido"
        );
        assert!(matches!(snapshot.save_status, SaveStatus::Failed { .. }));
        let mut failed_ids = Vec::new();
        for _ in 0..2 {
            let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
                panic!("esperado CommandResult");
            };
            assert_eq!(result.unwrap_err().code, UiErrorCode::SaveFailed);
            failed_ids.push(id);
        }
        failed_ids.sort_unstable();
        assert_eq!(failed_ids, vec![1, 2]);
        assert_eq!(ports.saves.len(), 1, "pedido enfileirado não foi enviado");
        assert_eq!(coordinator.config, Config::default());
        assert_eq!(coordinator.pending_saves.len(), 0);
        assert_eq!(ports.sensor_intervals, vec![Duration::from_secs(5)]);

        // Resultado tardio de pedido descartado é ignorado.
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: 2,
                result: Ok(()),
            },
            &mut ports,
        );
        assert_eq!(coordinator.config, Config::default());

        // Um novo comando volta a funcionar e substitui Failed por Saved.
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            3,
            UiCommand::SetTheme {
                theme: Theme::Light,
            },
        );
        assert_eq!(ports.saves.len(), 2);
        let request_id = ports.saves[1].0;
        assert_ne!(request_id, 1);
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot");
        };
        assert_eq!(snapshot.config.theme, Theme::Light);
        assert!(matches!(snapshot.save_status, SaveStatus::Saved { .. }));
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 3);
        assert_eq!(result, Ok(UiValue::None));
    }

    #[test]
    fn queued_config_changes_are_chained_and_first_ok_kicks_next_save() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::SetTheme { theme: Theme::Dark },
        );
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            2,
            UiCommand::SetIndicatorVisible {
                kind: IndicatorKind::Gpu,
                visible: false,
            },
        );
        assert_eq!(ports.saves.len(), 1);
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: 1,
                result: Ok(()),
            },
            &mut ports,
        );
        let _ = recv(&rx); // Snapshot
        let _ = recv(&rx); // CommandResult 1
        assert_eq!(
            ports.saves.len(),
            2,
            "segundo save só sai depois do primeiro"
        );
        let (request_id, candidate) = ports.saves[1].clone();
        assert_eq!(candidate.theme, Theme::Dark);
        assert!(!candidate.indicators.is_visible(IndicatorKind::Gpu));
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot");
        };
        assert_eq!(snapshot.config.theme, Theme::Dark);
        assert!(!snapshot.config.indicators.is_visible(IndicatorKind::Gpu));
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 2);
        assert_eq!(result, Ok(UiValue::None));
    }

    #[test]
    fn shutdown_flushes_queued_unsubmitted_saves_in_order_without_duplicates() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx); // Welcome
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::SetTheme { theme: Theme::Dark },
        );
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            2,
            UiCommand::SetIndicatorVisible {
                kind: IndicatorKind::Gpu,
                visible: false,
            },
        );
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            3,
            UiCommand::SetRefresh {
                kind: RefreshKind::Sensors,
                value: 2,
            },
        );
        // Só o primeiro candidato foi entregue à persistência até aqui.
        assert_eq!(ports.saves.len(), 1);
        assert_eq!(coordinator.pending_saves.len(), 3);
        coordinator.handle_event(BackendEvent::Shutdown, &mut ports);
        assert!(coordinator.pending_saves.is_empty());
        let ids: Vec<u64> = ports.saves.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec![1, 2, 3], "cada candidato uma vez, em ordem");
        // O último candidato enviado já contém todas as mudanças encadeadas.
        let (_, last) = ports.saves.last().unwrap();
        assert_eq!(last.theme, Theme::Dark);
        assert!(!last.indicators.is_visible(IndicatorKind::Gpu));
        assert_eq!(last.refresh.sensors_secs, 2);

        // Um segundo Shutdown não reenvia nada.
        coordinator.handle_event(BackendEvent::Shutdown, &mut ports);
        assert_eq!(ports.saves.len(), 3);
    }

    #[test]
    fn save_queue_overflow_returns_busy() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        for id in 1..=(MAX_PENDING_SAVES as u64) {
            send_command(
                &mut coordinator,
                &mut ports,
                1,
                id,
                UiCommand::SetIndicatorVisible {
                    kind: IndicatorKind::Gpu,
                    visible: id % 2 == 0,
                },
            );
        }
        assert_eq!(ports.saves.len(), 1);
        assert_eq!(coordinator.pending_saves.len(), MAX_PENDING_SAVES);
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            99,
            UiCommand::SetTheme { theme: Theme::Dark },
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 99);
        assert_eq!(result.unwrap_err().code, UiErrorCode::Busy);
        assert_eq!(coordinator.pending_saves.len(), MAX_PENDING_SAVES);
        assert_eq!(ports.saves.len(), 1);
    }

    #[test]
    fn apply_after_save_reconfigures_workers_and_bar() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let _ = connect(&mut coordinator, &mut ports, 1);
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::SetRefresh {
                kind: RefreshKind::Sensors,
                value: 2,
            },
        );
        let request_id = ports.saves[0].0;
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        assert_eq!(
            ports.sensor_intervals,
            vec![Duration::from_secs(5), Duration::from_secs(2)]
        );

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            2,
            UiCommand::SetRefresh {
                kind: RefreshKind::Weather,
                value: 60,
            },
        );
        let request_id = ports.saves[1].0;
        let configures_before = ports.weather_configured.len();
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        assert_eq!(ports.weather_configured.len(), configures_before + 1);
        assert_eq!(ports.weather_configured.last().unwrap().1.weather_mins, 60);

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            3,
            UiCommand::SetTrayMode {
                mode: TrayMode::TrayOnly,
            },
        );
        let request_id = ports.saves[2].0;
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        assert_eq!(ports.tray_only, vec![true]);
    }

    fn weather_view_for(place: &Place, temp_c: f32) -> WeatherView {
        weather_ready(
            Language::English,
            Some(place),
            &monitor_core::weather::WeatherNow {
                temp_c,
                code: 0,
                is_day: true,
                observed_at_unix: 1000,
                utc_offset_seconds: -10800,
                timezone: "America/Sao_Paulo".to_string(),
                provider: monitor_core::weather::WeatherProviderId::OpenMeteo,
                attribution: monitor_core::weather::WEATHER_ATTRIBUTION,
            },
            1000,
            monitor_core::weather::Freshness::Fresh,
        )
    }

    fn other_place() -> Place {
        Place {
            name: "Rio de Janeiro".to_string(),
            admin1: Some("Rio de Janeiro".to_string()),
            country_code: Some("BR".to_string()),
            latitude: -22.91,
            longitude: -43.17,
            timezone: Some("America/Sao_Paulo".to_string()),
            source: PlaceSource::Manual,
        }
    }

    #[test]
    fn explorer_path_strips_verbatim_prefix_for_drive_and_unc_paths() {
        use std::path::Path;
        assert_eq!(
            strip_verbatim_prefix(Path::new(
                r"\\?\C:\Users\Alvaro\AppData\Local\MonitorDeBarra\logs"
            ))
            .to_string_lossy(),
            r"C:\Users\Alvaro\AppData\Local\MonitorDeBarra\logs"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\servidor\share\logs")).to_string_lossy(),
            r"\\servidor\share\logs"
        );
        // Caminho normal permanece igual.
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"C:\logs")).to_string_lossy(),
            r"C:\logs"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"logs\sub")).to_string_lossy(),
            r"logs\sub"
        );
        // Caminho de dispositivo sem unidade não é alterado.
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\Volume{1234}\logs")).to_string_lossy(),
            r"\\?\Volume{1234}\logs"
        );
    }

    #[test]
    fn location_change_clears_previous_weather_before_new_data_arrives() {
        let (mut coordinator, _clock, mut ports) = setup(manual_config());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx); // Welcome
        let weather_a = weather_view_for(&manual_place(), 28.0);
        coordinator.handle_event(BackendEvent::Weather(weather_a.clone()), &mut ports);
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot do clima de A");
        };
        assert_eq!(snapshot.weather, weather_a);
        let weather_indicator = |snapshot: &AppSnapshot| {
            snapshot
                .indicators
                .iter()
                .find(|view| view.kind == IndicatorKind::Weather)
                .cloned()
                .expect("indicador de clima")
        };
        assert_eq!(weather_indicator(&snapshot).text, "28°");

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::SetManualLocation {
                place: other_place(),
            },
        );
        let request_id = ports.saves[0].0;
        let configured_before = ports.weather_configured.len();
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot após aplicar a nova localização");
        };
        assert_eq!(
            snapshot.config.weather.location,
            LocationSetting::Manual {
                place: other_place()
            }
        );
        // O clima antigo (A) some no mesmo snapshot em que a configuração é aplicada.
        assert_eq!(snapshot.weather.state, IndicatorState::Loading);
        assert_eq!(snapshot.weather.temp_c, None);
        assert_eq!(snapshot.weather.place, None);
        let view = weather_indicator(&snapshot);
        assert_eq!(view.text, "—");
        assert_eq!(view.state, IndicatorState::Loading);
        assert_eq!(ports.weather_configured.len(), configured_before + 1);
        assert_eq!(
            ports.weather_configured.last().unwrap().0,
            LocationSetting::Manual {
                place: other_place()
            }
        );
        let _ = recv(&rx); // CommandResult

        // Evento atrasado do clima de A que já estava no canal é descartado.
        coordinator.handle_event(BackendEvent::Weather(weather_a.clone()), &mut ports);
        assert!(
            rx.try_recv().is_err(),
            "clima da localização antiga não pode voltar após a troca"
        );
        assert_eq!(
            coordinator.snapshot().weather.state,
            IndicatorState::Loading
        );

        // Quando o worker publica o clima de B, ele passa a valer.
        let weather_b = weather_view_for(&other_place(), 17.0);
        coordinator.handle_event(BackendEvent::Weather(weather_b.clone()), &mut ports);
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot do clima de B");
        };
        assert_eq!(snapshot.weather, weather_b);
        assert_eq!(weather_indicator(&snapshot).text, "17°");
    }

    #[test]
    fn clear_location_save_resets_weather_to_needs_location_immediately() {
        let (mut coordinator, _clock, mut ports) = setup(manual_config());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx); // Welcome
        let weather_a = weather_view_for(&manual_place(), 28.0);
        coordinator.handle_event(BackendEvent::Weather(weather_a), &mut ports);
        let _ = recv(&rx); // Snapshot com clima de A

        send_command(&mut coordinator, &mut ports, 1, 1, UiCommand::ClearLocation);
        let request_id = ports.saves[0].0;
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot após limpar localização");
        };
        assert_eq!(snapshot.config.weather.location, LocationSetting::Unset);
        assert_eq!(snapshot.weather.state, IndicatorState::Unavailable);
        assert_eq!(snapshot.weather.temp_c, None);
        assert_eq!(snapshot.weather.place, None);
        assert!(snapshot.weather.label.contains("Location not set"));
        assert_eq!(
            ports.weather_configured.last().unwrap().0,
            LocationSetting::Unset
        );
        let _ = recv(&rx); // CommandResult

        // Clima atrasado com lugar (de antes de limpar) é ignorado.
        let stale = weather_view_for(&manual_place(), 28.0);
        coordinator.handle_event(BackendEvent::Weather(stale), &mut ports);
        assert!(rx.try_recv().is_err());
        assert_eq!(
            coordinator.snapshot().weather.state,
            IndicatorState::Unavailable
        );
        assert_eq!(coordinator.snapshot().weather.temp_c, None);
    }

    #[test]
    fn save_result_for_unknown_request_is_ignored() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: 99,
                result: Ok(()),
            },
            &mut ports,
        );
        assert_eq!(coordinator.config, Config::default());
        assert_eq!(coordinator.save_status, SaveStatus::Idle);
    }

    #[test]
    fn search_places_forwards_to_weather_and_maps_result() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            5,
            UiCommand::SearchPlaces {
                query: "  São  ".to_string(),
            },
        );
        assert_eq!(ports.searches, vec![(1, 5, "São".to_string())]);
        coordinator.handle_event(
            BackendEvent::PlacesResult {
                conn_id: 1,
                request_id: 5,
                result: Ok(vec![manual_place()]),
            },
            &mut ports,
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 5);
        assert_eq!(result, Ok(UiValue::Places(vec![manual_place()])));

        // Consulta curta nem chega ao worker.
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            6,
            UiCommand::SearchPlaces {
                query: "ab".to_string(),
            },
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 6);
        assert_eq!(result.unwrap_err().code, UiErrorCode::InvalidInput);
        assert_eq!(ports.searches.len(), 1);

        coordinator.handle_event(
            BackendEvent::PlacesResult {
                conn_id: 1,
                request_id: 7,
                result: Err(WeatherError::Network("sem rede".to_string())),
            },
            &mut ports,
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 7);
        assert_eq!(result.unwrap_err().code, UiErrorCode::Internal);
    }

    #[test]
    fn open_external_and_open_logs_use_ports_and_map_errors() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::OpenExternal {
                url: "https://open-meteo.com/".to_string(),
            },
        );
        assert_eq!(
            ports.opened_urls,
            vec!["https://open-meteo.com/".to_string()]
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 1);
        assert_eq!(result, Ok(UiValue::None));

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            2,
            UiCommand::OpenExternal {
                url: "https://evil.example/".to_string(),
            },
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 2);
        assert_eq!(result.unwrap_err().code, UiErrorCode::UnsupportedUrl);
        assert_eq!(ports.opened_urls.len(), 1);

        ports.external_result = Err("browser falhou".to_string());
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            3,
            UiCommand::OpenExternal {
                url: "https://ipdata.co/".to_string(),
            },
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 3);
        assert_eq!(result.unwrap_err().code, UiErrorCode::Internal);

        send_command(&mut coordinator, &mut ports, 1, 4, UiCommand::OpenLogs);
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 4);
        assert_eq!(result, Ok(UiValue::None));
        assert_eq!(ports.open_logs_calls, 1);

        ports.logs_result = Err("sem permissão".to_string());
        send_command(&mut coordinator, &mut ports, 1, 5, UiCommand::OpenLogs);
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 5);
        assert_eq!(result.unwrap_err().code, UiErrorCode::Internal);
    }

    #[test]
    fn taskbar_events_update_placement_open_panel_refresh_and_quit() {
        let (mut coordinator, _clock, mut ports) = setup(manual_config());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        coordinator.handle_event(
            BackendEvent::PlacementChanged(PlacementMode::Full),
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot");
        };
        assert_eq!(snapshot.placement_mode, PlacementMode::Full);
        // Repetir o mesmo modo não republica.
        coordinator.handle_event(
            BackendEvent::PlacementChanged(PlacementMode::Full),
            &mut ports,
        );
        assert!(rx.try_recv().is_err());

        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::OpenSettingsRequested),
            &mut ports,
        );
        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::SegmentClicked(IndicatorKind::Weather)),
            &mut ports,
        );
        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::SegmentClicked(IndicatorKind::Gpu)),
            &mut ports,
        );
        assert_eq!(
            ports.panel_opens,
            vec![None, Some(PanelTab::Climate), Some(PanelTab::Panel)]
        );

        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::RefreshRequested),
            &mut ports,
        );
        assert_eq!(ports.sensor_refresh_calls, 1);
        assert_eq!(ports.weather_refresh_calls, 1);

        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::QuitRequested),
            &mut ports,
        );
        assert!(
            ports
                .control_msgs
                .iter()
                .any(|msg| matches!(msg, ControlMsg::Quit))
        );
        assert!(
            ports
                .control_msgs
                .iter()
                .any(|msg| matches!(msg, ControlMsg::Snapshot(_)))
        );
    }

    #[test]
    fn resume_schedules_delayed_refresh() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        coordinator.handle_event(BackendEvent::Resumed, &mut ports);
        assert_eq!(ports.resume_schedules, 1);
    }

    #[test]
    fn disconnect_clears_sink_and_ignores_results_from_old_connection() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let old_rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&old_rx);
        coordinator.handle_event(
            BackendEvent::Panel(PanelEvent::Disconnected { conn_id: 1 }),
            &mut ports,
        );
        // Mensagem e resultado tardios da conexão antiga não vão para lugar nenhum.
        send_command(&mut coordinator, &mut ports, 1, 1, UiCommand::OpenLogs);
        assert_eq!(ports.open_logs_calls, 0);
        coordinator.handle_event(
            BackendEvent::PlacesResult {
                conn_id: 1,
                request_id: 1,
                result: Ok(vec![manual_place()]),
            },
            &mut ports,
        );
        assert!(old_rx.try_recv().is_err());

        let new_rx = connect(&mut coordinator, &mut ports, 2);
        let UiServerMessage::Welcome { snapshot, .. } = recv(&new_rx) else {
            panic!("Welcome");
        };
        assert_eq!(snapshot.config, Config::default());
        send_command(&mut coordinator, &mut ports, 2, 2, UiCommand::OpenLogs);
        assert_eq!(ports.open_logs_calls, 1);
        let UiServerMessage::CommandResult { id, .. } = recv(&new_rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 2);
    }

    #[test]
    fn helper_status_tracks_cpu_readings() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let mut update = sensor_update(45.0, 52.0);
        update.cpu = ReadingState::Unavailable(UnavailableReason::NeedsSetup);
        coordinator.handle_event(BackendEvent::Sensors(update), &mut ports);
        assert_eq!(coordinator.helper, HelperStatus::NotInstalled);

        let mut update = sensor_update(45.0, 52.0);
        update.cpu = ReadingState::Unavailable(UnavailableReason::DriverMissing);
        coordinator.handle_event(BackendEvent::Sensors(update), &mut ports);
        assert_eq!(coordinator.helper, HelperStatus::DriverMissing);

        let mut update = sensor_update(45.0, 52.0);
        update.cpu = ReadingState::Unavailable(UnavailableReason::UnsupportedHardware);
        coordinator.handle_event(BackendEvent::Sensors(update), &mut ports);
        assert_eq!(coordinator.helper, HelperStatus::UnsupportedCpu);

        coordinator.handle_event(BackendEvent::Sensors(sensor_update(46.0, 53.0)), &mut ports);
        assert_eq!(
            coordinator.helper,
            HelperStatus::Active {
                temp_c: 53.0,
                at_unix_ms: 1_000_000
            }
        );
    }

    #[test]
    fn activate_helper_marks_installing_launches_and_completes_after_finish() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx); // Welcome

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            10,
            UiCommand::ActivateCpuHelper,
        );
        assert_eq!(ports.launched_helpers, vec![HelperAction::Activate]);
        assert_eq!(coordinator.helper, HelperStatus::Installing);
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot Installing");
        };
        assert_eq!(snapshot.helper, HelperStatus::Installing);
        assert!(rx.try_recv().is_err(), "comando só responde ao terminar");

        // Atualizações de sensores durante a instalação não sobrescrevem o estado transitório.
        let mut update = sensor_update(46.0, 50.0);
        update.cpu = ReadingState::Unavailable(UnavailableReason::NeedsSetup);
        coordinator.handle_event(BackendEvent::Sensors(update), &mut ports);
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot de sensores");
        };
        assert_eq!(snapshot.helper, HelperStatus::Installing);
        assert_eq!(coordinator.helper, HelperStatus::Installing);

        // O coordenador continua atendendo outros comandos enquanto o setup roda.
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            11,
            UiCommand::SetTheme { theme: Theme::Dark },
        );
        assert_eq!(ports.saves.len(), 1);
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: ports.saves[0].0,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot do save");
        };
        assert_eq!(snapshot.config.theme, Theme::Dark);
        assert_eq!(snapshot.helper, HelperStatus::Installing);
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult do save");
        };
        assert_eq!(id, 11);
        assert_eq!(result, Ok(UiValue::None));

        ports.cpu_sample = Ok(CpuReading {
            temp_c: 52.0,
            at_unix_ms: 1_000_000,
        });
        coordinator.handle_event(
            BackendEvent::HelperFinished {
                action: HelperAction::Activate,
                exit_code: 0,
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot final");
        };
        assert_eq!(
            snapshot.helper,
            HelperStatus::Active {
                temp_c: 52.0,
                at_unix_ms: 1_000_000
            }
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult do auxiliar");
        };
        assert_eq!(id, 10);
        assert_eq!(result, Ok(UiValue::None));
        assert_eq!(ports.sensor_refresh_calls, 1);
        assert!(coordinator.pending_helper.is_none());
    }

    #[test]
    fn helper_exit_zero_maps_ipc_reading_to_status_and_keeps_ok() {
        let cases = [
            (
                Ok(CpuReading {
                    temp_c: 61.5,
                    at_unix_ms: 777,
                }),
                HelperStatus::Active {
                    temp_c: 61.5,
                    at_unix_ms: 777,
                },
            ),
            (
                Err(CpuIpcError::UnsupportedCpu),
                HelperStatus::UnsupportedCpu,
            ),
            (Err(CpuIpcError::DriverMissing), HelperStatus::DriverMissing),
        ];
        for (sample, expected) in cases {
            let (mut coordinator, _clock, mut ports) = setup(Config::default());
            ports.cpu_sample = sample;
            let rx = connect(&mut coordinator, &mut ports, 1);
            let _ = recv(&rx);
            send_command(
                &mut coordinator,
                &mut ports,
                1,
                1,
                UiCommand::ActivateCpuHelper,
            );
            let _ = recv(&rx); // Snapshot Installing
            coordinator.handle_event(
                BackendEvent::HelperFinished {
                    action: HelperAction::Activate,
                    exit_code: 0,
                },
                &mut ports,
            );
            let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
                panic!("Snapshot");
            };
            assert_eq!(snapshot.helper, expected, "{sample:?}");
            let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
                panic!("CommandResult");
            };
            assert_eq!(id, 1);
            assert_eq!(result, Ok(UiValue::None));
            assert_eq!(ports.sensor_refresh_calls, 1);
        }

        // ReadError/NotCreated viram Error { code: 5 }; o comando ainda foi Ok (código 0).
        for sample in [Err(CpuIpcError::ReadError), Err(CpuIpcError::NotCreated)] {
            let (mut coordinator, _clock, mut ports) = setup(Config::default());
            ports.cpu_sample = sample;
            let rx = connect(&mut coordinator, &mut ports, 1);
            let _ = recv(&rx);
            send_command(
                &mut coordinator,
                &mut ports,
                1,
                2,
                UiCommand::ActivateCpuHelper,
            );
            let _ = recv(&rx);
            coordinator.handle_event(
                BackendEvent::HelperFinished {
                    action: HelperAction::Activate,
                    exit_code: 0,
                },
                &mut ports,
            );
            let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
                panic!("Snapshot");
            };
            match snapshot.helper {
                HelperStatus::Error { code, message } => {
                    assert_eq!(code, 5);
                    assert!(message.contains("Restart Windows"), "{message}");
                }
                other => panic!("esperado Error 5, veio {other:?}"),
            }
            let UiServerMessage::CommandResult { result, .. } = recv(&rx) else {
                panic!("CommandResult");
            };
            assert_eq!(result, Ok(UiValue::None));
            assert_eq!(ports.sensor_refresh_calls, 1);
        }
    }

    #[test]
    fn helper_exit_errors_publish_status_and_reply_internal_or_cancelled() {
        for code in [2, 3, 4, 5, 6, 11, 1223, -1, -2, 1] {
            let (mut coordinator, _clock, mut ports) = setup(Config::default());
            let rx = connect(&mut coordinator, &mut ports, 1);
            let _ = recv(&rx);
            send_command(
                &mut coordinator,
                &mut ports,
                1,
                1,
                UiCommand::ActivateCpuHelper,
            );
            let _ = recv(&rx);
            coordinator.handle_event(
                BackendEvent::HelperFinished {
                    action: HelperAction::Activate,
                    exit_code: code,
                },
                &mut ports,
            );
            let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
                panic!("Snapshot");
            };
            assert_eq!(
                snapshot.helper,
                exit_code_to_status(code, Language::English),
                "código {code}"
            );
            let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
                panic!("CommandResult");
            };
            assert_eq!(id, 1);
            let error = result.unwrap_err();
            assert_eq!(error.code, UiErrorCode::Internal, "código {code}");
            assert_eq!(
                error.message,
                exit_code_message(Language::English, code),
                "código {code}"
            );
            assert_eq!(ports.sensor_refresh_calls, 0, "código {code}");
            assert!(coordinator.pending_helper.is_none());
            if code == 1223 {
                assert_eq!(coordinator.helper, HelperStatus::Cancelled);
            }
        }
    }

    #[test]
    fn remove_helper_marks_removing_and_sets_not_installed_on_code_10() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        coordinator.handle_event(BackendEvent::Sensors(sensor_update(45.0, 52.0)), &mut ports);
        let _ = recv(&rx); // Snapshot Active
        assert!(matches!(coordinator.helper, HelperStatus::Active { .. }));

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            20,
            UiCommand::RemoveCpuHelper,
        );
        assert_eq!(ports.launched_helpers, vec![HelperAction::Remove]);
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot Removing");
        };
        assert_eq!(snapshot.helper, HelperStatus::Removing);
        assert!(rx.try_recv().is_err());

        coordinator.handle_event(
            BackendEvent::HelperFinished {
                action: HelperAction::Remove,
                exit_code: 10,
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("Snapshot NotInstalled");
        };
        assert_eq!(snapshot.helper, HelperStatus::NotInstalled);
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult");
        };
        assert_eq!(id, 20);
        assert_eq!(result, Ok(UiValue::None));
        assert_eq!(ports.sensor_refresh_calls, 1);
    }

    #[test]
    fn helper_requests_are_busy_while_pending_and_noop_when_already_in_target_state() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        // NotInstalled + Remove = Ok sem iniciar processo.
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::RemoveCpuHelper,
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult no-op");
        };
        assert_eq!(id, 1);
        assert_eq!(result, Ok(UiValue::None));
        assert!(ports.launched_helpers.is_empty());
        assert!(rx.try_recv().is_err());

        // Instalação pendente: Activate ou Remove = Busy, sem novo lançamento.
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            2,
            UiCommand::ActivateCpuHelper,
        );
        let _ = recv(&rx); // Snapshot Installing
        assert_eq!(ports.launched_helpers, vec![HelperAction::Activate]);
        for (id, command) in [
            (3, UiCommand::ActivateCpuHelper),
            (4, UiCommand::RemoveCpuHelper),
        ] {
            send_command(&mut coordinator, &mut ports, 1, id, command);
            let UiServerMessage::CommandResult { id: got, result } = recv(&rx) else {
                panic!("CommandResult Busy");
            };
            assert_eq!(got, id);
            assert_eq!(result.unwrap_err().code, UiErrorCode::Busy);
        }
        assert_eq!(ports.launched_helpers, vec![HelperAction::Activate]);

        ports.cpu_sample = Ok(CpuReading {
            temp_c: 52.0,
            at_unix_ms: 1_000_000,
        });
        coordinator.handle_event(
            BackendEvent::HelperFinished {
                action: HelperAction::Activate,
                exit_code: 0,
            },
            &mut ports,
        );
        let _ = recv(&rx); // Snapshot Active
        let _ = recv(&rx); // CommandResult
        assert!(matches!(coordinator.helper, HelperStatus::Active { .. }));

        // Active + Activate = Ok sem novo processo nem snapshot.
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            5,
            UiCommand::ActivateCpuHelper,
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("CommandResult no-op ativo");
        };
        assert_eq!(id, 5);
        assert_eq!(result, Ok(UiValue::None));
        assert_eq!(ports.launched_helpers, vec![HelperAction::Activate]);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn helper_finish_after_disconnect_updates_state_and_stale_events_are_ignored() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        // Evento sem operação pendente é ignorado.
        let snapshots_before = ports
            .control_msgs
            .iter()
            .filter(|msg| matches!(msg, ControlMsg::Snapshot(_)))
            .count();
        coordinator.handle_event(
            BackendEvent::HelperFinished {
                action: HelperAction::Activate,
                exit_code: 0,
            },
            &mut ports,
        );
        assert_eq!(coordinator.helper, HelperStatus::NotInstalled);
        let snapshots_after = ports
            .control_msgs
            .iter()
            .filter(|msg| matches!(msg, ControlMsg::Snapshot(_)))
            .count();
        assert_eq!(snapshots_before, snapshots_after);

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            30,
            UiCommand::ActivateCpuHelper,
        );
        let _ = recv(&rx); // Snapshot Installing
        // Evento de ação diferente não conclui a instalação pendente.
        coordinator.handle_event(
            BackendEvent::HelperFinished {
                action: HelperAction::Remove,
                exit_code: 10,
            },
            &mut ports,
        );
        assert_eq!(coordinator.helper, HelperStatus::Installing);
        assert!(coordinator.pending_helper.is_some());

        coordinator.handle_event(
            BackendEvent::Panel(PanelEvent::Disconnected { conn_id: 1 }),
            &mut ports,
        );
        ports.cpu_sample = Ok(CpuReading {
            temp_c: 55.0,
            at_unix_ms: 2_000,
        });
        coordinator.handle_event(
            BackendEvent::HelperFinished {
                action: HelperAction::Activate,
                exit_code: 0,
            },
            &mut ports,
        );
        assert_eq!(
            coordinator.helper,
            HelperStatus::Active {
                temp_c: 55.0,
                at_unix_ms: 2_000
            }
        );
        assert_eq!(ports.sensor_refresh_calls, 1);
        assert!(coordinator.pending_helper.is_none());

        let rx2 = connect(&mut coordinator, &mut ports, 2);
        let UiServerMessage::Welcome { snapshot, .. } = recv(&rx2) else {
            panic!("Welcome");
        };
        assert_eq!(
            snapshot.helper,
            HelperStatus::Active {
                temp_c: 55.0,
                at_unix_ms: 2_000
            }
        );
    }

    #[test]
    fn fake_mode_snapshot_matches_fake_data_flow() {
        // coordenação com os workers reais em modo fake, sem rede nem Win32.
        let (sensor_tx, sensor_rx) = mpsc::channel();
        let mut sensors = sensors::spawn(Duration::from_secs(60), true, sensor_tx);
        let (weather_tx, weather_rx) = mpsc::channel();
        let mut weather_worker = weather::spawn_fake(weather_tx);

        let clock = TestClock::new(1000);
        let mut coordinator = Coordinator::new(
            ConfigLoad {
                config: Config::default(),
                status: LoadStatus::Normal,
            },
            ConfigLoadStatus::Normal,
            Box::new(clock),
        );
        let mut ports = MockPorts::new();
        coordinator.boot(&mut ports);
        weather_worker.configure(
            coordinator.config.weather.location.clone(),
            coordinator.config.refresh,
            coordinator.config.language,
        );

        let sensor_update = sensor_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        coordinator.handle_event(BackendEvent::Sensors(sensor_update), &mut ports);
        let weather_view = weather_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        coordinator.handle_event(BackendEvent::Weather(weather_view), &mut ports);

        let snapshot = coordinator.snapshot();
        let texts: Vec<&str> = snapshot
            .indicators
            .iter()
            .map(|i| i.text.as_str())
            .collect();
        assert_eq!(texts, vec!["45°", "52°", "28°"]);
        assert_eq!(snapshot.weather.temp_c, Some(28.0));
        assert_eq!(snapshot.weather.place, None, "fake não consulta IP");
        assert!(snapshot.first_run);
        assert!(matches!(
            snapshot.helper,
            HelperStatus::Active { temp_c, .. } if temp_c == 52.0
        ));
        sensors.shutdown();
        weather_worker.shutdown();
    }

    #[test]
    fn weather_needs_location_view_is_unavailable() {
        let view = weather_needs_location(Language::English);
        assert_eq!(view.state, IndicatorState::Unavailable);
        assert_eq!(view.temp_c, None);
    }

    #[test]
    fn set_startup_failure_replies_save_failed_without_saving_or_changing_snapshot() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        let snapshots_before = ports
            .control_msgs
            .iter()
            .filter(|msg| matches!(msg, ControlMsg::Snapshot(_)))
            .count();
        ports.autostart_result = Err("acesso negado ao registro".to_string());

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            21,
            UiCommand::SetStartup { enabled: true },
        );
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("esperado CommandResult");
        };
        assert_eq!(id, 21);
        let error = result.unwrap_err();
        assert_eq!(error.code, UiErrorCode::SaveFailed);
        assert_eq!(
            error.message,
            "Could not update startup: acesso negado ao registro"
        );
        assert_eq!(ports.autostart_set_calls, vec![true]);
        assert!(ports.saves.is_empty(), "falha no registro não envia save");
        assert!(!coordinator.config.startup.with_windows);
        assert!(!ports.registry_enabled);
        let snapshot = coordinator.snapshot();
        assert!(!snapshot.config.startup.with_windows);
        assert!(!snapshot.startup_effective);
        let snapshots_after = ports
            .control_msgs
            .iter()
            .filter(|msg| matches!(msg, ControlMsg::Snapshot(_)))
            .count();
        assert_eq!(snapshots_after, snapshots_before, "snapshot não muda");
        assert!(rx.try_recv().is_err(), "nenhum snapshot extra é publicado");
    }

    #[test]
    fn set_startup_success_calls_autostart_before_saving_and_updates_effective() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);
        ports.autostart_result = Ok(());

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            22,
            UiCommand::SetStartup { enabled: true },
        );
        assert_eq!(ports.autostart_set_calls, vec![true]);
        assert!(ports.registry_enabled, "registro ligado antes do save");
        assert_eq!(ports.saves.len(), 1);
        assert!(ports.saves[0].1.startup.with_windows);
        // Config só é aplicada depois do SaveResult(Ok).
        assert!(!coordinator.config.startup.with_windows);
        assert!(rx.try_recv().is_err(), "sem resposta antes de gravar");

        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: ports.saves[0].0,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        assert!(snapshot.config.startup.with_windows);
        assert!(snapshot.startup_effective);
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("esperado CommandResult");
        };
        assert_eq!(id, 22);
        assert_eq!(result, Ok(UiValue::None));

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            23,
            UiCommand::SetStartup { enabled: false },
        );
        assert_eq!(ports.autostart_set_calls, vec![true, false]);
        assert!(!ports.registry_enabled);
        let request_id = ports.saves[1].0;
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot");
        };
        assert!(!snapshot.config.startup.with_windows);
        assert!(!snapshot.startup_effective);
    }

    #[test]
    fn boot_reconciles_startup_with_registry_and_persists() {
        let clock = TestClock::new(1000);
        let mut config = Config::default();
        config.startup.with_windows = true;
        let mut coordinator = Coordinator::new(
            ConfigLoad {
                config,
                status: LoadStatus::Normal,
            },
            ConfigLoadStatus::Normal,
            Box::new(clock),
        );
        let mut ports = MockPorts::new();
        ports.registry_enabled = false;
        coordinator.boot(&mut ports);

        assert!(!coordinator.config.startup.with_windows);
        assert_eq!(ports.saves.len(), 1, "valor reconciliado é persistido");
        assert!(!ports.saves[0].1.startup.with_windows);
        let snapshot = coordinator.snapshot();
        assert!(!snapshot.config.startup.with_windows);
        assert!(!snapshot.startup_effective);

        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id: ports.saves[0].0,
                result: Ok(()),
            },
            &mut ports,
        );
        assert!(matches!(coordinator.save_status, SaveStatus::Saved { .. }));
        assert!(!coordinator.config.startup.with_windows);

        // Registro ligado no boot com config desligado: sincroniza para ligado.
        let clock = TestClock::new(1000);
        let mut coordinator = Coordinator::new(
            ConfigLoad {
                config: Config::default(),
                status: LoadStatus::Normal,
            },
            ConfigLoadStatus::Normal,
            Box::new(clock),
        );
        let mut ports = MockPorts::new();
        ports.registry_enabled = true;
        coordinator.boot(&mut ports);
        assert!(coordinator.config.startup.with_windows);
        assert_eq!(ports.saves.len(), 1);
        assert!(ports.saves[0].1.startup.with_windows);
        assert!(coordinator.snapshot().startup_effective);
    }

    #[test]
    fn boot_without_startup_change_does_not_save() {
        let (_coordinator, _clock, ports) = setup(Config::default());
        assert!(ports.saves.is_empty());
    }

    #[test]
    fn startup_effective_is_read_from_registry_on_every_publish() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        assert!(!coordinator.snapshot().startup_effective);
        ports.registry_enabled = true;
        coordinator.handle_event(BackendEvent::Sensors(sensor_update(46.0, 53.0)), &mut ports);
        assert!(coordinator.snapshot().startup_effective);
        let last_snapshot = ports
            .control_msgs
            .iter()
            .rev()
            .find_map(|msg| match msg {
                ControlMsg::Snapshot(snapshot) => Some(snapshot.startup_effective),
                _ => None,
            })
            .expect("snapshot de controle");
        assert!(last_snapshot);

        let rx = connect(&mut coordinator, &mut ports, 1);
        let UiServerMessage::Welcome { snapshot, .. } = recv(&rx) else {
            panic!("esperado Welcome");
        };
        assert!(snapshot.startup_effective);
    }

    #[test]
    fn tray_refresh_now_refreshes_sensors_and_respects_weather_cooldown() {
        let (mut coordinator, clock, mut ports) = setup(manual_config());
        clock.set(1_000_000);
        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::RefreshNow),
            &mut ports,
        );
        assert_eq!(ports.sensor_refresh_calls, 1);
        assert_eq!(ports.weather_refresh_calls, 1);
        assert_eq!(ports.saves.len(), 0);

        clock.advance(100);
        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::RefreshNow),
            &mut ports,
        );
        assert_eq!(ports.sensor_refresh_calls, 2, "sensores sempre atualizam");
        assert_eq!(
            ports.weather_refresh_calls, 1,
            "clima em descanso de 5 min não atualiza"
        );

        clock.advance(200);
        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::RefreshNow),
            &mut ports,
        );
        assert_eq!(ports.sensor_refresh_calls, 3);
        assert_eq!(ports.weather_refresh_calls, 2);
    }

    #[test]
    fn tray_commands_open_panel_toggle_indicator_and_quit() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        assert!(coordinator.snapshot().first_run);
        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::OpenSettings(None)),
            &mut ports,
        );
        assert_eq!(ports.panel_opens, vec![None]);
        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::OpenSettings(Some(PanelTab::Climate))),
            &mut ports,
        );
        assert_eq!(ports.panel_opens, vec![None, Some(PanelTab::Climate)]);

        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::SetIndicatorVisible(IndicatorKind::Cpu, false)),
            &mut ports,
        );
        assert_eq!(ports.saves.len(), 1);
        assert!(!ports.saves[0].1.indicators.is_visible(IndicatorKind::Cpu));
        assert!(
            coordinator.config.indicators.is_visible(IndicatorKind::Cpu),
            "config só muda depois do SaveResult(Ok)"
        );
        let request_id = ports.saves[0].0;
        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        assert!(!coordinator.config.indicators.is_visible(IndicatorKind::Cpu));
        let snapshot = coordinator.snapshot();
        assert!(
            snapshot
                .indicators
                .iter()
                .all(|view| view.kind != IndicatorKind::Cpu)
        );

        coordinator.handle_event(BackendEvent::TrayCommand(TrayCommand::Quit), &mut ports);
        assert!(
            ports
                .control_msgs
                .iter()
                .any(|msg| matches!(msg, ControlMsg::Quit))
        );
    }

    #[test]
    fn default_open_is_tab_agnostic_and_explicit_tabs_are_forwarded() {
        // Primeira execução (localização Unset): abertura padrão não força --tab;
        // o painel decide Clima pelo first_run do snapshot.
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        assert!(coordinator.snapshot().first_run);
        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::OpenSettings(None)),
            &mut ports,
        );
        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::OpenSettingsRequested),
            &mut ports,
        );
        assert_eq!(ports.panel_opens, vec![None, None]);

        // Abas explícitas continuam sendo repassadas.
        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::OpenSettings(Some(PanelTab::Panel))),
            &mut ports,
        );
        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::SegmentClicked(IndicatorKind::Weather)),
            &mut ports,
        );
        assert_eq!(
            ports.panel_opens,
            vec![None, None, Some(PanelTab::Panel), Some(PanelTab::Climate)]
        );

        // Depois de configurar a localização, a abertura padrão segue sem --tab e
        // o painel resolve Painel (first_run = false).
        let (mut coordinator, _clock, mut ports) = setup(manual_config());
        assert!(!coordinator.snapshot().first_run);
        coordinator.handle_event(
            BackendEvent::TrayCommand(TrayCommand::OpenSettings(None)),
            &mut ports,
        );
        assert_eq!(ports.panel_opens, vec![None]);
    }

    #[test]
    fn taskbar_resumed_routes_to_backend_resumed_and_schedules_refresh() {
        assert!(matches!(
            map_taskbar_event(TaskbarEvent::Resumed),
            BackendEvent::Resumed
        ));
        assert!(matches!(
            map_taskbar_event(TaskbarEvent::PlacementChanged(PlacementMode::Full)),
            BackendEvent::PlacementChanged(PlacementMode::Full)
        ));
        assert!(matches!(
            map_taskbar_event(TaskbarEvent::RefreshRequested),
            BackendEvent::Taskbar(TaskbarEvent::RefreshRequested)
        ));

        let (mut coordinator, _clock, mut ports) = setup(manual_config());
        coordinator.handle_event(BackendEvent::Taskbar(TaskbarEvent::Resumed), &mut ports);
        assert_eq!(ports.resume_schedules, 1);
        // A retomada não atualiza na hora: o coordenador espera 2 s e dispara um
        // único RefreshRequested, que então atualiza sensores e clima.
        assert_eq!(ports.sensor_refresh_calls, 0);
        assert_eq!(ports.weather_refresh_calls, 0);
        coordinator.handle_event(
            BackendEvent::Taskbar(TaskbarEvent::RefreshRequested),
            &mut ports,
        );
        assert_eq!(ports.sensor_refresh_calls, 1);
        assert_eq!(ports.weather_refresh_calls, 1);
    }

    #[test]
    fn fallback_icon_mode_command_is_accepted_and_saved() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let _ = connect(&mut coordinator, &mut ports, 1);
        send_command(
            &mut coordinator,
            &mut ports,
            1,
            1,
            UiCommand::SetFallbackIconMode {
                mode: FallbackIconMode::Single,
            },
        );
        assert_eq!(ports.saves.len(), 1);
        assert_eq!(
            ports.saves[0].1.tray.fallback_icon_mode,
            FallbackIconMode::Single
        );
    }

    #[test]
    fn icon_choice_commands_are_accepted_saved_and_published() {
        let (mut coordinator, _clock, mut ports) = setup(manual_config());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        let steps = [
            (
                UiCommand::SetGpuIcon {
                    icon: GpuIconChoice::Fan,
                },
                0usize,
                IconKind::GpuFan,
            ),
            (
                UiCommand::SetCpuIcon {
                    icon: CpuIconChoice::Circuit,
                },
                1usize,
                IconKind::CpuCircuit,
            ),
            (
                UiCommand::SetWeatherIcon {
                    mode: WeatherIconChoice::None,
                },
                2usize,
                IconKind::None,
            ),
        ];
        for (index, (command, indicator_index, expected_icon)) in steps.into_iter().enumerate() {
            let command_id = 10 + index as u64;
            send_command(&mut coordinator, &mut ports, 1, command_id, command);
            let (request_id, candidate) = ports
                .saves
                .last()
                .cloned()
                .expect("comando de ícone deveria salvar");
            match index {
                0 => assert_eq!(candidate.icons.gpu, GpuIconChoice::Fan),
                1 => {
                    assert_eq!(candidate.icons.gpu, GpuIconChoice::Fan);
                    assert_eq!(candidate.icons.cpu, CpuIconChoice::Circuit);
                }
                _ => {
                    assert_eq!(candidate.icons.gpu, GpuIconChoice::Fan);
                    assert_eq!(candidate.icons.cpu, CpuIconChoice::Circuit);
                    assert_eq!(candidate.icons.weather, WeatherIconChoice::None);
                }
            }
            coordinator.handle_event(
                BackendEvent::SaveResult {
                    request_id,
                    result: Ok(()),
                },
                &mut ports,
            );
            let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
                panic!("esperado Snapshot após salvar ícone");
            };
            assert_eq!(
                snapshot.indicators[indicator_index].icon, expected_icon,
                "ícone publicado no snapshot"
            );
            let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
                panic!("esperado CommandResult");
            };
            assert_eq!(id, command_id);
            assert_eq!(result, Ok(UiValue::None));
        }
    }

    #[test]
    fn language_command_saves_and_reconfigures_weather_and_strip() {
        let (mut coordinator, _clock, mut ports) = setup(Config::default());
        let rx = connect(&mut coordinator, &mut ports, 1);
        let _ = recv(&rx);

        send_command(
            &mut coordinator,
            &mut ports,
            1,
            40,
            UiCommand::SetLanguage {
                language: Language::PortugueseBrazil,
            },
        );
        let (request_id, candidate) = ports
            .saves
            .last()
            .cloned()
            .expect("comando de idioma deveria salvar");
        assert_eq!(candidate.language, Language::PortugueseBrazil);
        assert_eq!(coordinator.config.language, Language::English);

        coordinator.handle_event(
            BackendEvent::SaveResult {
                request_id,
                result: Ok(()),
            },
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot após salvar idioma");
        };
        assert_eq!(snapshot.config.language, Language::PortugueseBrazil);
        assert_eq!(
            ports.weather_configured.last().unwrap().2,
            Language::PortugueseBrazil
        );
        assert_eq!(
            ports.monitor_languages.last(),
            Some(&Language::PortugueseBrazil)
        );
        let strip = ports
            .taskbar_models
            .last()
            .expect("modelo da faixa atualizado no idioma novo");
        assert_eq!(strip.language, Language::PortugueseBrazil);
        let UiServerMessage::CommandResult { id, result } = recv(&rx) else {
            panic!("esperado CommandResult");
        };
        assert_eq!(id, 40);
        assert_eq!(result, Ok(UiValue::None));

        coordinator.handle_event(
            BackendEvent::Weather(weather_needs_location(Language::PortugueseBrazil)),
            &mut ports,
        );
        let UiServerMessage::Snapshot(snapshot) = recv(&rx) else {
            panic!("esperado Snapshot do clima em português");
        };
        assert_eq!(snapshot.weather.label, "Localização não definida");
        let weather = snapshot
            .indicators
            .iter()
            .find(|view| view.kind == IndicatorKind::Weather)
            .expect("clima visível");
        assert_eq!(weather.detail, "Localização não definida");
    }
}
