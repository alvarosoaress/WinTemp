//! Protocolo do painel: tipos das mensagens e enquadramento JSON com prefixo de tamanho.
//!
//! Cada quadro é um inteiro `u32` little-endian com o tamanho do corpo JSON UTF-8,
//! seguido do corpo. O corpo não pode passar de [`MAX_FRAME_BYTES`].

use std::fmt;
use std::io::{Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::config::{
    Config, CpuIconChoice, FallbackIconMode, GpuIconChoice, Language, MonitorChoice, Place,
    RefreshKind, Theme, TrayMode, WeatherIconChoice,
};
use crate::domain::{
    IndicatorKind, IndicatorState, IndicatorView, MonitorInfo, PlacementMode, ReadingState,
    WeatherIcon,
};
use crate::weather::Freshness;

/// Versão do protocolo de mensagens entre o processo principal e o painel.
pub const UI_PROTOCOL_VERSION: u32 = 1;

/// Tamanho máximo do corpo JSON de um quadro (1 MiB).
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// Aba inicial pedida pelo coordenador ao abrir o painel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelTab {
    Panel,
    Climate,
    System,
}

impl PanelTab {
    /// Converte o valor do argumento `--tab` (`painel`, `clima` ou `sistema`).
    pub fn from_arg(arg: &str) -> Option<Self> {
        match arg {
            "painel" => Some(Self::Panel),
            "clima" => Some(Self::Climate),
            "sistema" => Some(Self::System),
            _ => None,
        }
    }

    /// Valor do argumento `--tab` correspondente à aba.
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Panel => "painel",
            Self::Climate => "clima",
            Self::System => "sistema",
        }
    }

    /// Resolve a aba inicial do painel: `--tab` explícito vence; sem ele, a
    /// primeira execução (localização não definida) abre em Clima e depois em Painel.
    pub fn resolve_initial(cli_tab: Option<Self>, first_run: bool) -> Self {
        cli_tab.unwrap_or(if first_run {
            Self::Climate
        } else {
            Self::Panel
        })
    }
}

/// Extrai `--tab` de argumentos de linha de comando (`--tab painel` ou `--tab=painel`).
pub fn parse_panel_tab_args<I, S>(args: I) -> Option<PanelTab>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let arg = arg.as_ref();
        if arg == "--tab" {
            if let Some(value) = args.next()
                && let Some(tab) = PanelTab::from_arg(value.as_ref())
            {
                return Some(tab);
            }
        } else if let Some(value) = arg.strip_prefix("--tab=")
            && let Some(tab) = PanelTab::from_arg(value)
        {
            return Some(tab);
        }
    }
    None
}

/// Primeira mensagem do painel: versão do protocolo, PID do processo do painel e aba inicial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiHello {
    pub protocol_version: u32,
    pub pid: u32,
    #[serde(default)]
    pub tab: Option<PanelTab>,
}

/// Resultado da conferência do `Hello` recebido do painel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelloValidation {
    /// Versão e PID conferem; a mensagem é um `Hello` válido.
    Valid(UiHello),
    /// Versão do protocolo diferente da suportada.
    ProtocolMismatch { received: u32 },
    /// PID diferente do processo filho criado pelo controlador.
    WrongPid { received: u32, expected: u32 },
    /// A primeira mensagem não foi um `Hello`.
    NotHello,
}

/// Confere o primeiro quadro do painel contra a versão suportada e o PID do filho.
pub fn validate_hello(message: UiClientMessage, expected_pid: u32) -> HelloValidation {
    match message {
        UiClientMessage::Hello(hello) => {
            if hello.protocol_version != UI_PROTOCOL_VERSION {
                HelloValidation::ProtocolMismatch {
                    received: hello.protocol_version,
                }
            } else if hello.pid != expected_pid {
                HelloValidation::WrongPid {
                    received: hello.pid,
                    expected: expected_pid,
                }
            } else {
                HelloValidation::Valid(hello)
            }
        }
        UiClientMessage::Command { .. } => HelloValidation::NotHello,
    }
}

