//! Cliente HTTP síncrono sobre WinHTTP.
//!
//! - Só `http://` e `https://`; redirecionamentos são desabilitados
//!   (`WINHTTP_OPTION_REDIRECT_POLICY_NEVER`), então uma resposta 3xx é devolvida
//!   como está e nunca reenvia a URL (com coordenadas) a outro host.
//! - Corpo limitado a 512 KiB ([`MAX_BODY_BYTES`]); acima disso a leitura para
//!   com [`HttpError::TooLarge`].
//! - Nenhuma URL (que pode conter coordenadas), cabeçalho ou corpo é logado.
//! - Timeouts: resolução/conexão usam `connect_timeout`; envio, recebimento e
//!   o prazo total da requisição usam `total_timeout`. O prazo total é
//!   aplicado no chamador com `recv_timeout`: a chamada WinHTTP bloqueante roda
//!   em uma thread curta e auxiliar (sem runtime assíncrono), porque os
//!   timeouts síncronos do WinHTTP podem disparar tarde em servidores mudos.

use std::fmt;
use std::time::Duration;

/// Tamanho máximo aceito para o corpo de uma resposta (512 KiB).
pub const MAX_BODY_BYTES: usize = 512 * 1024;

/// Timeout padrão de conexão: 3 s.
pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Timeout padrão total de uma requisição: 8 s.
pub const DEFAULT_TOTAL_TIMEOUT: Duration = Duration::from_secs(8);

/// Resposta HTTP bruta. Cabeçalhos preservam a ordem e o nome originais.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Falhas de transporte HTTP. Status >= 400 não é erro: vem em [`HttpResponse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    Timeout,
    Network(String),
    Tls(String),
    TooLarge,
    Protocol(String),
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => write!(f, "tempo esgotado na requisição HTTP"),
            Self::Network(detail) => write!(f, "falha de rede: {detail}"),
            Self::Tls(detail) => write!(f, "falha de TLS: {detail}"),
            Self::TooLarge => write!(
                f,
                "resposta HTTP acima do limite de {} KiB",
                MAX_BODY_BYTES / 1024
            ),
            Self::Protocol(detail) => write!(f, "erro de protocolo HTTP: {detail}"),
        }
    }
}

impl std::error::Error for HttpError {}

/// Cliente HTTP síncrono e seguro para compartilhamento entre threads.
pub trait HttpClient: Send + Sync {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, HttpError>;
}

#[cfg(windows)]
mod winhttp {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::Networking::WinHttp::{
        ERROR_WINHTTP_HEADER_NOT_FOUND, ERROR_WINHTTP_INVALID_URL,
        ERROR_WINHTTP_SECURE_CERT_CN_INVALID, ERROR_WINHTTP_SECURE_CERT_DATE_INVALID,
        ERROR_WINHTTP_SECURE_CERT_REV_FAILED, ERROR_WINHTTP_SECURE_CERT_REVOKED,
        ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE, ERROR_WINHTTP_SECURE_CHANNEL_ERROR,
        ERROR_WINHTTP_SECURE_FAILURE, ERROR_WINHTTP_SECURE_FAILURE_PROXY,
        ERROR_WINHTTP_SECURE_INVALID_CA, ERROR_WINHTTP_SECURE_INVALID_CERT, ERROR_WINHTTP_TIMEOUT,
        ERROR_WINHTTP_UNRECOGNIZED_SCHEME, INTERNET_DEFAULT_HTTP_PORT, INTERNET_DEFAULT_HTTPS_PORT,
        WINHTTP_ACCESS_TYPE, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
        WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
        WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, WINHTTP_OPTION_RECEIVE_TIMEOUT,
        WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_RAW_HEADERS_CRLF, WINHTTP_QUERY_STATUS_CODE,
        WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    };
    use windows::core::PCWSTR;

    use super::{
        DEFAULT_CONNECT_TIMEOUT, DEFAULT_TOTAL_TIMEOUT, HttpClient, HttpError, HttpResponse,
        MAX_BODY_BYTES,
    };

    const AGENT: &str = "MonitorDeBarra/0.1 (Windows)";

    /// Cliente WinHTTP síncrono com timeouts fixos por instância.
    #[derive(Debug, Clone)]
    pub struct WinHttpClient {
        connect_timeout: Duration,
        total_timeout: Duration,
    }

    impl WinHttpClient {
        pub fn new(connect_timeout: Duration, total_timeout: Duration) -> Self {
            Self {
                connect_timeout,
                total_timeout,
            }
        }
    }

    impl Default for WinHttpClient {
        fn default() -> Self {
            Self::new(DEFAULT_CONNECT_TIMEOUT, DEFAULT_TOTAL_TIMEOUT)
        }
    }

