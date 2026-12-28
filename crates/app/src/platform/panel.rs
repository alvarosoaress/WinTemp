//! Processo do painel: job object `KILL_ON_JOB_CLOSE`, pipe do usuário, foco e encerramento.
//!
//! A thread de controle do painel é a única dona do job object e do processo filho. Ela recebe
//! comandos por canal `std::sync::mpsc` (`Open(tab)` e `Shutdown`). Cada conexão aceita tem uma
//! thread leitora que avisa quando o pipe cai.

use std::fmt;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use monitor_core::ui_ipc::{
    PanelTab, UI_PROTOCOL_VERSION, UiClientMessage, UiHello, UiServerMessage, UiWelcome,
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

/// Controlador do processo do painel sob demanda.
pub struct PanelController {
    tx: Sender<WorkerMsg>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl PanelController {
    /// Cria o job object com `KILL_ON_JOB_CLOSE` e inicia a thread de controle do painel.
    ///
    /// `ui_exe` é o caminho do `monitor-de-barra-ui.exe` ao lado do executável principal.
    pub fn start(ui_exe: &Path) -> Result<Self, PanelError> {
        let job = create_kill_on_close_job().map_err(PanelError::JobObject)?;
        let (tx, rx) = mpsc::channel();
        let worker_tx = tx.clone();
        let ui_exe = ui_exe.to_path_buf();
        let join = thread::Builder::new()
            .name("panel-controller".to_owned())
            .spawn(move || panel_thread(job, ui_exe, rx, worker_tx))
            .map_err(PanelError::Thread)?;
        Ok(Self {
            tx,
            join: Mutex::new(Some(join)),
        })
    }

    /// Abre o painel na aba pedida. Se já houver painel aberto, só manda `Focus`.
    pub fn open(&self, tab: PanelTab) {
        if self
            .tx
            .send(WorkerMsg::Command(PanelCommand::Open(tab)))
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
    Open(PanelTab),
    Shutdown,
}

#[derive(Debug)]
enum WorkerMsg {
    Command(PanelCommand),
    ReaderClosed { generation: u64 },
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
    generation: u64,
    process: HANDLE,
    writer: PipeWriter,
}

fn panel_thread(
    job: JobHandle,
    ui_exe: PathBuf,
    rx: Receiver<WorkerMsg>,
    worker_tx: Sender<WorkerMsg>,
) {
    let mut active: Option<ActivePanel> = None;
    let mut next_generation: u64 = 0;

    loop {
        match rx.recv() {
            Ok(WorkerMsg::Command(PanelCommand::Open(tab))) => {
                if let Some(panel) = active.as_mut() {
                    if panel.writer.write_frame(&UiServerMessage::Focus).is_ok() {
                        continue;
                    }
                    crate::debug_log("painel: falha ao enviar Focus; encerrando filho atual");
                    cleanup_active(&mut active, job.0, CLOSE_WAIT_MS);
                }

                match launch_panel(tab, &ui_exe, job.0) {
                    Ok((process, reader, writer)) => {
                        next_generation += 1;
                        let generation = next_generation;
                        let reader_tx = worker_tx.clone();
                        let reader_spawn = thread::Builder::new()
                            .name("panel-pipe-reader".to_owned())
                            .spawn(move || reader_loop(reader, reader_tx, generation));
                        match reader_spawn {
                            Ok(_) => {
                                active = Some(ActivePanel {
                                    generation,
                                    process,
                                    writer,
                                });
                            }
                            Err(error) => {
                                crate::debug_log(&format!(
                                    "painel: falha ao criar thread leitora: {error}"
                                ));
                                terminate_and_close(process, job.0);
                            }
                        }
                    }
                    Err(error) => {
                        crate::debug_log(&format!("painel: falha ao abrir: {error}"));
                    }
                }
            }
            Ok(WorkerMsg::Command(PanelCommand::Shutdown)) => {
                if let Some(panel) = active.as_mut() {
                    let _ = panel.writer.write_frame(&UiServerMessage::Shutdown);
                }
                cleanup_active(&mut active, job.0, SHUTDOWN_WAIT_MS);
                break;
            }
            Ok(WorkerMsg::ReaderClosed { generation }) => {
                let is_current = active
                    .as_ref()
                    .is_some_and(|panel| panel.generation == generation);
                if is_current {
                    cleanup_active(&mut active, job.0, CLOSE_WAIT_MS);
                }
            }
            Err(_) => {
                // Controlador descartado sem shutdown explícito: encerra o filho.
                if let Some(panel) = active.as_mut() {
                    let _ = panel.writer.write_frame(&UiServerMessage::Shutdown);
                }
                cleanup_active(&mut active, job.0, SHUTDOWN_WAIT_MS);
                break;
            }
        }
    }
}

/// Espera o filho sair por até `wait_ms`, encerra o job e fecha o handle do processo.
fn cleanup_active(active: &mut Option<ActivePanel>, job: HANDLE, wait_ms: u32) {
    if let Some(panel) = active.take() {
        drop(panel.writer);
        unsafe {
            if wait_ms > 0 {
                let _ = WaitForSingleObject(panel.process, wait_ms);
            }
            let _ = TerminateJobObject(job, 0);
            let _ = CloseHandle(panel.process);
        }
    }
}

fn terminate_and_close(process: HANDLE, job: HANDLE) {
    unsafe {
        let _ = TerminateJobObject(job, 0);
        let _ = CloseHandle(process);
    }
}

/// Sobe o painel suspenso, atribui ao job, retoma, aceita o pipe e faz o handshake.
fn launch_panel(
    tab: PanelTab,
    ui_exe: &Path,
    job: HANDLE,
) -> Result<(HANDLE, PipeReader, PipeWriter), String> {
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
        Ok(Ok((reader, writer))) => Ok((process, reader, writer)),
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

/// Aceita a conexão em até 2 s, confere versão e PID do `Hello` e responde `Welcome`.
///
/// Nesta tarefa o `Welcome` sai daqui; a Tarefa 10 o move para o coordenador.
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
    match hello {
        UiClientMessage::Hello(UiHello {
            protocol_version,
            pid,
            ..
        }) => {
            if protocol_version != UI_PROTOCOL_VERSION {
                let _ = writer.write_frame(&UiServerMessage::ProtocolMismatch {
                    supported: UI_PROTOCOL_VERSION,
                });
                return Err(format!(
                    "versão do protocolo do painel divergente: {protocol_version}"
                ));
            }
            if pid != expected_pid {
                return Err(format!(
                    "PID do painel divergente: recebido {pid}, esperado {expected_pid}"
                ));
            }
        }
    }
    writer
        .write_frame(&UiServerMessage::Welcome(UiWelcome {
            protocol_version: UI_PROTOCOL_VERSION,
        }))
        .map_err(|error| format!("enviar Welcome ao painel: {error}"))?;
    Ok((reader, writer))
}

/// Lê do pipe até a desconexão e avisa a thread de controle qual conexão caiu.
fn reader_loop(mut reader: PipeReader, tx: Sender<WorkerMsg>, generation: u64) {
    loop {
        match reader.read_frame::<UiClientMessage>() {
            Ok(message) => {
                // A UI desta tarefa só manda Hello; mensagens seguintes são ignoradas até a Tarefa 10.
                crate::debug_log(&format!(
                    "painel: mensagem inesperada do cliente: {message:?}"
                ));
            }
            Err(error) => {
                crate::debug_log(&format!("painel: pipe encerrado: {error}"));
                break;
            }
        }
    }
    let _ = tx.send(WorkerMsg::ReaderClosed { generation });
}

fn build_command_line(ui_exe: &Path, tab: PanelTab) -> Vec<u16> {
    let mut line: Vec<u16> = Vec::new();
    line.push(b'"' as u16);
    line.extend(ui_exe.as_os_str().encode_wide());
    line.push(b'"' as u16);
    line.extend(" --tab ".encode_utf16());
    line.extend(tab.as_arg().encode_utf16());
    line.push(0);
    line
}