/// Comandos que o painel envia ao coordenador. Serializados com tag `type` em `snake_case`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiCommand {
    SetIndicatorVisible { kind: IndicatorKind, visible: bool },
    MoveIndicator { kind: IndicatorKind, delta: i8 },
    SetRefresh { kind: RefreshKind, value: u32 },
    SetTheme { theme: Theme },
    SetLanguage { language: Language },
    SetGpuIcon { icon: GpuIconChoice },
    SetCpuIcon { icon: CpuIconChoice },
    SetWeatherIcon { mode: WeatherIconChoice },
    SetTrayMode { mode: TrayMode },
    SetMonitor { monitor: MonitorChoice },
    SetFallbackIconMode { mode: FallbackIconMode },
    SetStartup { enabled: bool },
    UseIpLocation,
    SetManualLocation { place: Place },
    ClearLocation,
    SearchPlaces { query: String },
    RefreshNow { kind: Option<IndicatorKind> },
    OpenExternal { url: String },
    OpenLogs,
    ActivateCpuHelper,
    RemoveCpuHelper,
}

/// Mensagens enviadas pelo painel ao coordenador.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiClientMessage {
    Hello(UiHello),
    Command { id: u64, command: UiCommand },
}

/// Resposta de um comando bem-sucedido.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiValue {
    None,
    Places(Vec<Place>),
    Refreshed {
        sensors_updated: bool,
        weather_updated: bool,
        weather_retry_after_secs: Option<u64>,
    },
}

/// Códigos de erro de comando do painel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiErrorCode {
    InvalidInput,
    SaveFailed,
    NoLocation,
    NotReady,
    Busy,
    UnsupportedUrl,
    Internal,
    Protocol,
}

/// Erro devolvido em `CommandResult`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiError {
    pub code: UiErrorCode,
    pub message: String,
    #[serde(default)]
    pub retry_after_secs: Option<u64>,
}

impl UiError {
    pub fn new(code: UiErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retry_after_secs: None,
        }
    }
}

/// Estado de gravação da configuração exibido no painel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveStatus {
    Idle,
    Saved { at_unix_ms: i64 },
    Failed { message: String },
}

/// Como a configuração foi carregada no arranque.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigLoadStatus {
    Normal,
    FromBackup,
    DefaultsAfterCorruption { quarantined_path: String },
    FutureVersion,
}

/// Estado do auxiliar de CPU.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelperStatus {
    NotInstalled,
    Installing,
    Active { temp_c: f32, at_unix_ms: i64 },
    Removing,
    DriverMissing,
    UnsupportedCpu,
    Error { code: i32, message: String },
    Cancelled,
}

/// Leituras atuais de GPU e CPU.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadingsView {
    pub gpu: ReadingState,
    pub cpu: ReadingState,
}

/// Estado do clima exibido no painel e na faixa.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherView {
    pub state: IndicatorState,
    pub temp_c: Option<f32>,
    pub label: String,
    pub icon: WeatherIcon,
    pub place: Option<Place>,
    pub updated_at_unix: Option<i64>,
    pub freshness: Freshness,
    pub description: String,
}

/// Link de atribuição (texto e URL da allowlist).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttributionLink {
    pub label: String,
    pub url: String,
}

/// Snapshot completo do estado do app enviado ao painel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSnapshot {
    pub version: String,
    pub save_status: SaveStatus,
    pub config_load_status: ConfigLoadStatus,
    pub config: Config,
    pub indicators: Vec<IndicatorView>,
    #[serde(default)]
    pub monitors: Vec<MonitorInfo>,
    pub readings: ReadingsView,
    pub weather: WeatherView,
    pub helper: HelperStatus,
    pub placement_mode: PlacementMode,
    pub first_run: bool,
    pub attribution_links: Vec<AttributionLink>,
    /// Estado efetivo do início com o Windows, lido do registro a cada snapshot.
    pub startup_effective: bool,
}

/// Mensagens enviadas pelo coordenador ao painel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiServerMessage {
    Welcome {
        protocol_version: u32,
        snapshot: AppSnapshot,
    },
    Snapshot(AppSnapshot),
    CommandResult {
        id: u64,
        result: Result<UiValue, UiError>,
    },
    ProtocolMismatch {
        supported: u32,
    },
    Focus,
    Shutdown,
}

/// Falhas de enquadramento, leitura ou escrita de quadros.
#[derive(Debug)]
pub enum FrameError {
    Io(std::io::Error),
    TooLarge { len: usize },
    InvalidJson(serde_json::Error),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "erro de E/S no quadro: {error}"),
            Self::TooLarge { len } => write!(
                f,
                "quadro com {len} bytes excede o limite de {MAX_FRAME_BYTES} bytes"
            ),
            Self::InvalidJson(error) => write!(f, "JSON inválido no quadro: {error}"),
        }
    }
}

