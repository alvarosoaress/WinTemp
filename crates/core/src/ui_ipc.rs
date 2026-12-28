//! Protocolo do painel: tipos das mensagens e enquadramento JSON com prefixo de tamanho.
//!
//! Cada quadro é um inteiro `u32` little-endian com o tamanho do corpo JSON UTF-8,
//! seguido do corpo. O corpo não pode passar de [`MAX_FRAME_BYTES`].

use std::fmt;
use std::io::{Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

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
}

/// Primeira mensagem do painel: versão do protocolo, PID do processo do painel e aba inicial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiHello {
    pub protocol_version: u32,
    pub pid: u32,
    #[serde(default)]
    pub tab: Option<PanelTab>,
}

/// Resposta afirmativa do coordenador ao `Hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiWelcome {
    pub protocol_version: u32,
}

/// Mensagens enviadas pelo painel ao coordenador.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiClientMessage {
    Hello(UiHello),
}

/// Mensagens enviadas pelo coordenador ao painel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiServerMessage {
    Welcome(UiWelcome),
    ProtocolMismatch { supported: u32 },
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
            UiServerMessage::Welcome(UiWelcome {
                protocol_version: UI_PROTOCOL_VERSION,
            }),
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
}
