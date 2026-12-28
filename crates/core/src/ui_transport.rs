//! Transporte do painel por named pipe do usuário atual.
//!
//! O servidor escuta em `\\.\pipe\MonitorDeBarra.Ui.v1.<SID>` com SDDL restrito a
//! `SYSTEM` e ao usuário atual, `PIPE_REJECT_REMOTE_CLIENTS`, uma instância por vez e
//! buffers de 64 KiB. Cada conexão usa I/O overlapped internamente para permitir
//! timeout de aceitação sem bloquear a thread para sempre.

#[cfg(windows)]
mod imp {
    use std::fmt;
    use std::io::{self, Read, Write};
    use std::marker::PhantomData;
    use std::mem::size_of;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use windows::Win32::Foundation::{
        CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_FILE_NOT_FOUND,
        ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_SEM_TIMEOUT, GENERIC_READ,
        GENERIC_WRITE, GetLastError, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows::Win32::Security::{
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
        FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
    };
    use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
    };
    use windows::core::{Error as WindowsError, PCWSTR, PWSTR};

    use crate::ui_ipc::{self, FrameError};

    const PIPE_PREFIX: &str = r"\\.\pipe\";
    const DEFAULT_PIPE_NAME: &str = "MonitorDeBarra.Ui.v1";
    const PIPE_BUFFER_BYTES: u32 = 64 * 1024;

    /// Falhas do transporte por named pipe.
    #[derive(Debug)]
    pub enum UiTransportError {
        Io(io::Error),
        Windows(WindowsError),
        Timeout,
        Protocol(String),
    }