impl std::error::Error for FrameError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::InvalidJson(error) => Some(error),
            Self::TooLarge { .. } => None,
        }
    }
}

impl From<std::io::Error> for FrameError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for FrameError {
    fn from(error: serde_json::Error) -> Self {
        Self::InvalidJson(error)
    }
}

/// Serializa `value` e devolve o quadro completo (prefixo `u32` + corpo JSON).
pub fn encode_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, FrameError> {
    let body = serde_json::to_vec(value)?;
    if body.len() > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge { len: body.len() });
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// Decodifica um quadro completo (prefixo `u32` + corpo JSON).
pub fn decode_frame<T: DeserializeOwned>(frame: &[u8]) -> Result<T, FrameError> {
    if frame.len() < 4 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "quadro sem prefixo de tamanho",
        )
        .into());
    }
    let len = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge { len });
    }
    if frame.len() - 4 != len {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            format!(
                "quadro declara {len} bytes de corpo, mas traz {}",
                frame.len() - 4
            ),
        )
        .into());
    }
    Ok(serde_json::from_slice(&frame[4..])?)
}

/// Escreve um quadro completo em `writer`.
pub fn write_frame<T: Serialize>(writer: &mut impl Write, value: &T) -> Result<(), FrameError> {
    let frame = encode_frame(value)?;
    writer.write_all(&frame)?;
    writer.flush()?;
    Ok(())
}

/// Lê um quadro de `reader`, recusando tamanho acima do limite antes de alocar o corpo.
pub fn read_frame<T: DeserializeOwned>(reader: &mut impl Read) -> Result<T, FrameError> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(FrameError::TooLarge { len });
    }
    let mut body = vec![0u8; len];
    reader.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

#[cfg(test)]
pub(crate) fn sample_place_for_tests() -> crate::config::Place {
    crate::config::Place {
        name: "São Paulo".to_string(),
        admin1: Some("São Paulo".to_string()),
        country_code: Some("BR".to_string()),
        latitude: -23.55,
        longitude: -46.63,
        timezone: Some("America/Sao_Paulo".to_string()),
        source: crate::config::PlaceSource::Manual,
    }
}