    struct OwnedHandle(*mut c_void);

    impl OwnedHandle {
        fn new(handle: *mut c_void) -> Option<Self> {
            (!handle.is_null()).then_some(Self(handle))
        }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn millis(duration: Duration) -> i32 {
        duration.as_millis().clamp(1, i32::MAX as u128) as i32
    }

    fn winhttp_error(code: u32, context: &str) -> HttpError {
        match code {
            ERROR_WINHTTP_TIMEOUT => HttpError::Timeout,
            ERROR_WINHTTP_SECURE_CERT_CN_INVALID
            | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID
            | ERROR_WINHTTP_SECURE_CERT_REVOKED
            | ERROR_WINHTTP_SECURE_CERT_REV_FAILED
            | ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE
            | ERROR_WINHTTP_SECURE_CHANNEL_ERROR
            | ERROR_WINHTTP_SECURE_FAILURE
            | ERROR_WINHTTP_SECURE_FAILURE_PROXY
            | ERROR_WINHTTP_SECURE_INVALID_CA
            | ERROR_WINHTTP_SECURE_INVALID_CERT => {
                HttpError::Tls(format!("falha de TLS ({context}, código WinHTTP {code})"))
            }
            ERROR_WINHTTP_INVALID_URL
            | ERROR_WINHTTP_UNRECOGNIZED_SCHEME
            | ERROR_WINHTTP_HEADER_NOT_FOUND => HttpError::Protocol(format!(
                "erro de protocolo ({context}, código WinHTTP {code})"
            )),
            _ => HttpError::Network(format!("falha de rede ({context}, código WinHTTP {code})")),
        }
    }

    fn last_error(context: &str) -> HttpError {
        let code = unsafe { GetLastError().0 };
        winhttp_error(code, context)
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ParsedUrl {
        secure: bool,
        host: String,
        port: u16,
        path: String,
    }

    fn parse_port(text: &str) -> Result<u16, HttpError> {
        text.parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| HttpError::Protocol("porta inválida na URL".into()))
    }

    fn parse_url(url: &str) -> Result<ParsedUrl, HttpError> {
        if url
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        {
            return Err(HttpError::Protocol(
                "URL contém espaços ou caracteres de controle".into(),
            ));
        }
        let (scheme, rest) = url
            .split_once("://")
            .ok_or_else(|| HttpError::Protocol("URL sem esquema".into()))?;
        let secure = if scheme.eq_ignore_ascii_case("https") {
            true
        } else if scheme.eq_ignore_ascii_case("http") {
            false
        } else {
            return Err(HttpError::Protocol("esquema de URL não suportado".into()));
        };
        let rest = rest.split('#').next().unwrap_or(rest);
        let (authority, path) = match rest.find(['/', '?']) {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        if authority.is_empty() {
            return Err(HttpError::Protocol("URL sem host".into()));
        }
        if authority.contains('@') {
            return Err(HttpError::Protocol(
                "URL com credenciais não é suportada".into(),
            ));
        }
        let default_port = if secure {
            INTERNET_DEFAULT_HTTPS_PORT
        } else {
            INTERNET_DEFAULT_HTTP_PORT
        };
        let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
            let (host, suffix) = after_bracket
                .split_once(']')
                .ok_or_else(|| HttpError::Protocol("IPv6 inválido na URL".into()))?;
            let port = match suffix {
                "" => default_port,
                _ => {
                    let port_text = suffix
                        .strip_prefix(':')
                        .ok_or_else(|| HttpError::Protocol("porta inválida na URL".into()))?;
                    parse_port(port_text)?
                }
            };
            (host.to_string(), port)
        } else if let Some((host, port_text)) = authority.rsplit_once(':') {
            (host.to_string(), parse_port(port_text)?)
        } else {
            (authority.to_string(), default_port)
        };
        if host.is_empty() {
            return Err(HttpError::Protocol("URL sem host".into()));
        }
        let path = if path.starts_with('?') {
            format!("/{path}")
        } else {
            path.to_string()
        };
        Ok(ParsedUrl {
            secure,
            host,
            port,
            path,
        })
    }

    fn is_loopback(host: &str) -> bool {
        host.eq_ignore_ascii_case("localhost")
            || host == "::1"
            || host
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|address| address.is_loopback())
    }

