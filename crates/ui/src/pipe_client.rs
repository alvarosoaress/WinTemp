//! Cliente do named pipe do painel.
//!
//! O foreground do GPUI nunca bloqueia no pipe: uma thread leitora converte
//! `UiServerMessage` em [`ClientEvent`] e uma thread escritora envia `Hello` e
//! comandos, numerando cada comando com um `id` crescente.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender as AsyncSender};
use monitor_core::ui_ipc::{
    AppSnapshot, PanelTab, UI_PROTOCOL_VERSION, UiClientMessage, UiCommand, UiError, UiHello,
    UiServerMessage, UiValue,
};
use monitor_core::ui_transport::{PipeReader, PipeWriter, UiClient, UiTransportError};

/// Falhas ao abrir ou iniciar o cliente do pipe.
#[derive(Debug)]
pub enum ClientError {
    Transport(UiTransportError),
    Closed(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(error) => write!(f, "{error}"),
            Self::Closed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<UiTransportError> for ClientError {
    fn from(error: UiTransportError) -> Self {
        Self::Transport(error)
    }
}

/// Eventos entregues ao painel pela thread leitora.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum ClientEvent {
    Snapshot(AppSnapshot),
    Result {
        id: u64,
        result: Result<UiValue, UiError>,
    },
    Focus,
    Disconnected,
}

enum Outbound {
    Hello(UiHello),
    Command { id: u64, command: UiCommand },
}

/// Cliente assíncrono do coordenador. Clone é barato somente para leitura de eventos;
/// o cliente em si é mantido pelo `PanelApp`.
pub struct PanelClient {
    commands: Sender<Outbound>,
    events: Receiver<ClientEvent>,
    next_id: Arc<AtomicU64>,
}

impl PanelClient {
    /// Conecta ao pipe e inicia as threads leitora e escritora.
    ///
    /// O `Hello` é enviado por [`PanelClient::send_hello`] logo em seguida, para
    /// que `main` consiga reportar falha de conexão antes de abrir a janela.
    pub fn connect(pipe_name: &str, timeout: Duration) -> Result<Self, ClientError> {
        let client = UiClient::connect(pipe_name, timeout)?;
        let (reader, writer) = client.split()?;
        let (command_tx, command_rx) = mpsc::channel::<Outbound>();
        let (event_tx, event_rx) = async_channel::unbounded::<ClientEvent>();
        let writer_events = event_tx.clone();
        let closed = Arc::new(AtomicBool::new(false));

        let reader_closed = Arc::clone(&closed);
        thread::Builder::new()
            .name("ui-pipe-reader".to_string())
            .spawn(move || reader_loop(reader, event_tx, reader_closed))
            .map_err(|error| ClientError::Closed(format!("thread leitora do pipe: {error}")))?;

        let writer_closed = Arc::clone(&closed);
        if let Err(error) = thread::Builder::new()
            .name("ui-pipe-writer".to_string())
            .spawn(move || writer_loop(writer, command_rx, writer_events, writer_closed))
        {
            closed.store(true, Ordering::SeqCst);
            return Err(ClientError::Closed(format!(
                "thread escritora do pipe: {error}"
            )));
        }

        Ok(Self {
            commands: command_tx,
            events: event_rx,
            next_id: Arc::new(AtomicU64::new(1)),
        })
    }

    /// Envia o `Hello` inicial (versão do protocolo, PID e aba opcional).
    pub fn send_hello(&self, tab: Option<PanelTab>) -> Result<(), ClientError> {
        let hello = UiHello {
            protocol_version: UI_PROTOCOL_VERSION,
            pid: std::process::id(),
            tab,
        };
        self.commands
            .send(Outbound::Hello(hello))
            .map_err(|_| ClientError::Closed("thread escritora do pipe encerrada".to_string()))
    }

    /// Envia um comando e devolve o `id` usado no `CommandResult`.
    pub fn send(&self, command: UiCommand) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        if self
            .commands
            .send(Outbound::Command { id, command })
            .is_err()
        {
            // A thread escritora avisa a desconexão pelo canal de eventos.
        }
        id
    }

    /// Receiver de eventos do servidor (snapshots, resultados, foco e desconexão).
    pub fn events(&self) -> Receiver<ClientEvent> {
        self.events.clone()
    }
}

fn reader_loop(mut reader: PipeReader, events: AsyncSender<ClientEvent>, closed: Arc<AtomicBool>) {
    loop {
        match reader.read_frame::<UiServerMessage>() {
            Ok(UiServerMessage::Welcome {
                protocol_version,
                snapshot,
            }) => {
                if protocol_version != UI_PROTOCOL_VERSION {
                    let _ = events.send_blocking(ClientEvent::Disconnected);
                    break;
                }
                if events
                    .send_blocking(ClientEvent::Snapshot(snapshot))
                    .is_err()
                {
                    break;
                }
            }
            Ok(UiServerMessage::Snapshot(snapshot)) => {
                if events
                    .send_blocking(ClientEvent::Snapshot(snapshot))
                    .is_err()
                {
                    break;
                }
            }
            Ok(UiServerMessage::CommandResult { id, result }) => {
                if events
                    .send_blocking(ClientEvent::Result { id, result })
                    .is_err()
                {
                    break;
                }
            }
            Ok(UiServerMessage::Focus) => {
                if events.send_blocking(ClientEvent::Focus).is_err() {
                    break;
                }
            }
            Ok(UiServerMessage::Shutdown) => {
                let _ = events.send_blocking(ClientEvent::Disconnected);
                break;
            }
            Ok(UiServerMessage::ProtocolMismatch { supported }) => {
                eprintln!(
                    "monitor-de-barra-ui: protocolo incompatível; suportado pelo coordenador: {supported}"
                );
                let _ = events.send_blocking(ClientEvent::Disconnected);
                break;
            }
            Err(error) => {
                eprintln!("monitor-de-barra-ui: pipe encerrado: {error}");
                let _ = events.send_blocking(ClientEvent::Disconnected);
                break;
            }
        }
    }
    closed.store(true, Ordering::SeqCst);
}

fn writer_loop(
    mut writer: PipeWriter,
    commands: mpsc::Receiver<Outbound>,
    events: AsyncSender<ClientEvent>,
    closed: Arc<AtomicBool>,
) {
    loop {
        let outbound = match commands.recv_timeout(Duration::from_millis(100)) {
            Ok(outbound) => outbound,
            Err(RecvTimeoutError::Timeout) => {
                if closed.load(Ordering::SeqCst) {
                    break;
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if closed.load(Ordering::SeqCst) {
            break;
        }
        let result = match outbound {
            Outbound::Hello(hello) => writer.write_frame(&UiClientMessage::Hello(hello)),
            Outbound::Command { id, command } => {
                writer.write_frame(&UiClientMessage::Command { id, command })
            }
        };
        if let Err(error) = result {
            eprintln!("monitor-de-barra-ui: falha ao escrever no pipe: {error}");
            closed.store(true, Ordering::SeqCst);
            let _ = events.try_send(ClientEvent::Disconnected);
            break;
        }
    }
}
