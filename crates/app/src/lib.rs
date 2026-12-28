//! Processo principal do Monitor de Barra: shell Win32 nativo, bandeja, instância única e
//! controle do processo do painel.

pub mod backend;
pub mod control;
pub mod platform;
pub mod render;
pub mod setup_cpu;
pub mod state;
pub mod tray;
pub mod workers;

use std::fmt;
use std::path::PathBuf;

use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::core::PCWSTR;

use crate::platform::panel::PanelError;
use crate::platform::single_instance::SecondaryHandled;

/// Erros que impedem o processo principal de iniciar.
#[derive(Debug)]
pub enum AppError {
    Windows(windows::core::Error),
    Io(std::io::Error),
    Panel(PanelError),
    Message(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Windows(error) => write!(f, "erro do Windows: {error}"),
            Self::Io(error) => write!(f, "erro de E/S: {error}"),
            Self::Panel(error) => write!(f, "erro no painel: {error}"),
            Self::Message(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for AppError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Windows(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::Panel(error) => Some(error),
            Self::Message(_) => None,
        }
    }
}

impl From<windows::core::Error> for AppError {
    fn from(error: windows::core::Error) -> Self {
        Self::Windows(error)
    }
}

impl From<std::io::Error> for AppError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<PanelError> for AppError {
    fn from(error: PanelError) -> Self {
        Self::Panel(error)
    }
}

/// Pasta de dados do app (`%LOCALAPPDATA%\MonitorDeBarra`).
///
/// `MONITOR_DE_BARRA_CONFIG_DIR` sobrescreve a pasta (usado em testes e no modo fake).
pub fn config_dir() -> PathBuf {
    if let Some(value) = std::env::var_os("MONITOR_DE_BARRA_CONFIG_DIR")
        && !value.is_empty()
    {
        return PathBuf::from(value);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("MonitorDeBarra")
}

/// `MONITOR_DE_BARRA_FAKE=1` liga os provedores falsos (GPU 45 °C, CPU 52 °C, clima 28 °C).
pub fn is_fake_mode() -> bool {
    matches!(std::env::var("MONITOR_DE_BARRA_FAKE").as_deref(), Ok("1"))
}

/// Registra uma linha no depurador (DebugView, saída de depuração do Visual Studio).
pub fn debug_log(message: &str) {
    let wide: Vec<u16> = message.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        OutputDebugStringW(PCWSTR(wide.as_ptr()));
    }
}

/// Ponto de entrada do processo principal.
///
/// Sem argumentos, inicia em segundo plano e abre o painel. `--hidden` e `--autostart`
/// iniciam sem painel. Uma segunda instância avisa a primeira para abrir o painel e sai.
pub fn run() -> Result<(), AppError> {
    let silent = std::env::args()
        .skip(1)
        .any(|arg| arg == "--hidden" || arg == "--autostart");

    let _primary = match platform::single_instance::ensure_primary(silent) {
        Ok(guard) => guard,
        Err(SecondaryHandled) => return Ok(()),
    };

    control::run(silent)
}