    fn open_session(agent: &[u16], loopback: bool) -> Result<OwnedHandle, HttpError> {
        // Loopback nunca passa por proxy; hosts reais usam proxy automático do sistema.
        let preferred: WINHTTP_ACCESS_TYPE = if loopback {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        };
        let mut handle = unsafe {
            WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                preferred,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
        if handle.is_null() {
            handle = unsafe {
                WinHttpOpen(
                    PCWSTR(agent.as_ptr()),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    0,
                )
            };
        }
        OwnedHandle::new(handle).ok_or_else(|| last_error("conexão"))
    }

    fn build_headers(extra: &[(&str, &str)]) -> Result<Vec<u16>, HttpError> {
        let mut text = String::from(
            "User-Agent: MonitorDeBarra/0.1 (Windows)\r\nAccept: application/json\r\n",
        );
        for (name, value) in extra {
            let invalid_name = name.is_empty()
                || name.contains(':')
                || name.chars().any(|character| character.is_control());
            let invalid_value = value.chars().any(|character| character.is_control());
            if invalid_name || invalid_value {
                return Err(HttpError::Protocol("cabeçalho HTTP inválido".into()));
            }
            text.push_str(name);
            text.push_str(": ");
            text.push_str(value);
            text.push_str("\r\n");
        }
        Ok(text.encode_utf16().collect())
    }

    fn set_timeout_option(
        handle: *mut c_void,
        option: u32,
        value_ms: i32,
    ) -> Result<(), HttpError> {
        let value = (value_ms.max(1) as u32).to_ne_bytes();
        unsafe { WinHttpSetOption(Some(handle as *const c_void), option, Some(&value)) }
            .map_err(|_| last_error("timeouts"))
    }

    fn update_receive_timeout(
        request: *mut c_void,
        connect_timeout: Duration,
        deadline: &Instant,
    ) -> Result<(), HttpError> {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|remaining| !remaining.is_zero())
            .ok_or(HttpError::Timeout)?;
        let connect_ms = millis(connect_timeout);
        let receive_ms = millis(remaining);
        unsafe { WinHttpSetTimeouts(request, connect_ms, connect_ms, receive_ms, receive_ms) }
            .map_err(|_| last_error("timeouts"))?;
        // O timeout de cabeçalhos tem opção própria (padrão 90 s) e, sem ela,
        // WinHttpReceiveResponse ignora o dwReceiveTimeout durante a espera.
        set_timeout_option(request, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, receive_ms)?;
        set_timeout_option(request, WINHTTP_OPTION_RECEIVE_TIMEOUT, receive_ms)
    }