    impl fmt::Display for UiTransportError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Io(error) => write!(f, "erro de E/S no pipe: {error}"),
                Self::Windows(error) => write!(f, "erro do Windows no pipe: {error}"),
                Self::Timeout => write!(f, "tempo esgotado no pipe"),
                Self::Protocol(message) => write!(f, "erro de protocolo do pipe: {message}"),
            }
        }
    }

    impl std::error::Error for UiTransportError {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            match self {
                Self::Io(error) => Some(error),
                Self::Windows(error) => Some(error),
                Self::Timeout | Self::Protocol(_) => None,
            }
        }
    }

    impl From<io::Error> for UiTransportError {
        fn from(error: io::Error) -> Self {
            Self::Io(error)
        }
    }

    impl From<WindowsError> for UiTransportError {
        fn from(error: WindowsError) -> Self {
            Self::Windows(error)
        }
    }

    /// HANDLE fechado no drop.
    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() && !self.0.0.is_null() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn pipe_full_path(name: &str) -> String {
        if name.starts_with(PIPE_PREFIX) {
            name.to_owned()
        } else {
            format!("{PIPE_PREFIX}{name}")
        }
    }

    /// Devolve o SID do usuário atual como string (`S-1-5-...`).
    fn current_user_sid_string() -> Result<String, UiTransportError> {
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            let token = OwnedHandle(token);

            let mut needed = 0u32;
            // A primeira chamada sempre falha com ERROR_INSUFFICIENT_BUFFER e informa o tamanho.
            let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut needed);
            if needed == 0 {
                return Err(WindowsError::from_thread().into());
            }
            // `TOKEN_USER` contém ponteiros (alinhamento 8 em x64): usa words de u64
            // em vez de `Vec<u8>` para o buffer ter alinhamento suficiente antes do cast.
            let words = (needed as usize).div_ceil(size_of::<u64>());
            let mut buffer = vec![0u64; words];
            GetTokenInformation(
                token.0,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                needed,
                &mut needed,
            )?;

            let user = &*(buffer.as_ptr() as *const TOKEN_USER);
            let mut sid_string = PWSTR::null();
            ConvertSidToStringSidW(user.User.Sid, &mut sid_string)?;
            let result = sid_string
                .to_string()
                .map_err(|error| UiTransportError::Protocol(error.to_string()));
            let _ = LocalFree(Some(HLOCAL(sid_string.0.cast())));
            result
        }
    }

    /// Nome padrão do pipe do painel para o usuário atual.
    pub fn default_pipe_name() -> Result<String, UiTransportError> {
        let sid = current_user_sid_string()?;
        Ok(format!("{PIPE_PREFIX}{DEFAULT_PIPE_NAME}.{sid}"))
    }

    struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

    impl SecurityDescriptor {
        fn from_sddl(sddl: &str) -> Result<Self, UiTransportError> {
            let wide = to_wide(sddl);
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    PCWSTR(wide.as_ptr()),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    None,
                )?;
            }
            Ok(Self(descriptor))
        }

        fn attributes(&self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.0.0,
                bInheritHandle: false.into(),
            }
        }
    }

    impl Drop for SecurityDescriptor {
        fn drop(&mut self) {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }

    fn win32_code(error: &WindowsError) -> u32 {
        (error.code().0 as u32) & 0xFFFF
    }

    /// Servidor de named pipe: cada `accept_timeout` cria uma instância nova e exclusiva.
    #[derive(Debug, Clone)]
    pub struct UiServer {
        name: Arc<str>,
        sddl: Option<Arc<str>>,
    }

    impl UiServer {
        /// Servidor no pipe padrão do usuário atual, com DACL restrita a `SYSTEM` e ao usuário.
        pub fn bind_default() -> Result<Self, UiTransportError> {
            let sid = current_user_sid_string()?;
            let name = format!(r"{PIPE_PREFIX}{DEFAULT_PIPE_NAME}.{sid}");
            let sddl = format!("D:P(A;;GA;;;SY)(A;;GA;;;{sid})");
            // Valida o SDDL já no bind para falhar cedo se algo estiver errado.
            let _ = SecurityDescriptor::from_sddl(&sddl)?;
            Ok(Self {
                name: Arc::from(name),
                sddl: Some(Arc::from(sddl)),
            })
        }

        /// Servidor em um nome específico. Usado em testes; aceita nome curto ou caminho completo.
        pub fn bind_named(name: &str) -> Result<Self, UiTransportError> {
            let full = pipe_full_path(name);
            if full.len() <= PIPE_PREFIX.len() {
                return Err(UiTransportError::Protocol("nome de pipe vazio".to_owned()));
            }
            Ok(Self {
                name: Arc::from(full),
                sddl: None,
            })
        }

        /// Nome completo do pipe em que o servidor escuta.
        pub fn name(&self) -> &str {
            &self.name
        }

        /// Espera uma conexão até `timeout`. Estourou o tempo, cancela a espera e devolve `Timeout`.
        pub fn accept_timeout(
            &self,
            timeout: Duration,
        ) -> Result<PipeConnection, UiTransportError> {
            let wide = to_wide(&self.name);
            let descriptor = match &self.sddl {
                Some(sddl) => Some(SecurityDescriptor::from_sddl(sddl)?),
                None => None,
            };
            let attributes = descriptor.as_ref().map(SecurityDescriptor::attributes);
            let open_mode =
                FILE_FLAG_FIRST_PIPE_INSTANCE.0 | FILE_FLAG_OVERLAPPED.0 | PIPE_ACCESS_DUPLEX.0;
            let pipe_mode = PIPE_TYPE_BYTE.0
                | PIPE_READMODE_BYTE.0
                | PIPE_WAIT.0
                | PIPE_REJECT_REMOTE_CLIENTS.0;

            let raw_handle = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide.as_ptr()),
                    windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(open_mode),
                    windows::Win32::System::Pipes::NAMED_PIPE_MODE(pipe_mode),
                    1,
                    PIPE_BUFFER_BYTES,
                    PIPE_BUFFER_BYTES,
                    0,
                    attributes.as_ref().map(|value| value as *const _),
                )
            };
            if raw_handle.is_invalid() {
                return Err(WindowsError::from_thread().into());
            }
            let pipe = OwnedHandle(raw_handle);

            let event = OwnedHandle(unsafe { CreateEventW(None, true, false, PCWSTR::null())? });
            let mut overlapped = OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            };

            let connect_result = unsafe { ConnectNamedPipe(pipe.0, Some(&mut overlapped)) };
            match connect_result {
                Ok(()) => return Ok(PipeConnection { handle: pipe }),
                Err(error) if win32_code(&error) == ERROR_PIPE_CONNECTED.0 => {
                    return Ok(PipeConnection { handle: pipe });
                }
                Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {}
                Err(error) => return Err(error.into()),
            }

            let timeout_ms = timeout.as_millis().min(u32::MAX as u128) as u32;
            let wait = unsafe { WaitForSingleObject(event.0, timeout_ms) };
            if wait == WAIT_OBJECT_0 {
                let mut transferred = 0u32;
                unsafe { GetOverlappedResult(pipe.0, &overlapped, &mut transferred, false)? };
                return Ok(PipeConnection { handle: pipe });
            }

            // Timeout ou falha: cancela a operação e espera ela terminar antes de fechar o handle.
            let _ = unsafe { CancelIoEx(pipe.0, Some(&overlapped)) };
            let mut transferred = 0u32;
            let _ = unsafe { GetOverlappedResult(pipe.0, &overlapped, &mut transferred, true) };
            if wait == WAIT_TIMEOUT {
                Err(UiTransportError::Timeout)
            } else {
                Err(WindowsError::from_thread().into())
            }
        }
    }

    /// Conexão de pipe já aceita (servidor) ou aberta (cliente).
    pub struct PipeConnection {
        handle: OwnedHandle,
    }

    // O handle é um objeto do kernel; leitura e escrita em threads separadas são suportadas pelo Windows.
    unsafe impl Send for PipeConnection {}

    impl PipeConnection {
        /// Duplica o handle em leitor e escritor independentes, um para cada thread.
        pub fn split(self) -> Result<(PipeReader, PipeWriter), UiTransportError> {
            let process = unsafe { GetCurrentProcess() };
            let mut read_handle = HANDLE::default();
            unsafe {
                DuplicateHandle(
                    process,
                    self.handle.0,
                    process,
                    &mut read_handle,
                    0,
                    false,
                    DUPLICATE_SAME_ACCESS,
                )?;
            }
            let read_handle = OwnedHandle(read_handle);
            let mut write_handle = HANDLE::default();
            unsafe {
                DuplicateHandle(
                    process,
                    self.handle.0,
                    process,
                    &mut write_handle,
                    0,
                    false,
                    DUPLICATE_SAME_ACCESS,
                )?;
            }
            Ok((
                PipeReader {
                    handle: read_handle,
                    _not_sync: PhantomData,
                },
                PipeWriter {
                    handle: OwnedHandle(write_handle),
                    _not_sync: PhantomData,
                },
            ))
        }
    }

    /// Lado de leitura de uma conexão de pipe.
    pub struct PipeReader {
        handle: OwnedHandle,
        _not_sync: PhantomData<*const ()>,
    }

    unsafe impl Send for PipeReader {}

    impl PipeReader {
        /// Lê um quadro JSON completo.
        pub fn read_frame<T: DeserializeOwned>(&mut self) -> Result<T, FrameError> {
            ui_ipc::read_frame(self)
        }
    }

    impl Read for PipeReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if buffer.is_empty() {
                return Ok(0);
            }
            unsafe { overlapped_rw(self.handle.0, buffer.as_mut_ptr(), buffer.len(), false) }
        }
    }

    /// Lado de escrita de uma conexão de pipe.
    pub struct PipeWriter {
        handle: OwnedHandle,
        _not_sync: PhantomData<*const ()>,
    }

    unsafe impl Send for PipeWriter {}

    impl PipeWriter {
        /// Escreve um quadro JSON completo.
        pub fn write_frame<T: Serialize>(&mut self, value: &T) -> Result<(), FrameError> {
            ui_ipc::write_frame(self, value)
        }
    }

    impl Write for PipeWriter {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            if buffer.is_empty() {
                return Ok(0);
            }
            unsafe {
                overlapped_rw(
                    self.handle.0,
                    buffer.as_ptr().cast_mut(),
                    buffer.len(),
                    true,
                )
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Executa ReadFile/WriteFile com OVERLAPPED e espera a conclusão, mesmo em handles síncronos.
    unsafe fn overlapped_rw(
        handle: HANDLE,
        buffer: *mut u8,
        len: usize,
        write: bool,
    ) -> io::Result<usize> {
        let event = OwnedHandle(
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(io::Error::from)?,
        );
        let mut overlapped = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };

        let result = if write {
            let bytes = unsafe { std::slice::from_raw_parts(buffer, len) };
            unsafe { WriteFile(handle, Some(bytes), None, Some(&mut overlapped)) }
        } else {
            let bytes = unsafe { std::slice::from_raw_parts_mut(buffer, len) };
            unsafe { ReadFile(handle, Some(bytes), None, Some(&mut overlapped)) }
        };

        let pending = match result {
            Ok(()) => false,
            Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => true,
            Err(error) => return Err(io::Error::from(error)),
        };
        if pending {
            let wait = unsafe { WaitForSingleObject(event.0, INFINITE) };
            if wait != WAIT_OBJECT_0 {
                let code = unsafe { GetLastError() };
                let _ = unsafe { CancelIoEx(handle, Some(&overlapped)) };
                let mut transferred = 0u32;
                let _ = unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, true) };
                return Err(io::Error::from_raw_os_error(code.0 as i32));
            }
        }

        let mut transferred = 0u32;
        unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, false) }
            .map_err(io::Error::from)?;
        Ok(transferred as usize)
    }

    /// Cliente do named pipe do painel.
    pub struct UiClient {
        connection: PipeConnection,
    }

    unsafe impl Send for UiClient {}

    impl UiClient {
        /// Conecta ao pipe `name` (nome curto ou caminho completo), tentando até `timeout`.
        pub fn connect(name: &str, timeout: Duration) -> Result<Self, UiTransportError> {
            let full = pipe_full_path(name);
            let wide = to_wide(&full);
            let deadline = Instant::now() + timeout;

            loop {
                let now = Instant::now();
                let remaining = deadline.saturating_duration_since(now);
                let wait_ms = remaining.as_millis().min(u32::MAX as u128) as u32;
                let available = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), wait_ms) };
                if !available.as_bool() {
                    let error = unsafe { GetLastError() };
                    let transient = error == ERROR_FILE_NOT_FOUND
                        || error == ERROR_PIPE_BUSY
                        || error == ERROR_SEM_TIMEOUT;
                    if !transient {
                        return Err(WindowsError::from(error).into());
                    }
                    if Instant::now() >= deadline {
                        return Err(UiTransportError::Timeout);
                    }
                    std::thread::sleep(Duration::from_millis(15));
                    continue;
                }

                let attributes = windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(
                    FILE_ATTRIBUTE_NORMAL.0 | FILE_FLAG_OVERLAPPED.0,
                );
                match unsafe {
                    CreateFileW(
                        PCWSTR(wide.as_ptr()),
                        GENERIC_READ.0 | GENERIC_WRITE.0,
                        FILE_SHARE_NONE,
                        None,
                        OPEN_EXISTING,
                        attributes,
                        None,
                    )
                } {
                    Ok(handle) => {
                        return Ok(Self {
                            connection: PipeConnection {
                                handle: OwnedHandle(handle),
                            },
                        });
                    }
                    Err(error)
                        if win32_code(&error) == ERROR_PIPE_BUSY.0
                            || win32_code(&error) == ERROR_FILE_NOT_FOUND.0 =>
                    {
                        if Instant::now() >= deadline {
                            return Err(UiTransportError::Timeout);
                        }
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }

        /// Separa a conexão em leitor e escritor para threads distintas.
        pub fn split(self) -> Result<(PipeReader, PipeWriter), UiTransportError> {
            self.connection.split()
        }
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(all(test, windows))]
mod tests {
    use std::process;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::ui_ipc::{
        AppSnapshot, HelloValidation, PanelTab, UI_PROTOCOL_VERSION, UiClientMessage, UiCommand,
        UiHello, UiServerMessage, UiValue, sample_snapshot_for_tests, validate_hello,
    };

