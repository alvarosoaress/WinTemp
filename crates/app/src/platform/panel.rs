//! Processo do painel: job object `KILL_ON_JOB_CLOSE`, pipe do usuário, foco e encerramento.
//!
//! A thread de controle do painel é a única dona do job object e do processo filho. Ela recebe
//! comandos por canal `std::sync::mpsc` (`Open(tab)`, `Focus` e `Shutdown`). Depois de um
//! `Hello` válido (versão e PID do filho), ela entrega um [`UiSink`] ao coordenador por
//! [`PanelEvent::Connected`] e não envia `Welcome`: o coordenador responde com o snapshot.
//! A escrita no pipe roda numa thread própria, alimentada pelo `UiSink`; a leitura, em outra
//! thread, que repassa cada comando como [`PanelEvent::Message`].

use std::fmt;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use monitor_core::ui_ipc::{
    HelloValidation, PanelTab, UI_PROTOCOL_VERSION, UiClientMessage, UiServerMessage,
    validate_hello,
};
use monitor_core::ui_transport::{PipeReader, PipeWriter, UiServer};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

const ACCEPT_TIMEOUT: Duration = Duration::from_secs(2);
const HANDSHAKE_TIMEOUT_MS: u64 = 2500;
const SHUTDOWN_WAIT_MS: u32 = 1000;
const CLOSE_WAIT_MS: u32 = 250;

/// Falhas ao iniciar o controlador do painel.
#[derive(Debug)]
pub enum PanelError {
    JobObject(windows::core::Error),
    Thread(std::io::Error),
}

impl fmt::Display for PanelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JobObject(error) => write!(f, "job object do painel: {error}"),
            Self::Thread(error) => write!(f, "thread do painel: {error}"),
        }
    }
}

impl std::error::Error for PanelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::JobObject(error) => Some(error),
            Self::Thread(error) => Some(error),
        }
    }
}

/// Canal de saída para uma conexão do painel.
///
/// `send` só enfileira a mensagem para a thread escritora; nunca bloqueia o
/// coordenador, a bandeja ou a thread da barra.
#[derive(Debug, Clone)]
pub struct UiSink {
    tx: Sender<UiServerMessage>,
}

impl UiSink {
    pub(crate) fn from_sender(tx: Sender<UiServerMessage>) -> Self {
        Self { tx }
    }

    /// Enfileira uma mensagem; `false` se a thread escritora já encerrou.
    pub fn send(&self, message: UiServerMessage) -> bool {
        self.tx.send(message).is_ok()
    }
}

/// Eventos da conexão do painel entregues ao coordenador.
#[derive(Debug)]
pub enum PanelEvent {
    Connected {
        conn_id: u64,
        pid: u32,
        sink: UiSink,
    },
    Message {
        conn_id: u64,
        message: UiClientMessage,
    },
    Disconnected {
        conn_id: u64,
    },
}