#[cfg(test)]
pub(crate) fn sample_snapshot_for_tests() -> AppSnapshot {
    use crate::config::{Config, Theme};
    use crate::domain::{
        IconKind, IndicatorKind, IndicatorState, IndicatorView, PlacementMode, ReadingState,
        UnavailableReason, WeatherIcon,
    };
    use crate::weather::Freshness;

    AppSnapshot {
        version: "0.1.0".to_string(),
        save_status: SaveStatus::Saved {
            at_unix_ms: 1_700_000_000_000,
        },
        config_load_status: ConfigLoadStatus::FromBackup,
        config: Config {
            theme: Theme::Dark,
            ..Config::default()
        },
        indicators: vec![IndicatorView {
            kind: IndicatorKind::Gpu,
            icon: IconKind::Gpu,
            text: "45°".to_string(),
            detail: "GPU 45 °C".to_string(),
            state: IndicatorState::Ok,
        }],
        monitors: Vec::new(),
        readings: ReadingsView {
            gpu: ReadingState::Ok {
                value_c: 45.0,
                at_unix_ms: 1_700_000_000_000,
            },
            cpu: ReadingState::Unavailable(UnavailableReason::NeedsSetup),
        },
        weather: WeatherView {
            state: IndicatorState::Ok,
            temp_c: Some(28.0),
            label: "Céu limpo".to_string(),
            icon: WeatherIcon::ClearDay,
            place: Some(sample_place_for_tests()),
            updated_at_unix: Some(1_700_000_000),
            freshness: Freshness::Fresh,
            description: "Céu limpo · 28 °C".to_string(),
        },
        helper: HelperStatus::Active {
            temp_c: 52.0,
            at_unix_ms: 1_700_000_000_000,
        },
        placement_mode: PlacementMode::Full,
        first_run: false,
        attribution_links: vec![AttributionLink {
            label: "Open-Meteo".to_string(),
            url: "https://open-meteo.com/".to_string(),
        }],
        startup_effective: true,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn frame_roundtrip_hello() {
        let hello = UiClientMessage::Hello(UiHello {
            protocol_version: UI_PROTOCOL_VERSION,
            pid: 4242,
            tab: Some(PanelTab::Climate),
        });

        let encoded = encode_frame(&hello).expect("encode hello");
        assert_eq!(
            u32::from_le_bytes(encoded[..4].try_into().unwrap()) as usize,
            encoded.len() - 4
        );
        assert_eq!(decode_frame::<UiClientMessage>(&encoded).unwrap(), hello);

        let mut buffer = Vec::new();
        write_frame(&mut buffer, &hello).expect("write hello");
        assert_eq!(buffer, encoded);
        let decoded: UiClientMessage = read_frame(&mut Cursor::new(buffer)).expect("read hello");
        assert_eq!(decoded, hello);

        let server_messages = [
            UiServerMessage::Welcome {
                protocol_version: UI_PROTOCOL_VERSION,
                snapshot: sample_snapshot_for_tests(),
            },
            UiServerMessage::ProtocolMismatch { supported: 1 },
            UiServerMessage::Focus,
            UiServerMessage::Shutdown,
        ];
        for message in server_messages {
            let mut buffer = Vec::new();
            write_frame(&mut buffer, &message).expect("write server message");
            let decoded: UiServerMessage =
                read_frame(&mut Cursor::new(buffer)).expect("read server message");
            assert_eq!(decoded, message);
        }

        let no_tab = UiClientMessage::Hello(UiHello {
            protocol_version: UI_PROTOCOL_VERSION,
            pid: 7,
            tab: None,
        });
        let encoded = encode_frame(&no_tab).expect("encode hello without tab");
        assert_eq!(decode_frame::<UiClientMessage>(&encoded).unwrap(), no_tab);
    }

    #[test]
    fn frame_rejects_oversized_length() {
        // Only the 4-byte header is present: allocating the body would hit EOF instead.
        let header = ((MAX_FRAME_BYTES + 1) as u32).to_le_bytes();
        let error = read_frame::<UiClientMessage>(&mut Cursor::new(header)).unwrap_err();
        assert!(matches!(error, FrameError::TooLarge { .. }), "{error:?}");

        let oversized = vec![b'x'; MAX_FRAME_BYTES + 1];
        let error = encode_frame(&oversized).unwrap_err();
        assert!(matches!(error, FrameError::TooLarge { .. }), "{error:?}");
    }

    #[test]
    fn frame_rejects_truncated_body() {
        let mut frame = 100u32.to_le_bytes().to_vec();
        frame.extend_from_slice(b"{\"Hello\":");
        let error = read_frame::<UiClientMessage>(&mut Cursor::new(frame)).unwrap_err();
        match error {
            FrameError::Io(io_error) => {
                assert_eq!(io_error.kind(), std::io::ErrorKind::UnexpectedEof)
            }
            other => panic!("expected Io(UnexpectedEof), got {other:?}"),
        }

        let error = read_frame::<UiClientMessage>(&mut Cursor::new(vec![1u8, 2])).unwrap_err();
        assert!(matches!(error, FrameError::Io(_)), "{error:?}");

        let error = decode_frame::<UiClientMessage>(&[10, 0, 0, 0, b'{', b'}']).unwrap_err();
        assert!(matches!(error, FrameError::Io(_)), "{error:?}");
    }

    #[test]
    fn frame_rejects_invalid_json() {
        let body = b"not json";
        let mut frame = (body.len() as u32).to_le_bytes().to_vec();
        frame.extend_from_slice(body);
        let error = read_frame::<UiClientMessage>(&mut Cursor::new(frame.clone())).unwrap_err();
        assert!(matches!(error, FrameError::InvalidJson(_)), "{error:?}");
        let error = decode_frame::<UiClientMessage>(&frame).unwrap_err();
        assert!(matches!(error, FrameError::InvalidJson(_)), "{error:?}");

        let valid_json_wrong_shape = b"{\"Unknown\":1}";
        let mut frame = (valid_json_wrong_shape.len() as u32).to_le_bytes().to_vec();
        frame.extend_from_slice(valid_json_wrong_shape);
        let error = decode_frame::<UiClientMessage>(&frame).unwrap_err();
        assert!(matches!(error, FrameError::InvalidJson(_)), "{error:?}");
    }

    #[test]
    fn panel_tab_args_roundtrip() {
        for (arg, tab) in [
            ("painel", PanelTab::Panel),
            ("clima", PanelTab::Climate),
            ("sistema", PanelTab::System),
        ] {
            assert_eq!(PanelTab::from_arg(arg), Some(tab));
            assert_eq!(tab.as_arg(), arg);
            assert_eq!(PanelTab::from_arg(tab.as_arg()), Some(tab));
        }
        assert_eq!(PanelTab::from_arg(""), None);
        assert_eq!(PanelTab::from_arg("Painel"), None);
        assert_eq!(PanelTab::from_arg("panel"), None);

        let encoded = serde_json::to_string(&PanelTab::Climate).unwrap();
        assert_eq!(encoded, "\"climate\"");
        let decoded: PanelTab = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, PanelTab::Climate);
    }

    #[test]
    fn panel_tab_args_and_initial_tab_resolution() {
        assert_eq!(
            parse_panel_tab_args(["--tab", "clima"]),
            Some(PanelTab::Climate)
        );
        assert_eq!(
            parse_panel_tab_args(["--tab=painel"]),
            Some(PanelTab::Panel)
        );
        assert_eq!(parse_panel_tab_args(["--other", "x"]), None);
        assert_eq!(parse_panel_tab_args(["--tab", "invalida"]), None);
        assert_eq!(
            parse_panel_tab_args(["--tab", "sistema", "--tab", "painel"]),
            Some(PanelTab::System)
        );
        assert_eq!(parse_panel_tab_args(Vec::<String>::new()), None);

        assert_eq!(PanelTab::resolve_initial(None, true), PanelTab::Climate);
        assert_eq!(PanelTab::resolve_initial(None, false), PanelTab::Panel);
        assert_eq!(
            PanelTab::resolve_initial(Some(PanelTab::Panel), true),
            PanelTab::Panel
        );
        assert_eq!(
            PanelTab::resolve_initial(Some(PanelTab::System), false),
            PanelTab::System
        );
    }

    #[test]
    fn full_protocol_roundtrips_every_client_and_server_message() {
        use crate::config::{
            CpuIconChoice, FallbackIconMode, GpuIconChoice, RefreshKind, Theme, TrayMode,
            WeatherIconChoice,
        };
        use crate::domain::IndicatorKind;

        let place = sample_place_for_tests();
        let commands = vec![
            UiCommand::SetMonitor {
                monitor: crate::config::MonitorChoice::Specific {
                    device: "\\\\.\\DISPLAY2".to_string(),
                },
            },
            UiCommand::SetIndicatorVisible {
                kind: IndicatorKind::Gpu,
                visible: false,
            },
            UiCommand::MoveIndicator {
                kind: IndicatorKind::Cpu,
                delta: -1,
            },
            UiCommand::SetRefresh {
                kind: RefreshKind::Sensors,
                value: 2,
            },
            UiCommand::SetRefresh {
                kind: RefreshKind::Weather,
                value: 60,
            },
            UiCommand::SetTheme { theme: Theme::Dark },
            UiCommand::SetGpuIcon {
                icon: GpuIconChoice::Fan,
            },
            UiCommand::SetCpuIcon {
                icon: CpuIconChoice::Circuit,
            },
            UiCommand::SetWeatherIcon {
                mode: WeatherIconChoice::None,
            },
            UiCommand::SetTrayMode {
                mode: TrayMode::TrayOnly,
            },
            UiCommand::SetFallbackIconMode {
                mode: FallbackIconMode::Single,
            },
            UiCommand::SetStartup { enabled: true },
            UiCommand::UseIpLocation,
            UiCommand::SetManualLocation {
                place: place.clone(),
            },
            UiCommand::ClearLocation,
            UiCommand::SearchPlaces {
                query: "São Paulo".to_string(),
            },
            UiCommand::RefreshNow { kind: None },
            UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
            UiCommand::OpenExternal {
                url: "https://open-meteo.com/".to_string(),
            },
            UiCommand::OpenLogs,
            UiCommand::ActivateCpuHelper,
            UiCommand::RemoveCpuHelper,
        ];
        for command in commands {
            let client_message = UiClientMessage::Command {
                id: 42,
                command: command.clone(),
            };
            let encoded = encode_frame(&client_message).unwrap();
            let decoded: UiClientMessage = decode_frame(&encoded).unwrap();
            assert_eq!(decoded, client_message, "comando {command:?}");

            let result_ok = UiServerMessage::CommandResult {
                id: 42,
                result: Ok(UiValue::Refreshed {
                    sensors_updated: true,
                    weather_updated: false,
                    weather_retry_after_secs: Some(120),
                }),
            };
            let encoded = encode_frame(&result_ok).unwrap();
            assert_eq!(
                decode_frame::<UiServerMessage>(&encoded).unwrap(),
                result_ok
            );
        }

        let hello = UiClientMessage::Hello(UiHello {
            protocol_version: UI_PROTOCOL_VERSION,
            pid: 99,
            tab: Some(PanelTab::System),
        });
        let encoded = encode_frame(&hello).unwrap();
        assert_eq!(decode_frame::<UiClientMessage>(&encoded).unwrap(), hello);

        let snapshot = sample_snapshot_for_tests();
        assert!(snapshot.startup_effective);
        let snapshot_json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(snapshot_json["startup_effective"], serde_json::json!(true));
        assert_eq!(snapshot_json["monitors"], serde_json::json!([]));

        let monitors = vec![
            crate::domain::MonitorInfo {
                device: "\\\\.\\DISPLAY1".to_string(),
                label: "Monitor 1 · 1920×1080 (principal)".to_string(),
                primary: true,
                has_taskbar: true,
            },
            crate::domain::MonitorInfo {
                device: "\\\\.\\DISPLAY2".to_string(),
                label: "Monitor 2 · 2560×1440".to_string(),
                primary: false,
                has_taskbar: true,
            },
        ];
        let mut with_monitors = snapshot.clone();
        with_monitors.monitors = monitors.clone();
        let encoded = encode_frame(&with_monitors).unwrap();
        let decoded: AppSnapshot = decode_frame(&encoded).unwrap();
        assert_eq!(decoded.monitors, monitors);

        let mut legacy_json = serde_json::to_value(&snapshot).unwrap();
        legacy_json
            .as_object_mut()
            .unwrap()
            .remove("monitors")
            .expect("snapshot de teste tem monitors");
        let legacy: AppSnapshot = serde_json::from_value(legacy_json).unwrap();
        assert!(legacy.monitors.is_empty());
        let server_messages = vec![
            UiServerMessage::Welcome {
                protocol_version: UI_PROTOCOL_VERSION,
                snapshot: snapshot.clone(),
            },
            UiServerMessage::Snapshot(snapshot),
            UiServerMessage::CommandResult {
                id: 1,
                result: Ok(UiValue::None),
            },
            UiServerMessage::CommandResult {
                id: 2,
                result: Ok(UiValue::Places(vec![place])),
            },
            UiServerMessage::CommandResult {
                id: 3,
                result: Ok(UiValue::Refreshed {
                    sensors_updated: false,
                    weather_updated: true,
                    weather_retry_after_secs: None,
                }),
            },
            UiServerMessage::CommandResult {
                id: 4,
                result: Err(UiError {
                    code: UiErrorCode::NoLocation,
                    message: "sem localização".to_string(),
                    retry_after_secs: None,
                }),
            },
            UiServerMessage::CommandResult {
                id: 5,
                result: Err(UiError {
                    code: UiErrorCode::Busy,
                    message: "fila cheia".to_string(),
                    retry_after_secs: Some(5),
                }),
            },
            UiServerMessage::ProtocolMismatch { supported: 1 },
            UiServerMessage::Focus,
            UiServerMessage::Shutdown,
        ];
        for message in server_messages {
            let encoded = encode_frame(&message).unwrap();
            let decoded: UiServerMessage = decode_frame(&encoded).unwrap();
            assert_eq!(decoded, message, "mensagem {message:?}");
        }
    }

    #[test]
    fn ui_command_uses_type_tag_in_snake_case() {
        use crate::config::{RefreshKind, Theme};
        use crate::domain::IndicatorKind;

        let value = serde_json::to_value(UiCommand::SetIndicatorVisible {
            kind: IndicatorKind::Cpu,
            visible: true,
        })
        .unwrap();
        assert_eq!(value["type"], "set_indicator_visible");
        assert_eq!(value["kind"], "cpu");
        assert_eq!(value["visible"], true);

        let value = serde_json::to_value(UiCommand::MoveIndicator {
            kind: IndicatorKind::Weather,
            delta: -1,
        })
        .unwrap();
        assert_eq!(value["type"], "move_indicator");
        assert_eq!(value["kind"], "weather");
        assert_eq!(value["delta"], -1);

        let value = serde_json::to_value(UiCommand::SetRefresh {
            kind: RefreshKind::Weather,
            value: 60,
        })
        .unwrap();
        assert_eq!(value["type"], "set_refresh");

        let value = serde_json::to_value(UiCommand::SetTheme { theme: Theme::Dark }).unwrap();
        assert_eq!(value["type"], "set_theme");

        let value = serde_json::to_value(UiCommand::SearchPlaces {
            query: "São".to_string(),
        })
        .unwrap();
        assert_eq!(value["type"], "search_places");
        assert_eq!(value["query"], "São");

        let value = serde_json::to_value(UiCommand::RefreshNow { kind: None }).unwrap();
        assert_eq!(value["type"], "refresh_now");
        assert_eq!(value["kind"], serde_json::Value::Null);

        let value = serde_json::to_value(UiCommand::UseIpLocation).unwrap();
        assert_eq!(value["type"], "use_ip_location");
    }

    #[test]
    fn ui_error_code_roundtrips_snake_case() {
        let cases = [
            (UiErrorCode::InvalidInput, "invalid_input"),
            (UiErrorCode::SaveFailed, "save_failed"),
            (UiErrorCode::NoLocation, "no_location"),
            (UiErrorCode::NotReady, "not_ready"),
            (UiErrorCode::Busy, "busy"),
            (UiErrorCode::UnsupportedUrl, "unsupported_url"),
            (UiErrorCode::Internal, "internal"),
            (UiErrorCode::Protocol, "protocol"),
        ];
        for (code, text) in cases {
            let json = serde_json::to_string(&code).unwrap();
            assert_eq!(json, format!("\"{text}\""));
            let back: UiErrorCode = serde_json::from_str(&json).unwrap();
            assert_eq!(back, code);
        }
    }

    #[test]
    fn snapshot_auxiliary_types_roundtrip() {
        use crate::weather::Freshness;

        let helpers = [
            HelperStatus::NotInstalled,
            HelperStatus::Installing,
            HelperStatus::Active {
                temp_c: 52.5,
                at_unix_ms: 123,
            },
            HelperStatus::Removing,
            HelperStatus::DriverMissing,
            HelperStatus::UnsupportedCpu,
            HelperStatus::Error {
                code: 5,
                message: "falhou".to_string(),
            },
            HelperStatus::Cancelled,
        ];
        for helper in helpers {
            let json = serde_json::to_string(&helper).unwrap();
            let back: HelperStatus = serde_json::from_str(&json).unwrap();
            assert_eq!(back, helper);
        }

        let saves = [
            SaveStatus::Idle,
            SaveStatus::Saved { at_unix_ms: 99 },
            SaveStatus::Failed {
                message: "disco cheio".to_string(),
            },
        ];
        for status in saves {
            let json = serde_json::to_string(&status).unwrap();
            let back: SaveStatus = serde_json::from_str(&json).unwrap();
            assert_eq!(back, status);
        }

        let loads = [
            ConfigLoadStatus::Normal,
            ConfigLoadStatus::FromBackup,
            ConfigLoadStatus::DefaultsAfterCorruption {
                quarantined_path: "C:\\dados\\config.corrompido-1.json".to_string(),
            },
            ConfigLoadStatus::FutureVersion,
        ];
        for status in loads {
            let json = serde_json::to_string(&status).unwrap();
            let back: ConfigLoadStatus = serde_json::from_str(&json).unwrap();
            assert_eq!(back, status);
        }

        let fresh = serde_json::to_string(&Freshness::VeryOld).unwrap();
        assert_eq!(fresh, "\"very_old\"");
    }

    #[test]
    fn validate_hello_checks_version_then_pid() {
        let hello = |version, pid| {
            UiClientMessage::Hello(UiHello {
                protocol_version: version,
                pid,
                tab: None,
            })
        };
        assert!(matches!(
            validate_hello(hello(UI_PROTOCOL_VERSION, 77), 77),
            HelloValidation::Valid(UiHello { pid: 77, .. })
        ));
        assert_eq!(
            validate_hello(hello(UI_PROTOCOL_VERSION + 1, 77), 77),
            HelloValidation::ProtocolMismatch {
                received: UI_PROTOCOL_VERSION + 1
            }
        );
        assert_eq!(
            validate_hello(hello(UI_PROTOCOL_VERSION, 78), 77),
            HelloValidation::WrongPid {
                received: 78,
                expected: 77
            }
        );
        let command = UiClientMessage::Command {
            id: 1,
            command: UiCommand::OpenLogs,
        };
        assert_eq!(validate_hello(command, 77), HelloValidation::NotHello);
    }
}