    fn unique_name(label: &str) -> String {
        format!("MonitorDeBarra.Test.{}.{label}", process::id())
    }

    fn handshake_client(name: String) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            let client = UiClient::connect(&name, Duration::from_secs(3)).expect("connect");
            let (mut reader, mut writer) = client.split().expect("split client");
            writer
                .write_frame(&UiClientMessage::Hello(UiHello {
                    protocol_version: UI_PROTOCOL_VERSION,
                    pid: 1234,
                    tab: Some(PanelTab::Panel),
                }))
                .expect("write hello");
            let welcome: UiServerMessage = reader.read_frame().expect("read welcome");
            assert_eq!(
                welcome,
                UiServerMessage::Welcome {
                    protocol_version: UI_PROTOCOL_VERSION,
                    snapshot: sample_snapshot_for_tests(),
                }
            );
        })
    }

    fn serve_one_handshake(server: &UiServer, snapshot: AppSnapshot) {
        let conn = server
            .accept_timeout(Duration::from_secs(2))
            .expect("accept client");
        let (mut reader, mut writer) = conn.split().expect("split server");
        let hello: UiClientMessage = reader.read_frame().expect("read hello");
        match validate_hello(hello, 1234) {
            HelloValidation::Valid(hello) => {
                assert_eq!(hello.protocol_version, UI_PROTOCOL_VERSION);
                assert_eq!(hello.pid, 1234);
                assert_eq!(hello.tab, Some(PanelTab::Panel));
            }
            other => panic!("Hello válido esperado, veio {other:?}"),
        }
        writer
            .write_frame(&UiServerMessage::Welcome {
                protocol_version: UI_PROTOCOL_VERSION,
                snapshot,
            })
            .expect("write welcome");
    }

    #[test]
    fn server_accepts_client_hello_and_welcome() {
        let name = unique_name("accept");
        let server = UiServer::bind_named(&name).expect("bind server");
        let client = handshake_client(name);
        serve_one_handshake(&server, sample_snapshot_for_tests());
        client.join().expect("client thread");
    }

    #[test]
    fn server_delivers_command_and_result() {
        let name = unique_name("command");
        let server = UiServer::bind_named(&name).expect("bind server");
        let snapshot = sample_snapshot_for_tests();
        let expected_snapshot = snapshot.clone();

        let client = thread::spawn(move || {
            let client = UiClient::connect(&name, Duration::from_secs(3)).expect("connect");
            let (mut reader, mut writer) = client.split().expect("split client");
            writer
                .write_frame(&UiClientMessage::Hello(UiHello {
                    protocol_version: UI_PROTOCOL_VERSION,
                    pid: 1234,
                    tab: None,
                }))
                .expect("write hello");
            let welcome: UiServerMessage = reader.read_frame().expect("read welcome");
            assert_eq!(
                welcome,
                UiServerMessage::Welcome {
                    protocol_version: UI_PROTOCOL_VERSION,
                    snapshot: expected_snapshot.clone(),
                }
            );
            let command = UiClientMessage::Command {
                id: 7,
                command: UiCommand::RefreshNow { kind: None },
            };
            writer.write_frame(&command).expect("write command");
            let result: UiServerMessage = reader.read_frame().expect("read result");
            let expected = UiServerMessage::CommandResult {
                id: 7,
                result: Ok(UiValue::Refreshed {
                    sensors_updated: true,
                    weather_updated: false,
                    weather_retry_after_secs: None,
                }),
            };
            assert_eq!(result, expected);
        });

        let conn = server
            .accept_timeout(Duration::from_secs(2))
            .expect("accept client");
        let (mut reader, mut writer) = conn.split().expect("split server");
        let hello: UiClientMessage = reader.read_frame().expect("read hello");
        assert!(matches!(
            validate_hello(hello, 1234),
            HelloValidation::Valid(_)
        ));
        writer
            .write_frame(&UiServerMessage::Welcome {
                protocol_version: UI_PROTOCOL_VERSION,
                snapshot,
            })
            .expect("write welcome");
        let command: UiClientMessage = reader.read_frame().expect("read command");
        assert_eq!(
            command,
            UiClientMessage::Command {
                id: 7,
                command: UiCommand::RefreshNow { kind: None },
            }
        );
        writer
            .write_frame(&UiServerMessage::CommandResult {
                id: 7,
                result: Ok(UiValue::Refreshed {
                    sensors_updated: true,
                    weather_updated: false,
                    weather_retry_after_secs: None,
                }),
            })
            .expect("write result");
        client.join().expect("client thread");
    }

    #[test]
    fn server_rejects_wrong_pid() {
        let name = unique_name("wrong-pid");
        let server = UiServer::bind_named(&name).expect("bind server");
        let client = thread::spawn({
            let name = name.clone();
            move || {
                let client = UiClient::connect(&name, Duration::from_secs(3)).expect("connect");
                let (mut reader, mut writer) = client.split().expect("split client");
                writer
                    .write_frame(&UiClientMessage::Hello(UiHello {
                        protocol_version: UI_PROTOCOL_VERSION,
                        pid: 999,
                        tab: None,
                    }))
                    .expect("write hello");
                let reply = reader.read_frame::<UiServerMessage>();
                assert!(reply.is_err(), "servidor não deveria responder: {reply:?}");
            }
        });

        let conn = server
            .accept_timeout(Duration::from_secs(2))
            .expect("accept client");
        let (mut reader, writer) = conn.split().expect("split server");
        let hello: UiClientMessage = reader.read_frame().expect("read hello");
        assert_eq!(
            validate_hello(hello, 1234),
            HelloValidation::WrongPid {
                received: 999,
                expected: 1234
            }
        );
        drop(writer);
        drop(reader);
        client.join().expect("client thread");
    }

    #[test]
    fn server_rejects_wrong_protocol_version() {
        let name = unique_name("wrong-version");
        let server = UiServer::bind_named(&name).expect("bind server");
        let client = thread::spawn({
            let name = name.clone();
            move || {
                let client = UiClient::connect(&name, Duration::from_secs(3)).expect("connect");
                let (mut reader, mut writer) = client.split().expect("split client");
                writer
                    .write_frame(&UiClientMessage::Hello(UiHello {
                        protocol_version: UI_PROTOCOL_VERSION + 1,
                        pid: 1234,
                        tab: None,
                    }))
                    .expect("write hello");
                let reply: UiServerMessage = reader.read_frame().expect("read mismatch");
                assert_eq!(
                    reply,
                    UiServerMessage::ProtocolMismatch {
                        supported: UI_PROTOCOL_VERSION
                    }
                );
                let after = reader.read_frame::<UiServerMessage>();
                assert!(after.is_err(), "conexão deveria encerrar: {after:?}");
            }
        });

        let conn = server
            .accept_timeout(Duration::from_secs(2))
            .expect("accept client");
        let (mut reader, mut writer) = conn.split().expect("split server");
        let hello: UiClientMessage = reader.read_frame().expect("read hello");
        let validation = validate_hello(hello, 1234);
        assert_eq!(
            validation,
            HelloValidation::ProtocolMismatch {
                received: UI_PROTOCOL_VERSION + 1
            }
        );
        writer
            .write_frame(&UiServerMessage::ProtocolMismatch {
                supported: UI_PROTOCOL_VERSION,
            })
            .expect("write mismatch");
        drop(writer);
        drop(reader);
        client.join().expect("client thread");
    }

    #[test]
    fn server_rejects_second_client_until_first_disconnects() {
        let name = unique_name("second");
        let server = UiServer::bind_named(&name).expect("bind server");

        let (first_ready_tx, first_ready_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let first_name = name.clone();
        let first = thread::spawn(move || {
            let client = UiClient::connect(&first_name, Duration::from_secs(3)).expect("connect");
            let (mut reader, mut writer) = client.split().expect("split");
            writer
                .write_frame(&UiClientMessage::Hello(UiHello {
                    protocol_version: UI_PROTOCOL_VERSION,
                    pid: 11,
                    tab: None,
                }))
                .expect("write hello");
            let _: UiServerMessage = reader.read_frame().expect("read welcome");
            first_ready_tx.send(()).unwrap();
            release_rx.recv().unwrap();
        });

        let conn = server
            .accept_timeout(Duration::from_secs(2))
            .expect("accept first");
        let (mut reader, mut writer) = conn.split().expect("split first");
        let _: UiClientMessage = reader.read_frame().expect("read first hello");
        writer
            .write_frame(&UiServerMessage::Welcome {
                protocol_version: UI_PROTOCOL_VERSION,
                snapshot: sample_snapshot_for_tests(),
            })
            .expect("write first welcome");
        first_ready_rx.recv().unwrap();

        let started = Instant::now();
        let second = UiClient::connect(&name, Duration::from_millis(250));
        assert!(
            second.is_err(),
            "second client connected while first was open"
        );
        assert!(started.elapsed() < Duration::from_secs(2));

        release_tx.send(()).unwrap();
        first.join().unwrap();
        drop(reader);
        drop(writer);
        thread::sleep(Duration::from_millis(50));

        // Once the first client disconnects, a new client is accepted.
        let third_name = name.clone();
        let third = handshake_client(third_name);
        serve_one_handshake(&server, sample_snapshot_for_tests());
        third.join().expect("third client");
    }

    #[test]
    fn reconnect_after_disconnect_works_twice() {
        let name = unique_name("reconnect");
        let server = UiServer::bind_named(&name).expect("bind server");
        for _ in 0..2 {
            let client = handshake_client(name.clone());
            serve_one_handshake(&server, sample_snapshot_for_tests());
            client.join().expect("client thread");
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn default_pipe_name_uses_current_user_sid() {
        let name = default_pipe_name().expect("default pipe name");
        let prefix = r"\\.\pipe\MonitorDeBarra.Ui.v1.S-1-";
        assert!(name.starts_with(prefix), "{name}");
    }
}