    fn query_status(request: *mut c_void) -> Result<u16, HttpError> {
        let mut status: u32 = 0;
        let mut length = size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status as *mut u32).cast()),
                &mut length,
                ptr::null_mut(),
            )
        }
        .map_err(|_| last_error("status"))?;
        u16::try_from(status).map_err(|_| HttpError::Protocol("status HTTP inválido".into()))
    }

    fn query_headers(request: *mut c_void) -> Result<Vec<(String, String)>, HttpError> {
        let mut length: u32 = 0;
        let _ = unsafe {
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_RAW_HEADERS_CRLF,
                PCWSTR::null(),
                None,
                &mut length,
                ptr::null_mut(),
            )
        };
        if length == 0 {
            return Ok(Vec::new());
        }
        let capacity = (length as usize).div_ceil(2) + 1;
        let mut buffer = vec![0u16; capacity];
        unsafe {
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_RAW_HEADERS_CRLF,
                PCWSTR::null(),
                Some(buffer.as_mut_ptr().cast()),
                &mut length,
                ptr::null_mut(),
            )
        }
        .map_err(|_| last_error("cabeçalhos da resposta"))?;
        let used = buffer
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..used]);
        let mut headers = Vec::new();
        for line in text.split("\r\n").skip(1) {
            if line.is_empty() {
                continue;
            }
            if let Some((name, value)) = line.split_once(':') {
                let name = name.trim();
                if !name.is_empty() {
                    headers.push((name.to_string(), value.trim().to_string()));
                }
            }
        }
        Ok(headers)
    }

    fn content_length(headers: &[(String, String)]) -> Option<usize> {
        headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
    }

    fn read_body(
        request: *mut c_void,
        headers: &[(String, String)],
        connect_timeout: Duration,
        deadline: &Instant,
    ) -> Result<Vec<u8>, HttpError> {
        if content_length(headers).is_some_and(|length| length > MAX_BODY_BYTES) {
            return Err(HttpError::TooLarge);
        }
        let mut body = Vec::new();
        loop {
            update_receive_timeout(request, connect_timeout, deadline)?;
            let mut available: u32 = 0;
            unsafe { WinHttpQueryDataAvailable(request, &mut available) }
                .map_err(|_| last_error("leitura"))?;
            if available == 0 {
                break;
            }
            if body.len().saturating_add(available as usize) > MAX_BODY_BYTES {
                return Err(HttpError::TooLarge);
            }
            update_receive_timeout(request, connect_timeout, deadline)?;
            let mut buffer = [0u8; 16 * 1024];
            let mut read: u32 = 0;
            unsafe {
                WinHttpReadData(
                    request,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut read,
                )
            }
            .map_err(|_| last_error("leitura"))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buffer[..read as usize]);
            if body.len() > MAX_BODY_BYTES {
                return Err(HttpError::TooLarge);
            }
        }
        Ok(body)
    }

    fn execute_request(
        parsed: ParsedUrl,
        header_text: Vec<u16>,
        connect_timeout: Duration,
        total_timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let agent = wide(AGENT);
        let deadline = Instant::now() + total_timeout;

        let session = open_session(&agent, is_loopback(&parsed.host))?;
        let connect_ms = millis(connect_timeout);
        let total_ms = millis(total_timeout);
        unsafe { WinHttpSetTimeouts(session.0, connect_ms, connect_ms, total_ms, total_ms) }
            .map_err(|_| last_error("timeouts"))?;

        let host_wide = wide(&parsed.host);
        let connect =
            unsafe { WinHttpConnect(session.0, PCWSTR(host_wide.as_ptr()), parsed.port, 0) };
        let connect = OwnedHandle::new(connect).ok_or_else(|| last_error("conexão"))?;

        let verb = wide("GET");
        let path = wide(&parsed.path);
        let flags = if parsed.secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = unsafe {
            WinHttpOpenRequest(
                connect.0,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                ptr::null(),
                flags,
            )
        };
        let request = OwnedHandle::new(request).ok_or_else(|| last_error("requisição"))?;

        // NUNCA seguir redirecionamento: a URL do clima contém coordenadas e não pode
        // ser reenviada nem para outro host HTTPS fora da allowlist. Os endpoints usados
        // (Open-Meteo, ipwho.is, ipdata.free, freeipapi.com) respondem 200 direto.
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
        unsafe {
            WinHttpSetOption(
                Some(request.0 as *const c_void),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&policy),
            )
        }
        .map_err(|_| last_error("política de redirecionamento"))?;

        let add_flags = WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE;
        unsafe { WinHttpAddRequestHeaders(request.0, &header_text, add_flags) }
            .map_err(|_| last_error("cabeçalhos"))?;

        update_receive_timeout(request.0, connect_timeout, &deadline)?;
        unsafe { WinHttpSendRequest(request.0, None, None, 0, 0, 0) }
            .map_err(|_| last_error("envio"))?;
        update_receive_timeout(request.0, connect_timeout, &deadline)?;
        unsafe { WinHttpReceiveResponse(request.0, ptr::null_mut()) }
            .map_err(|_| last_error("resposta"))?;

        let status = query_status(request.0)?;
        let response_headers = query_headers(request.0)?;
        let body = read_body(request.0, &response_headers, connect_timeout, &deadline)?;
        Ok(HttpResponse {
            status,
            headers: response_headers,
            body,
        })
    }

    impl HttpClient for WinHttpClient {
        fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, HttpError> {
            let parsed = parse_url(url)?;
            let header_text = build_headers(headers)?;
            let connect_timeout = self.connect_timeout;
            let total_timeout = self.total_timeout;
            let (sender, receiver) = mpsc::sync_channel(1);
            std::thread::Builder::new()
                .name("monitor-http".into())
                .spawn(move || {
                    let outcome =
                        execute_request(parsed, header_text, connect_timeout, total_timeout);
                    let _ = sender.send(outcome);
                })
                .map_err(|error| {
                    HttpError::Network(format!("não foi possível iniciar a requisição: {error}"))
                })?;
            match receiver.recv_timeout(total_timeout) {
                Ok(outcome) => outcome,
                Err(mpsc::RecvTimeoutError::Timeout) => Err(HttpError::Timeout),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    Err(HttpError::Network("requisição HTTP interrompida".into()))
                }
            }
        }
    }
}

#[cfg(windows)]
pub use winhttp::WinHttpClient;

#[cfg(not(windows))]
#[derive(Debug, Clone)]
pub struct WinHttpClient {
    connect_timeout: Duration,
    total_timeout: Duration,
}

#[cfg(not(windows))]
impl WinHttpClient {
    pub fn new(connect_timeout: Duration, total_timeout: Duration) -> Self {
        Self {
            connect_timeout,
            total_timeout,
        }
    }
}

#[cfg(not(windows))]
impl HttpClient for WinHttpClient {
    fn get(&self, _url: &str, _headers: &[(&str, &str)]) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Network(
            "WinHTTP está disponível apenas no Windows".into(),
        ))
    }
}