/// Controlador do processo do painel sob demanda.
pub struct PanelController {
    tx: Sender<WorkerMsg>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl PanelController {
    /// Cria o job object com `KILL_ON_JOB_CLOSE` e inicia a thread de controle do painel.
    ///
    /// `ui_exe` é o caminho do `monitor-de-barra-ui.exe` ao lado do executável principal.
    /// Eventos de conexão/mensagem/desconexão chegam por `events`.
    pub fn start(ui_exe: &Path, events: Sender<PanelEvent>) -> Result<Self, PanelError> {
        let job = create_kill_on_close_job().map_err(PanelError::JobObject)?;
        let (tx, rx) = mpsc::channel();
        let worker_tx = tx.clone();
        let ui_exe = ui_exe.to_path_buf();
        let join = thread::Builder::new()
            .name("panel-controller".to_owned())
            .spawn(move || panel_thread(job, ui_exe, rx, worker_tx, events))
            .map_err(PanelError::Thread)?;
        Ok(Self {
            tx,
            join: Mutex::new(Some(join)),
        })
    }

    /// Abre o painel. `Some(tab)` força a aba via `--tab`; `None` omite `--tab` e
    /// deixa o painel escolher (Clima na primeira execução, Painel depois).
    /// Se já houver painel aberto, só manda `Focus`.
    pub fn open(&self, tab: Option<PanelTab>) {
        if self
            .tx
            .send(WorkerMsg::Command(PanelCommand::Open(tab)))
            .is_err()
        {
            crate::debug_log("painel: thread de controle já encerrada");
        }
    }

    /// Manda `Focus` ao painel aberto; sem painel aberto não faz nada.
    pub fn focus(&self) {
        if self
            .tx
            .send(WorkerMsg::Command(PanelCommand::Focus))
            .is_err()
        {
            crate::debug_log("painel: thread de controle já encerrada");
        }
    }

    /// Pede `Shutdown`, espera o filho sair por até 1 s e encerra o job. Idempotente.
    pub fn shutdown(&self) {
        let _ = self.tx.send(WorkerMsg::Command(PanelCommand::Shutdown));
        let handle = self.join.lock().ok().and_then(|mut guard| guard.take());
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

impl Drop for PanelController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Debug)]
enum PanelCommand {
    Open(Option<PanelTab>),
    Focus,
    Shutdown,
}

#[derive(Debug)]
enum WorkerMsg {
    Command(PanelCommand),
    ReaderClosed { conn_id: u64 },
    WriterClosed { conn_id: u64 },
}

/// Job object fechado no drop; fechar o handle mata os processos filhos.
struct JobHandle(HANDLE);

unsafe impl Send for JobHandle {}

impl Drop for JobHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn create_kill_on_close_job() -> windows::core::Result<JobHandle> {
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null())? };
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let result = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if let Err(error) = result {
        unsafe {
            let _ = CloseHandle(job);
        }
        return Err(error);
    }
    Ok(JobHandle(job))
}

struct ActivePanel {
    conn_id: u64,
    process: HANDLE,
    sink: UiSink,
}

fn panel_thread(
    job: JobHandle,
    ui_exe: PathBuf,
    rx: Receiver<WorkerMsg>,
    worker_tx: Sender<WorkerMsg>,
    events: Sender<PanelEvent>,
) {
    let mut active: Option<ActivePanel> = None;
    let mut next_conn_id: u64 = 0;

    loop {
        match rx.recv() {
            Ok(WorkerMsg::Command(PanelCommand::Open(tab))) => {
                if let Some(panel) = active.as_ref() {
                    if panel.sink.send(UiServerMessage::Focus) {
                        continue;
                    }
                    crate::debug_log("painel: falha ao enviar Focus; encerrando filho atual");
                    cleanup_active(&mut active, job.0, CLOSE_WAIT_MS, &events);
                }

                match launch_panel(tab, &ui_exe, job.0) {
                    Ok((process, pid, reader, writer)) => {
                        next_conn_id += 1;
                        let conn_id = next_conn_id;
                        let (sink_tx, sink_rx) = mpsc::channel::<UiServerMessage>();
                        let sink = UiSink::from_sender(sink_tx);

                        let writer_thread_tx = worker_tx.clone();
                        let writer_spawn = thread::Builder::new()
                            .name("panel-pipe-writer".to_owned())
                            .spawn(move || writer_loop(writer, sink_rx, writer_thread_tx, conn_id));
                        match writer_spawn {
                            Ok(handle) => drop(handle),
                            Err(error) => {
                                crate::debug_log(&format!(
                                    "painel: falha ao criar thread escritora: {error}"
                                ));
                                terminate_and_close(process, job.0);
                                continue;
                            }
                        }

                        // Entrega o sink ao coordenador antes de bombear quadros: assim
                        // nenhum comando do painel chega antes de Connected.
                        active = Some(ActivePanel {
                            conn_id,
                            process,
                            sink: sink.clone(),
                        });
                        let connected = events.send(PanelEvent::Connected { conn_id, pid, sink });

                        let reader_thread_tx = worker_tx.clone();
                        let reader_events = events.clone();
                        let reader_spawn = if connected.is_ok() {
                            thread::Builder::new()
                                .name("panel-pipe-reader".to_owned())
                                .spawn(move || {
                                    reader_loop(reader, reader_thread_tx, reader_events, conn_id)
                                })
                        } else {
                            crate::debug_log("painel: coordenador ausente ao conectar");
                            Err(std::io::Error::other("coordenador ausente"))
                        };
                        match reader_spawn {
                            Ok(handle) => drop(handle),
                            Err(error) => {
                                crate::debug_log(&format!(
                                    "painel: falha ao criar thread leitora: {error}"
                                ));
                                cleanup_active(&mut active, job.0, CLOSE_WAIT_MS, &events);
                            }
                        }
                    }
                    Err(error) => {
                        crate::debug_log(&format!("painel: falha ao abrir: {error}"));
                    }
                }
            }
            Ok(WorkerMsg::Command(PanelCommand::Focus)) => {
                if let Some(panel) = active.as_ref()
                    && !panel.sink.send(UiServerMessage::Focus)
                {
                    crate::debug_log("painel: falha ao enviar Focus; encerrando filho atual");
                    cleanup_active(&mut active, job.0, CLOSE_WAIT_MS, &events);
                }
            }
            Ok(WorkerMsg::Command(PanelCommand::Shutdown)) => {
                shutdown_active(&mut active, job.0, &events);
                break;
            }
            Ok(WorkerMsg::ReaderClosed { conn_id }) | Ok(WorkerMsg::WriterClosed { conn_id }) => {
                let is_current = active
                    .as_ref()
                    .is_some_and(|panel| panel.conn_id == conn_id);
                if is_current {
                    crate::debug_log("painel: conexão do painel encerrada");
                    cleanup_active(&mut active, job.0, CLOSE_WAIT_MS, &events);
                }
            }
            Err(_) => {
                // Controlador descartado sem shutdown explícito: encerra o filho.
                shutdown_active(&mut active, job.0, &events);
                break;
            }
        }
    }
}

fn shutdown_active(active: &mut Option<ActivePanel>, job: HANDLE, events: &Sender<PanelEvent>) {
    if let Some(panel) = active.as_ref() {
        let _ = panel.sink.send(UiServerMessage::Shutdown);
    }
    cleanup_active(active, job, SHUTDOWN_WAIT_MS, events);
}

/// Espera o filho sair por até `wait_ms`, encerra o job, fecha o handle e avisa a desconexão.
fn cleanup_active(
    active: &mut Option<ActivePanel>,
    job: HANDLE,
    wait_ms: u32,
    events: &Sender<PanelEvent>,
) {
    if let Some(panel) = active.take() {
        let conn_id = panel.conn_id;
        drop(panel.sink);
        unsafe {
            if wait_ms > 0 {
                let _ = WaitForSingleObject(panel.process, wait_ms);
            }
            let _ = TerminateJobObject(job, 0);
            let _ = CloseHandle(panel.process);
        }
        let _ = events.send(PanelEvent::Disconnected { conn_id });
    }
}

fn terminate_and_close(process: HANDLE, job: HANDLE) {
    unsafe {
        let _ = TerminateJobObject(job, 0);
        let _ = CloseHandle(process);
    }
}

/// Sobe o painel suspenso, atribui ao job, retoma, aceita o pipe e confere o `Hello`.
fn launch_panel(
    tab: Option<PanelTab>,
    ui_exe: &Path,
    job: HANDLE,
) -> Result<(HANDLE, u32, PipeReader, PipeWriter), String> {
    if !ui_exe.is_file() {
        return Err(format!(
            "executável do painel não encontrado: {}",
            ui_exe.display()
        ));
    }
    let server = UiServer::bind_default().map_err(|error| format!("bind do pipe: {error}"))?;

    let exe_wide: Vec<u16> = ui_exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut command_line = build_command_line(ui_exe, tab);
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    let flags = PROCESS_CREATION_FLAGS(CREATE_SUSPENDED.0 | CREATE_UNICODE_ENVIRONMENT.0);

    unsafe {
        CreateProcessW(
            PCWSTR(exe_wide.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            false,
            flags,
            None,
            PCWSTR::null(),
            &startup,
            &mut info,
        )
    }
    .map_err(|error| format!("CreateProcessW: {error}"))?;

    let process = info.hProcess;
    unsafe {
        if let Err(error) = AssignProcessToJobObject(job, process) {
            let _ = TerminateProcess(process, 1);
            let _ = CloseHandle(info.hThread);
            let _ = CloseHandle(process);
            return Err(format!("AssignProcessToJobObject: {error}"));
        }
        if ResumeThread(info.hThread) == u32::MAX {
            let error = windows::core::Error::from_thread();
            let _ = TerminateProcess(process, 1);
            let _ = CloseHandle(info.hThread);
            let _ = CloseHandle(process);
            return Err(format!("ResumeThread: {error}"));
        }
        let _ = CloseHandle(info.hThread);
    }

    let pid = info.dwProcessId;
    let (handshake_tx, handshake_rx) = mpsc::channel();
    let handshake_spawn = thread::Builder::new()
        .name("panel-handshake".to_owned())
        .spawn(move || {
            let result = handshake_with_client(server, pid);
            let _ = handshake_tx.send(result);
        });
    if let Err(error) = handshake_spawn {
        terminate_and_close(process, job);
        return Err(format!("thread de handshake: {error}"));
    }

    match handshake_rx.recv_timeout(Duration::from_millis(HANDSHAKE_TIMEOUT_MS)) {
        Ok(Ok((reader, writer))) => Ok((process, pid, reader, writer)),
        Ok(Err(error)) => {
            terminate_and_close(process, job);
            Err(error)
        }
        Err(RecvTimeoutError::Timeout) => {
            terminate_and_close(process, job);
            Err("tempo esgotado no handshake do painel".to_owned())
        }
        Err(RecvTimeoutError::Disconnected) => {
            terminate_and_close(process, job);
            Err("thread de handshake terminou sem resposta".to_owned())
        }
    }
}

/// Aceita a conexão em até 2 s, confere versão e PID do `Hello`.
///
/// Não envia `Welcome`: um `Hello` válido devolve leitor e escritor e o coordenador
/// responde `Welcome { protocol_version, snapshot }` ao receber `Connected`.
fn handshake_with_client(
    server: UiServer,
    expected_pid: u32,
) -> Result<(PipeReader, PipeWriter), String> {
    let connection = server
        .accept_timeout(ACCEPT_TIMEOUT)
        .map_err(|error| format!("aceitar conexão do painel: {error}"))?;
    let (mut reader, mut writer) = connection
        .split()
        .map_err(|error| format!("separar pipe do painel: {error}"))?;
    let hello: UiClientMessage = reader
        .read_frame()
        .map_err(|error| format!("ler Hello do painel: {error}"))?;
    match validate_hello(hello, expected_pid) {
        HelloValidation::Valid(_) => Ok((reader, writer)),
        HelloValidation::ProtocolMismatch { received } => {
            let _ = writer.write_frame(&UiServerMessage::ProtocolMismatch {
                supported: UI_PROTOCOL_VERSION,
            });
            Err(format!(
                "versão do protocolo do painel divergente: {received}"
            ))
        }
        HelloValidation::WrongPid { received, expected } => Err(format!(
            "PID do painel divergente: recebido {received}, esperado {expected}"
        )),
        HelloValidation::NotHello => Err("primeira mensagem do painel não foi Hello".to_owned()),
    }
}

/// Lê do pipe até a desconexão e repassa cada comando ao coordenador.
fn reader_loop(
    mut reader: PipeReader,
    worker_tx: Sender<WorkerMsg>,
    events: Sender<PanelEvent>,
    conn_id: u64,
) {
    loop {
        match reader.read_frame::<UiClientMessage>() {
            Ok(UiClientMessage::Command { id, command }) => {
                let message = UiClientMessage::Command { id, command };
                if events
                    .send(PanelEvent::Message { conn_id, message })
                    .is_err()
                {
                    break;
                }
            }
            Ok(UiClientMessage::Hello(_)) => {
                crate::debug_log("painel: segundo Hello recebido; encerrando conexão");
                break;
            }
            Err(error) => {
                crate::debug_log(&format!("painel: pipe encerrado: {error}"));
                break;
            }
        }
    }
    let _ = worker_tx.send(WorkerMsg::ReaderClosed { conn_id });
}

/// Thread escritora: única que chama `WriteFile` no pipe do painel.
///
/// Termina com `Shutdown`, com erro de escrita ou quando todos os `UiSink` somem.
fn writer_loop(
    mut writer: PipeWriter,
    rx: Receiver<UiServerMessage>,
    worker_tx: Sender<WorkerMsg>,
    conn_id: u64,
) {
    let mut failed = false;
    while let Ok(message) = rx.recv() {
        let shutdown = matches!(message, UiServerMessage::Shutdown);
        if let Err(error) = writer.write_frame(&message) {
            crate::debug_log(&format!("painel: falha ao escrever no pipe: {error}"));
            failed = true;
            break;
        }
        if shutdown {
            break;
        }
    }
    if failed {
        let _ = worker_tx.send(WorkerMsg::WriterClosed { conn_id });
    }
}

fn build_command_line(ui_exe: &Path, tab: Option<PanelTab>) -> Vec<u16> {
    let mut line: Vec<u16> = Vec::new();
    line.push(b'"' as u16);
    line.extend(ui_exe.as_os_str().encode_wide());
    line.push(b'"' as u16);
    if let Some(tab) = tab {
        line.extend(" --tab ".encode_utf16());
        line.extend(tab.as_arg().encode_utf16());
    }
    line.push(0);
    line
}

#[cfg(test)]
mod tests {
    use std::process;
    use std::time::Duration;

    use monitor_core::ui_ipc::{UiHello, parse_panel_tab_args};
    use monitor_core::ui_transport::{UiClient, UiServer};

    use super::*;

    fn unique_name(label: &str) -> String {
        format!("MonitorDeBarra.AppTest.{}.{label}", process::id())
    }

    #[test]
    fn ui_sink_reports_closed_writer_channel() {
        let (tx, rx) = mpsc::channel();
        let sink = UiSink::from_sender(tx);
        assert!(sink.send(UiServerMessage::Focus));
        assert_eq!(rx.recv().unwrap(), UiServerMessage::Focus);
        drop(rx);
        assert!(!sink.send(UiServerMessage::Focus));
    }

    #[test]
    fn handshake_accepts_matching_hello_and_does_not_send_welcome() {
        let name = unique_name("ok");
        let expected_pid = process::id();
        let client = thread::spawn({
            let name = name.clone();
            move || {
                let client = UiClient::connect(&name, Duration::from_secs(3)).expect("connect");
                let (mut reader, mut writer) = client.split().expect("split");
                writer
                    .write_frame(&UiClientMessage::Hello(UiHello {
                        protocol_version: UI_PROTOCOL_VERSION,
                        pid: expected_pid,
                        tab: Some(PanelTab::Panel),
                    }))
                    .expect("hello");
                // O primeiro quadro recebido precisa ser o que o teste escrever depois
                // do handshake (Focus), nunca um Welcome enviado pelo handshake.
                let first: UiServerMessage = reader.read_frame().expect("primeiro quadro");
                assert_eq!(first, UiServerMessage::Focus);
            }
        });

        let server = UiServer::bind_named(&name).expect("bind");
        let (reader, mut writer) =
            handshake_with_client(server, expected_pid).expect("handshake válido");
        writer.write_frame(&UiServerMessage::Focus).expect("focus");
        client.join().expect("client");
        drop(reader);
        drop(writer);
    }

    #[test]
    fn handshake_rejects_wrong_pid() {
        let name = unique_name("pid");
        let expected_pid = process::id();
        let client = thread::spawn({
            let name = name.clone();
            move || {
                let client = UiClient::connect(&name, Duration::from_secs(3)).expect("connect");
                let (mut reader, mut writer) = client.split().expect("split");
                writer
                    .write_frame(&UiClientMessage::Hello(UiHello {
                        protocol_version: UI_PROTOCOL_VERSION,
                        pid: expected_pid.wrapping_add(1),
                        tab: None,
                    }))
                    .expect("hello");
                let reply = reader.read_frame::<UiServerMessage>();
                assert!(
                    reply.is_err(),
                    "PID errado não pode receber Welcome: {reply:?}"
                );
            }
        });
        let server = UiServer::bind_named(&name).expect("bind");
        let error = handshake_with_client(server, expected_pid)
            .err()
            .expect("deve rejeitar");
        assert!(error.contains("PID"), "{error}");
        client.join().expect("client");
    }

    #[test]
    fn handshake_rejects_wrong_protocol_version_with_mismatch_frame() {
        let name = unique_name("version");
        let expected_pid = process::id();
        let client = thread::spawn({
            let name = name.clone();
            move || {
                let client = UiClient::connect(&name, Duration::from_secs(3)).expect("connect");
                let (mut reader, mut writer) = client.split().expect("split");
                writer
                    .write_frame(&UiClientMessage::Hello(UiHello {
                        protocol_version: UI_PROTOCOL_VERSION + 1,
                        pid: expected_pid,
                        tab: None,
                    }))
                    .expect("hello");
                let reply: UiServerMessage = reader.read_frame().expect("mismatch");
                assert_eq!(
                    reply,
                    UiServerMessage::ProtocolMismatch {
                        supported: UI_PROTOCOL_VERSION
                    }
                );
                assert!(reader.read_frame::<UiServerMessage>().is_err());
            }
        });
        let server = UiServer::bind_named(&name).expect("bind");
        let error = handshake_with_client(server, expected_pid)
            .err()
            .expect("deve rejeitar");
        assert!(error.contains("versão"), "{error}");
        client.join().expect("client");
    }

    fn command_line_text(ui_exe: &Path, tab: Option<PanelTab>) -> String {
        let units = build_command_line(ui_exe, tab);
        assert_eq!(units.last(), Some(&0));
        String::from_utf16(&units[..units.len() - 1]).expect("linha UTF-16 válida")
    }

    fn command_line_tab(ui_exe: &Path, tab: Option<PanelTab>) -> Option<PanelTab> {
        let text = command_line_text(ui_exe, tab);
        let rest = text
            .strip_prefix('"')
            .and_then(|rest| rest.split_once('"'))
            .map(|(_, args)| args)
            .expect("executável entre aspas");
        parse_panel_tab_args(rest.split_whitespace())
    }

    #[test]
    fn default_command_line_omits_tab_and_explicit_tab_wins() {
        let ui_exe = Path::new(r"C:\Program Files\Monitor de Barra\monitor-de-barra-ui.exe");

        let default_line = command_line_text(ui_exe, None);
        assert_eq!(
            default_line,
            "\"C:\\Program Files\\Monitor de Barra\\monitor-de-barra-ui.exe\""
        );
        assert!(!default_line.contains("--tab"));
        assert_eq!(command_line_tab(ui_exe, None), None);

        assert_eq!(
            command_line_text(ui_exe, Some(PanelTab::Panel)),
            "\"C:\\Program Files\\Monitor de Barra\\monitor-de-barra-ui.exe\" --tab painel"
        );
        assert_eq!(
            command_line_tab(ui_exe, Some(PanelTab::Panel)),
            Some(PanelTab::Panel)
        );
        assert_eq!(
            command_line_tab(ui_exe, Some(PanelTab::Climate)),
            Some(PanelTab::Climate)
        );
        assert_eq!(
            command_line_tab(ui_exe, Some(PanelTab::System)),
            Some(PanelTab::System)
        );
    }

    #[test]
    fn default_panel_command_line_resolves_climate_on_first_run_and_panel_after_setup() {
        use monitor_core::config::{Config, LocationSetting};

        let ui_exe = Path::new(r"C:\Program Files\Monitor de Barra\monitor-de-barra-ui.exe");
        let first_run_config = Config::default();
        let first_run = matches!(first_run_config.weather.location, LocationSetting::Unset);
        assert!(first_run);

        // Sem --tab: o painel recebe None e escolhe Clima na primeira execução.
        let default_args = command_line_tab(ui_exe, None);
        assert_eq!(
            PanelTab::resolve_initial(default_args, first_run),
            PanelTab::Climate
        );

        // --tab painel explícito vence mesmo na primeira execução.
        let explicit_panel = command_line_tab(ui_exe, Some(PanelTab::Panel));
        assert_eq!(
            PanelTab::resolve_initial(explicit_panel, first_run),
            PanelTab::Panel
        );

        // Depois de configurar a localização, o padrão sem --tab abre Painel.
        let mut configured = Config::default();
        configured.weather.location = LocationSetting::Ip;
        let after_setup = matches!(configured.weather.location, LocationSetting::Unset);
        assert!(!after_setup);
        let default_args = command_line_tab(ui_exe, None);
        assert_eq!(
            PanelTab::resolve_initial(default_args, after_setup),
            PanelTab::Panel
        );
    }
}
