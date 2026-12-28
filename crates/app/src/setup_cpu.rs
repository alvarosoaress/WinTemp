//! Instalação e remoção elevadas do auxiliar de CPU (`--cpu-setup` / `--cpu-remove`).
//!
//! O executável principal relança a si mesmo com `runas` (ShellExecuteExW) e o
//! processo elevado executa [`run_cli`], sem criar janela, bandeja ou painel.
//! O auxiliar vai para `%ProgramFiles%\Monitor de Barra\cpu-helper`, como serviço
//! `MonitorDeBarraCpu` (`LocalSystem`, início automático). O PawnIO é instalado
//! pelo winget apenas quando o dispositivo `\\.\GLOBALROOT\Device\PawnIO` falta,
//! e nunca é removido por `--cpu-remove`.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use monitor_core::cpu_ipc::{CpuIpcError, CpuReading};
use monitor_core::sensors::CpuClient;
use monitor_core::ui_ipc::HelperStatus;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_EXISTS, ERROR_SERVICE_NOT_ACTIVE, GENERIC_READ, GENERIC_WRITE, HANDLE, HWND,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, PSID, SECURITY_MAX_SID_SIZE,
    WinBuiltinAdministratorsSid,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
    OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE, SC_MANAGER_ALL_ACCESS,
    SC_MANAGER_CONNECT, SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONTROL_STOP,
    SERVICE_ERROR_NORMAL, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STOP,
    SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS, StartServiceW,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{BOOL, PCWSTR};

/// Nome do serviço no Gerenciador de Serviços (SCM).
pub const SERVICE_NAME: &str = "MonitorDeBarraCpu";
/// Nome de exibição do serviço.
pub const SERVICE_DISPLAY_NAME: &str = "Monitor de Barra - temperatura da CPU";
/// Conta do serviço (LocalSystem, sem senha).
pub const SERVICE_ACCOUNT: &str = "LocalSystem";
/// Serviço de driver opcional do PawnIO; vira dependência só se existir.
pub const PAWNIO_SERVICE_NAME: &str = "PawnIO";
/// Caminho do dispositivo aberto para saber se o PawnIO está presente.
pub const PAWNIO_DEVICE: &str = r"\\?\GLOBALROOT\Device\PawnIO";
/// Nome do executável do auxiliar.
pub const HELPER_EXE_NAME: &str = "monitor-cputemp.exe";
/// Subpasta dos módulos e licenças do PawnIO dentro da pasta do auxiliar.
pub const PAWNIO_DIR_NAME: &str = "pawnio";
/// Módulos do PawnIO (LGPL-2.1-or-later) redistribuídos sem alteração.
pub const PAWNIO_MODULE_FILES: [&str; 2] = ["AMDFamily17.bin", "IntelMSR.bin"];
/// Licença dos módulos do PawnIO.
pub const PAWNIO_LICENSE_FILE: &str = "COPYING";
/// Aviso de origem dos módulos (opcional no pacote, copiado se presente).
pub const PAWNIO_NOTICE_FILE: &str = "NOTICE.md";
/// Pasta criada em `%ProgramFiles%`.
pub const INSTALL_DIR_NAME: &str = "Monitor de Barra";
/// Subpasta do auxiliar em `%ProgramFiles%\Monitor de Barra`.
pub const HELPER_DIR_NAME: &str = "cpu-helper";
/// Pacote do PawnIO no winget.
pub const WINGET_PACKAGE_ID: &str = "namazso.PawnIO";
/// Argumentos do winget (sem janela, silencioso, sem interação).
pub const WINGET_ARGS: [&str; 8] = [
    "install",
    "--id",
    WINGET_PACKAGE_ID,
    "--exact",
    "--silent",
    "--accept-package-agreements",
    "--accept-source-agreements",
    "--disable-interactivity",
];
/// Argumento que instala o auxiliar.
pub const SETUP_FLAG: &str = "--cpu-setup";
/// Argumento que remove o auxiliar.
pub const REMOVE_FLAG: &str = "--cpu-remove";

/// Serviço instalado e iniciado com leitura publicada (status real vem do IPC).
pub const EXIT_OK_INSTALL: i32 = 0;
/// PawnIO ausente ou winget falhou.
pub const EXIT_PAWNIO: i32 = 2;
/// Falha ao copiar os arquivos do auxiliar.
pub const EXIT_COPY: i32 = 3;
/// Falha ao criar, atualizar ou iniciar o serviço.
pub const EXIT_SERVICE: i32 = 4;
/// Serviço iniciado, mas sem leitura válida publicada em 15 s.
pub const EXIT_NO_READING: i32 = 5;
/// Operação exige administrador.
pub const EXIT_NOT_ADMIN: i32 = 6;
/// Remoção concluída (serviço e pasta do auxiliar).
pub const EXIT_OK_REMOVE: i32 = 10;
/// Remoção parcial (serviço ou pasta não removidos).
pub const EXIT_PARTIAL_REMOVE: i32 = 11;
/// `ERROR_CANCELLED`: UAC recusado ou processo elevado cancelado.
pub const EXIT_CANCELLED: i32 = 1223;
/// O processo elevado excedeu o tempo limite de 240 s.
pub const EXIT_ELEVATED_TIMEOUT: i32 = -1;
/// Não foi possível iniciar o processo elevado (ShellExecuteExW falhou).
pub const EXIT_LAUNCH_FAILED: i32 = -2;

/// Tempo máximo do winget.
pub const WINGET_TIMEOUT: Duration = Duration::from_secs(180);
/// Tempo máximo para o serviço iniciar, parar ou ser removido.
pub const SERVICE_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
/// Tempo máximo para a seção compartilhada publicar status válido.
pub const READING_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
/// Intervalo entre verificações de espera.
pub const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// Tempo máximo de espera do processo elevado no app normal.
pub const ELEVATED_TIMEOUT_MS: u32 = 240_000;

/// Modo da linha de comando elevada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupMode {
    Install,
    Remove,
}

impl SetupMode {
    /// Nome curto usado no `setup.log`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Remove => "remove",
        }
    }

    /// Código de saída quando a operação termina bem.
    pub fn success_code(self) -> i32 {
        match self {
            Self::Install => EXIT_OK_INSTALL,
            Self::Remove => EXIT_OK_REMOVE,
        }
    }
}

/// Etapas relatadas por [`install`] e [`remove`] (diagnóstico e teste).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupStage {
    Checking,
    InstallingPawnIo,
    Copying,
    CreatingService,
    Starting,
    WaitingReading,
}

impl SetupStage {
    /// Nome estável da etapa para o `setup.log`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::InstallingPawnIo => "installing_pawnio",
            Self::Copying => "copying",
            Self::CreatingService => "creating_service",
            Self::Starting => "starting",
            Self::WaitingReading => "waiting_reading",
        }
    }
}

/// Falhas da instalação/remoção, cada uma com seu código de saída da CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupError {
    NotAdmin,
    PawnIoUnavailable(String),
    CopyFailed(String),
    ServiceFailed(String),
    NoReading(String),
    PartialRemoval(String),
}

impl SetupError {
    /// Código de saída correspondente (`--cpu-setup` / `--cpu-remove`).
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::NotAdmin => EXIT_NOT_ADMIN,
            Self::PawnIoUnavailable(_) => EXIT_PAWNIO,
            Self::CopyFailed(_) => EXIT_COPY,
            Self::ServiceFailed(_) => EXIT_SERVICE,
            Self::NoReading(_) => EXIT_NO_READING,
            Self::PartialRemoval(_) => EXIT_PARTIAL_REMOVE,
        }
    }

    /// Categoria sem dados sensíveis, usada no `setup.log`.
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::NotAdmin => "not_admin",
            Self::PawnIoUnavailable(_) => "pawnio",
            Self::CopyFailed(_) => "copy",
            Self::ServiceFailed(_) => "service",
            Self::NoReading(_) => "no_reading",
            Self::PartialRemoval(_) => "partial_removal",
        }
    }
}

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAdmin => f.write_str("é necessário executar como administrador"),
            Self::PawnIoUnavailable(message) => write!(f, "PawnIO indisponível: {message}"),
            Self::CopyFailed(message) => write!(f, "falha ao copiar o auxiliar: {message}"),
            Self::ServiceFailed(message) => write!(f, "falha no serviço: {message}"),
            Self::NoReading(message) => write!(f, "sem leitura da CPU: {message}"),
            Self::PartialRemoval(message) => write!(f, "remoção parcial: {message}"),
        }
    }
}

impl std::error::Error for SetupError {}

/// Traduz o código de saída da CLI elevada no estado exibido na UI.
///
/// O código `0` (instalação concluída) não carrega uma leitura: o coordenador
/// relê o IPC antes de publicar `Active`/`UnsupportedCpu`. Aqui ele vira um
/// `Error { code: 0 }` seguro, que nunca declara sucesso sem leitura publicada.
pub fn exit_code_to_status(code: i32) -> HelperStatus {
    match code {
        EXIT_PAWNIO => HelperStatus::DriverMissing,
        EXIT_OK_REMOVE => HelperStatus::NotInstalled,
        EXIT_CANCELLED => HelperStatus::Cancelled,
        other => HelperStatus::Error {
            code: other,
            message: exit_code_message(other),
        },
    }
}

/// Mensagem em pt-BR para um código de saída do auxiliar.
pub fn exit_code_message(code: i32) -> String {
    match code {
        EXIT_OK_INSTALL => {
            "O auxiliar de CPU foi instalado; a leitura da CPU ainda não foi verificada.".to_string()
        }
        EXIT_PAWNIO => "O driver PawnIO não foi encontrado. Instale o PawnIO e tente novamente.".to_string(),
        EXIT_COPY => {
            "Não foi possível copiar os arquivos do auxiliar de CPU. Verifique o espaço em disco e tente novamente."
                .to_string()
        }
        EXIT_SERVICE => {
            "Não foi possível criar ou iniciar o serviço MonitorDeBarraCpu. Reinicie o Windows e tente novamente."
                .to_string()
        }
        EXIT_NO_READING => {
            "O serviço foi iniciado, mas não publicou uma leitura válida da CPU. Reinicie o Windows e verifique."
                .to_string()
        }
        EXIT_NOT_ADMIN => {
            "Permissão de administrador necessária para instalar ou remover o auxiliar de CPU."
                .to_string()
        }
        EXIT_OK_REMOVE => "Auxiliar de CPU removido.".to_string(),
        EXIT_PARTIAL_REMOVE => {
            "A remoção do auxiliar de CPU ficou incompleta. Reinicie o Windows e tente novamente."
                .to_string()
        }
        EXIT_CANCELLED => "A operação foi cancelada.".to_string(),
        EXIT_ELEVATED_TIMEOUT => {
            "O auxiliar de CPU excedeu o tempo limite de 240 s.".to_string()
        }
        EXIT_LAUNCH_FAILED => {
            "Não foi possível iniciar o processo elevado do auxiliar de CPU.".to_string()
        }
        other => format!("Falha no auxiliar de CPU (código {other})."),
    }
}

/// Argumento de linha de comando que relança o app no modo elevado.
pub fn setup_command_args(mode: SetupMode) -> &'static str {
    match mode {
        SetupMode::Install => SETUP_FLAG,
        SetupMode::Remove => REMOVE_FLAG,
    }
}

/// Detecta `--cpu-setup`/`--cpu-remove` antes de qualquer mutex ou janela.
///
/// Se os dois aparecerem, o primeiro vence.
pub fn mode_from_args<I, S>(args: I) -> Option<SetupMode>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().find_map(|arg| match arg.as_ref() {
        SETUP_FLAG => Some(SetupMode::Install),
        REMOVE_FLAG => Some(SetupMode::Remove),
        _ => None,
    })
}

/// Pasta de instalação do auxiliar (`%ProgramFiles%\Monitor de Barra\cpu-helper`).
pub fn helper_dir(program_files: &Path) -> PathBuf {
    program_files.join(INSTALL_DIR_NAME).join(HELPER_DIR_NAME)
}

/// Caminho do executável do serviço (`...\cpu-helper\monitor-cputemp.exe`).
///
/// `exe_dir` fica na assinatura por causa do contrato do plano; o destino é
/// sempre `%ProgramFiles%\Monitor de Barra\cpu-helper`, mesmo quando o app roda
/// de `target\debug` ou de uma pasta portátil.
pub fn service_bin_path(program_files: &Path, exe_dir: &Path) -> PathBuf {
    let _ = exe_dir;
    helper_dir(program_files).join(HELPER_EXE_NAME)
}

/// `binPath` do serviço com aspas (obrigatórias porque há espaços no caminho).
pub fn quoted_service_bin_path(program_files: &Path, exe_dir: &Path) -> String {
    format!("\"{}\"", service_bin_path(program_files, exe_dir).display())
}

fn required_relative_files() -> Vec<PathBuf> {
    vec![
        PathBuf::from(HELPER_EXE_NAME),
        Path::new(PAWNIO_DIR_NAME).join(PAWNIO_MODULE_FILES[0]),
        Path::new(PAWNIO_DIR_NAME).join(PAWNIO_MODULE_FILES[1]),
        Path::new(PAWNIO_DIR_NAME).join(PAWNIO_LICENSE_FILE),
    ]
}

/// Arquivos obrigatórios no layout de origem (ao lado do executável do app).
pub fn required_files(exe_dir: &Path) -> Vec<PathBuf> {
    required_relative_files()
        .into_iter()
        .map(|relative| exe_dir.join(relative))
        .collect()
}

fn push_source_candidates(dir: &Path, relative: &Path, candidates: &mut Vec<PathBuf>) {
    candidates.push(dir.join(relative));
    if let Ok(rest) = relative.strip_prefix(PAWNIO_DIR_NAME) {
        // Layout de desenvolvimento: `helper\pawnio\*` na raiz do repositório.
        candidates.push(dir.join("helper").join(PAWNIO_DIR_NAME).join(rest));
    }
}

/// Procura um arquivo de origem no layout do pacote (`exe_dir`) e, como
/// alternativa de desenvolvimento, em `helper\pawnio` nos diretórios acima.
pub fn resolve_source_file(exe_dir: &Path, relative: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    push_source_candidates(exe_dir, relative, &mut candidates);
    for ancestor in exe_dir.ancestors().skip(1) {
        push_source_candidates(ancestor, relative, &mut candidates);
    }
    candidates.into_iter().find(|path| path.is_file())
}

/// Arquivos obrigatórios ausentes (caminhos relativos), na ordem de [`required_files`].
pub fn missing_required_files(exe_dir: &Path) -> Vec<PathBuf> {
    required_relative_files()
        .into_iter()
        .filter(|relative| resolve_source_file(exe_dir, relative).is_none())
        .collect()
}

/// Copia o auxiliar e os módulos para `helper_dir`, criando as subpastas.
///
/// Verifica todas as origens antes de criar qualquer destino. `pawnio\NOTICE.md`
/// é copiado quando presente. Falha de cópia vira [`SetupError::CopyFailed`].
pub fn copy_helper_files(exe_dir: &Path, helper_dir: &Path) -> Result<(), SetupError> {
    let missing = missing_required_files(exe_dir);
    if !missing.is_empty() {
        let names = missing
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(SetupError::CopyFailed(format!(
            "arquivos obrigatórios ausentes: {names}"
        )));
    }

    fs::create_dir_all(helper_dir.join(PAWNIO_DIR_NAME)).map_err(|error| {
        SetupError::CopyFailed(format!(
            "não foi possível criar a pasta do auxiliar: {error}"
        ))
    })?;

    let mut pairs = Vec::new();
    for relative in required_relative_files() {
        let source = resolve_source_file(exe_dir, &relative).ok_or_else(|| {
            SetupError::CopyFailed(format!("arquivo de origem ausente: {}", relative.display()))
        })?;
        pairs.push((relative, source));
    }
    let notice = Path::new(PAWNIO_DIR_NAME).join(PAWNIO_NOTICE_FILE);
    if let Some(source) = resolve_source_file(exe_dir, &notice) {
        pairs.push((notice, source));
    }

    for (relative, source) in pairs {
        let destination = helper_dir.join(&relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                SetupError::CopyFailed(format!(
                    "não foi possível criar a pasta de {}: {error}",
                    relative.display()
                ))
            })?;
        }
        fs::copy(&source, &destination).map_err(|error| {
            SetupError::CopyFailed(format!("falha ao copiar {}: {error}", relative.display()))
        })?;
    }
    Ok(())
}

/// Diz se a pasta contém algum arquivo nosso (executável, módulos ou licenças).
pub fn helper_dir_contains_our_files(dir: &Path) -> bool {
    required_relative_files()
        .into_iter()
        .chain(std::iter::once(
            Path::new(PAWNIO_DIR_NAME).join(PAWNIO_NOTICE_FILE),
        ))
        .any(|relative| dir.join(relative).is_file())
}

/// Remove `helper_dir` somente se ela contiver arquivos nossos.
///
/// Pasta ausente ou pasta com arquivos estranhos não é tocada e devolve `Ok(false)`.
pub fn remove_helper_dir_if_ours(helper_dir: &Path) -> std::io::Result<bool> {
    match fs::metadata(helper_dir) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    if !helper_dir_contains_our_files(helper_dir) {
        return Ok(false);
    }
    match fs::remove_dir_all(helper_dir) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_multi(values: &[&str]) -> Vec<u16> {
    let mut buffer = Vec::new();
    for value in values {
        buffer.extend(value.encode_utf16());
        buffer.push(0);
    }
    buffer.push(0);
    buffer
}

fn win32_code(error: &windows::core::Error) -> u32 {
    let code = error.code().0 as u32;
    if code & 0xFFFF_0000 == 0x8007_0000 {
        code & 0xFFFF
    } else {
        code
    }
}

/// Diz se o processo atual tem o grupo `BUILTIN\Administrators` habilitado no token.
pub fn is_admin() -> bool {
    #[repr(align(8))]
    struct SidBuffer([u8; SECURITY_MAX_SID_SIZE as usize]);

    let mut buffer = SidBuffer([0u8; SECURITY_MAX_SID_SIZE as usize]);
    let mut size = SECURITY_MAX_SID_SIZE;
    let sid = PSID(buffer.0.as_mut_ptr().cast());
    if unsafe { CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(sid), &mut size) }
        .is_err()
    {
        return false;
    }
    let mut member = BOOL::default();
    unsafe { CheckTokenMembership(None, sid, &mut member) }.is_ok() && member.0 != 0
}

/// Diz se o dispositivo PawnIO pode ser aberto (driver instalado e em execução).
pub fn pawnio_device_present() -> bool {
    let path = wide(PAWNIO_DEVICE);
    match unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    } {
        Ok(handle) => {
            unsafe {
                let _ = CloseHandle(handle);
            }
            true
        }
        Err(_) => false,
    }
}

/// Executa uma espera com relógio injetável (testável sem dormir de verdade).
fn wait_for_condition<C, N, S>(
    timeout: Duration,
    interval: Duration,
    mut condition: C,
    mut now: N,
    mut sleep: S,
) -> bool
where
    C: FnMut() -> bool,
    N: FnMut() -> Instant,
    S: FnMut(Duration),
{
    let start = now();
    let interval = if interval.is_zero() {
        Duration::from_millis(10)
    } else {
        interval
    };
    loop {
        if condition() {
            return true;
        }
        let elapsed = now().saturating_duration_since(start);
        if elapsed >= timeout {
            return false;
        }
        sleep(interval.min(timeout - elapsed));
    }
}

/// Espera a seção publicar `Ok` ou `UnsupportedCpu` até o timeout.
///
/// `DriverMissing`, `ReadError`, seção ausente, leitura vencida ou rasgada não
/// contam como sucesso; se nada válido aparecer até o fim, devolve `false`.
fn wait_for_published_reading(
    timeout: Duration,
    interval: Duration,
    read: &mut dyn FnMut() -> Result<CpuReading, CpuIpcError>,
    now: &mut dyn FnMut() -> Instant,
    sleep: &mut dyn FnMut(Duration),
) -> bool {
    wait_for_condition(
        timeout,
        interval,
        || matches!(read(), Ok(_) | Err(CpuIpcError::UnsupportedCpu)),
        now,
        sleep,
    )
}

fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

/// Acrescenta uma linha ao `<config_dir>\logs\setup.log` (sem dados sensíveis).
///
/// Falhas de log são ignoradas: o diagnóstico nunca muda o código de saída.
pub fn append_setup_log(config_dir: &Path, line: &str) {
    use std::io::Write;

    let logs = config_dir.join("logs");
    if fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("setup.log"))
    {
        let _ = writeln!(file, "{line}");
    }
}

/// Executa a CLI elevada e devolve o código de saída (também registra em `setup.log`).
pub fn run_cli(mode: SetupMode) -> i32 {
    let config_dir = crate::config_dir();
    let log = |line: String| append_setup_log(&config_dir, &line);
    log(format!(
        "unix={} mode={} event=start",
        unix_secs(),
        mode.label()
    ));
    let progress = |stage: SetupStage| {
        log(format!(
            "unix={} mode={} stage={}",
            unix_secs(),
            mode.label(),
            stage.label()
        ));
    };
    let result = match mode {
        SetupMode::Install => install(&progress),
        SetupMode::Remove => remove(&progress),
    };
    let code = match result {
        Ok(()) => mode.success_code(),
        Err(error) => {
            log(format!(
                "unix={} mode={} error={}",
                unix_secs(),
                mode.label(),
                error.kind_label()
            ));
            error.exit_code()
        }
    };
    log(format!(
        "unix={} mode={} event=exit code={code}",
        unix_secs(),
        mode.label()
    ));
    code
}

fn program_files_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
}

fn current_exe_dir() -> Result<PathBuf, SetupError> {
    let exe = std::env::current_exe().map_err(|error| {
        SetupError::CopyFailed(format!(
            "não foi possível localizar o executável atual: {error}"
        ))
    })?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| SetupError::CopyFailed("o executável atual não tem pasta pai".to_string()))
}

/// Procura `winget.exe` no `PATH` e depois em `%LOCALAPPDATA%\Microsoft\WindowsApps`.
pub fn find_winget_in(path_var: Option<&OsStr>, local_appdata: Option<&Path>) -> Option<PathBuf> {
    if let Some(path_var) = path_var {
        for entry in path_var.to_string_lossy().split(';') {
            let trimmed = entry.trim().trim_matches('"');
            if trimmed.is_empty() {
                continue;
            }
            let candidate = Path::new(trimmed).join("winget.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(local) = local_appdata {
        let candidate = local
            .join("Microsoft")
            .join("WindowsApps")
            .join("winget.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_winget() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH");
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    find_winget_in(path_var.as_deref(), local.as_deref())
}

/// Roda o winget sem janela com timeout; `Ok(None)` significa timeout.
fn run_command_with_timeout(
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<Option<i32>, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|error| format!("falha ao iniciar winget: {error}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code()),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(None);
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("falha ao aguardar winget: {error}"));
            }
        }
    }
}

fn install_pawnio() -> Result<(), SetupError> {
    let winget = find_winget().ok_or_else(|| {
        SetupError::PawnIoUnavailable(
            "winget.exe não encontrado no PATH nem em %LOCALAPPDATA%\\Microsoft\\WindowsApps"
                .to_string(),
        )
    })?;
    let outcome = run_command_with_timeout(&winget, &WINGET_ARGS, WINGET_TIMEOUT)
        .map_err(SetupError::PawnIoUnavailable)?;
    match outcome {
        Some(0) => Ok(()),
        Some(code) => Err(SetupError::PawnIoUnavailable(format!(
            "winget terminou com código {code}"
        ))),
        None => Err(SetupError::PawnIoUnavailable(
            "winget excedeu o tempo limite de 180 s".to_string(),
        )),
    }
}

struct ScHandle(SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }
}

fn open_scm(access: u32) -> Result<ScHandle, windows::core::Error> {
    let handle = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access) }?;
    Ok(ScHandle(handle))
}

fn open_service(scm: SC_HANDLE, name: &str, access: u32) -> Result<ScHandle, windows::core::Error> {
    let wide_name = wide(name);
    let handle = unsafe { OpenServiceW(scm, PCWSTR(wide_name.as_ptr()), access) }?;
    Ok(ScHandle(handle))
}

fn service_exists(scm: &ScHandle, name: &str) -> bool {
    open_service(scm.0, name, SERVICE_QUERY_STATUS).is_ok()
}

fn query_state(service: SC_HANDLE) -> Option<u32> {
    let mut status = SERVICE_STATUS::default();
    unsafe { QueryServiceStatus(service, &mut status) }
        .ok()
        .map(|()| status.dwCurrentState.0)
}

fn stop_service_and_wait(service: SC_HANDLE) -> Result<(), String> {
    if query_state(service) == Some(SERVICE_STOPPED.0) {
        return Ok(());
    }
    let mut status = SERVICE_STATUS::default();
    if let Err(error) = unsafe { ControlService(service, SERVICE_CONTROL_STOP, &mut status) } {
        let code = win32_code(&error);
        let already_stopped = code == ERROR_SERVICE_NOT_ACTIVE.0
            || code == ERROR_SERVICE_DOES_NOT_EXIST.0
            || query_state(service) == Some(SERVICE_STOPPED.0);
        if !already_stopped {
            return Err(format!("ControlService(STOP) falhou (código {code})"));
        }
    }
    let mut now = Instant::now;
    let mut sleep = |duration: Duration| std::thread::sleep(duration);
    let mut stopped = || query_state(service) == Some(SERVICE_STOPPED.0);
    if wait_for_condition(
        SERVICE_WAIT_TIMEOUT,
        POLL_INTERVAL,
        &mut stopped,
        &mut now,
        &mut sleep,
    ) {
        Ok(())
    } else {
        Err("o serviço não parou em 15 s".to_string())
    }
}

/// Para o serviço existente antes de sobrescrever o executável.
fn stop_existing_service_for_update() -> Result<(), SetupError> {
    let scm = open_scm(SC_MANAGER_CONNECT).map_err(|error| {
        SetupError::CopyFailed(format!(
            "não foi possível abrir o Gerenciador de Serviços para parar o serviço existente (código {})",
            win32_code(&error)
        ))
    })?;
    let service = match open_service(scm.0, SERVICE_NAME, SERVICE_STOP | SERVICE_QUERY_STATUS) {
        Ok(service) => service,
        Err(error) if win32_code(&error) == ERROR_SERVICE_DOES_NOT_EXIST.0 => return Ok(()),
        Err(error) => {
            return Err(SetupError::CopyFailed(format!(
                "não foi possível abrir o serviço existente para pará-lo (código {})",
                win32_code(&error)
            )));
        }
    };
    stop_service_and_wait(service.0).map_err(|message| {
        SetupError::CopyFailed(format!(
            "não foi possível parar o serviço existente antes de copiar: {message}"
        ))
    })
}

fn create_or_update_service(bin_path: &str) -> Result<ScHandle, SetupError> {
    let scm = open_scm(SC_MANAGER_ALL_ACCESS).map_err(|error| {
        SetupError::ServiceFailed(format!(
            "OpenSCManagerW falhou (código {})",
            win32_code(&error)
        ))
    })?;
    let name = wide(SERVICE_NAME);
    let display = wide(SERVICE_DISPLAY_NAME);
    let binary = wide(bin_path);
    let account = wide(SERVICE_ACCOUNT);
    let dependencies = if service_exists(&scm, PAWNIO_SERVICE_NAME) {
        Some(wide_multi(&[PAWNIO_SERVICE_NAME]))
    } else {
        None
    };
    let dependencies_ptr = dependencies
        .as_ref()
        .map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr()));

    let created = unsafe {
        CreateServiceW(
            scm.0,
            PCWSTR(name.as_ptr()),
            PCWSTR(display.as_ptr()),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            PCWSTR(binary.as_ptr()),
            PCWSTR::null(),
            None,
            dependencies_ptr,
            PCWSTR(account.as_ptr()),
            PCWSTR::null(),
        )
    };
    match created {
        Ok(handle) => Ok(ScHandle(handle)),
        Err(error) if win32_code(&error) == ERROR_SERVICE_EXISTS.0 => {
            let service =
                open_service(scm.0, SERVICE_NAME, SERVICE_ALL_ACCESS).map_err(|error| {
                    SetupError::ServiceFailed(format!(
                        "o serviço existe, mas OpenServiceW falhou (código {})",
                        win32_code(&error)
                    ))
                })?;
            unsafe {
                ChangeServiceConfigW(
                    service.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(binary.as_ptr()),
                    PCWSTR::null(),
                    None,
                    dependencies_ptr,
                    PCWSTR(account.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR(display.as_ptr()),
                )
            }
            .map_err(|error| {
                SetupError::ServiceFailed(format!(
                    "ChangeServiceConfigW falhou (código {})",
                    win32_code(&error)
                ))
            })?;
            Ok(service)
        }
        Err(error) => Err(SetupError::ServiceFailed(format!(
            "CreateServiceW falhou (código {})",
            win32_code(&error)
        ))),
    }
}

fn start_and_wait_running(service: SC_HANDLE) -> Result<(), SetupError> {
    if let Err(error) = unsafe { StartServiceW(service, None) } {
        let code = win32_code(&error);
        if code != ERROR_SERVICE_ALREADY_RUNNING.0 {
            return Err(SetupError::ServiceFailed(format!(
                "StartServiceW falhou (código {code})"
            )));
        }
    }
    let mut stopped = false;
    let mut now = Instant::now;
    let mut sleep = |duration: Duration| std::thread::sleep(duration);
    let mut running = || match query_state(service) {
        Some(state) if state == SERVICE_RUNNING.0 => true,
        Some(state) => {
            if state == SERVICE_STOPPED.0 {
                stopped = true;
            }
            false
        }
        None => false,
    };
    if wait_for_condition(
        SERVICE_WAIT_TIMEOUT,
        POLL_INTERVAL,
        &mut running,
        &mut now,
        &mut sleep,
    ) {
        Ok(())
    } else if stopped {
        Err(SetupError::ServiceFailed(
            "o serviço parou antes de atingir SERVICE_RUNNING".to_string(),
        ))
    } else {
        Err(SetupError::ServiceFailed(
            "o serviço não atingiu SERVICE_RUNNING em 15 s".to_string(),
        ))
    }
}

/// Instala o PawnIO (se preciso), copia o auxiliar, cria/atualiza e inicia o
/// serviço, e espera até 15 s por uma leitura publicada válida.
pub fn install(progress: &dyn Fn(SetupStage)) -> Result<(), SetupError> {
    progress(SetupStage::Checking);
    if !is_admin() {
        return Err(SetupError::NotAdmin);
    }

    if !pawnio_device_present() {
        progress(SetupStage::InstallingPawnIo);
        let winget_result = install_pawnio();
        if !pawnio_device_present() {
            return Err(winget_result.err().unwrap_or_else(|| {
                SetupError::PawnIoUnavailable(
                    "o dispositivo PawnIO continua ausente após o winget".to_string(),
                )
            }));
        }
    }

    progress(SetupStage::Copying);
    let exe_dir = current_exe_dir()?;
    let program_files = program_files_dir();
    let helper_dir = helper_dir(&program_files);
    let missing = missing_required_files(&exe_dir);
    if !missing.is_empty() {
        let names = missing
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(SetupError::CopyFailed(format!(
            "arquivos obrigatórios ausentes: {names}"
        )));
    }
    stop_existing_service_for_update()?;
    copy_helper_files(&exe_dir, &helper_dir)?;

    progress(SetupStage::CreatingService);
    let bin_path = quoted_service_bin_path(&program_files, &exe_dir);
    let service = create_or_update_service(&bin_path)?;

    progress(SetupStage::Starting);
    start_and_wait_running(service.0)?;

    progress(SetupStage::WaitingReading);
    let mut read = || CpuClient::open().and_then(|client| client.read(unix_millis()));
    let mut now = Instant::now;
    let mut sleep = |duration: Duration| std::thread::sleep(duration);
    if !wait_for_published_reading(
        READING_WAIT_TIMEOUT,
        POLL_INTERVAL,
        &mut read,
        &mut now,
        &mut sleep,
    ) {
        return Err(SetupError::NoReading(
            "o serviço iniciou, mas não publicou leitura Ok nem UnsupportedCpu em 15 s".to_string(),
        ));
    }
    Ok(())
}

fn remove_service() -> Result<(), String> {
    let scm = open_scm(SC_MANAGER_CONNECT)
        .map_err(|error| format!("OpenSCManagerW falhou (código {})", win32_code(&error)))?;
    let service = match open_service(scm.0, SERVICE_NAME, SERVICE_ALL_ACCESS) {
        Ok(service) => service,
        Err(error) if win32_code(&error) == ERROR_SERVICE_DOES_NOT_EXIST.0 => return Ok(()),
        Err(error) => {
            return Err(format!(
                "OpenServiceW falhou (código {})",
                win32_code(&error)
            ));
        }
    };
    stop_service_and_wait(service.0)
        .map_err(|message| format!("não foi possível parar o serviço: {message}"))?;
    match unsafe { DeleteService(service.0) } {
        Ok(()) => Ok(()),
        Err(error) if win32_code(&error) == ERROR_SERVICE_DOES_NOT_EXIST.0 => Ok(()),
        Err(error) => Err(format!(
            "DeleteService falhou (código {})",
            win32_code(&error)
        )),
    }
}

/// Aplica o resultado da remoção do serviço e só então decide sobre a pasta.
///
/// Se o serviço não pôde ser removido, a pasta do auxiliar é preservada (nada de
/// apagar arquivos de um serviço que pode continuar instalado); o erro vira
/// `PartialRemoval` com o motivo do serviço.
fn remove_service_and_helper_dir(
    service_result: Result<(), String>,
    helper_dir: &Path,
) -> Result<(), SetupError> {
    let mut problems = Vec::new();
    let service_removed = match service_result {
        Ok(()) => true,
        Err(problem) => {
            problems.push(format!("serviço: {problem}"));
            false
        }
    };
    if service_removed && let Err(error) = remove_helper_dir_if_ours(helper_dir) {
        problems.push(format!("pasta do auxiliar: {error}"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(SetupError::PartialRemoval(problems.join("; ")))
    }
}

/// Para e remove o serviço `MonitorDeBarraCpu` e apaga a pasta do auxiliar (se
/// contiver arquivos nossos). Nunca remove o PawnIO. Código 10/11 na CLI.
pub fn remove(progress: &dyn Fn(SetupStage)) -> Result<(), SetupError> {
    progress(SetupStage::Checking);
    if !is_admin() {
        return Err(SetupError::NotAdmin);
    }
    let program_files = program_files_dir();
    let helper_dir = helper_dir(&program_files);
    remove_service_and_helper_dir(remove_service(), &helper_dir)
}

/// Relança o app com `runas` e espera o processo elevado (240 s).
///
/// Devolve o código de saída do processo elevado, ou um código sentinela:
/// `EXIT_CANCELLED` (UAC recusado), `EXIT_ELEVATED_TIMEOUT` ou `EXIT_LAUNCH_FAILED`.
pub fn run_elevated(mode: SetupMode) -> i32 {
    let com_initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let code = run_elevated_inner(mode);
    if com_initialized {
        unsafe {
            CoUninitialize();
        }
    }
    code
}

fn run_elevated_inner(mode: SetupMode) -> i32 {
    let Ok(exe) = std::env::current_exe() else {
        return EXIT_LAUNCH_FAILED;
    };
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(setup_command_args(mode));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: HWND::default(),
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        lpDirectory: PCWSTR::null(),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
        let code = win32_code(&error);
        return if code == ERROR_CANCELLED.0 {
            EXIT_CANCELLED
        } else {
            EXIT_LAUNCH_FAILED
        };
    }
    let process: HANDLE = info.hProcess;
    if process.is_invalid() || process.0.is_null() {
        return EXIT_LAUNCH_FAILED;
    }
    let wait = unsafe { WaitForSingleObject(process, ELEVATED_TIMEOUT_MS) };
    let code = if wait == WAIT_OBJECT_0 {
        let mut exit_code = 0u32;
        if unsafe { GetExitCodeProcess(process, &mut exit_code) }.is_ok() {
            exit_code as i32
        } else {
            EXIT_LAUNCH_FAILED
        }
    } else if wait == WAIT_TIMEOUT {
        unsafe {
            let _ = TerminateProcess(process, EXIT_ELEVATED_TIMEOUT as u32);
        }
        EXIT_ELEVATED_TIMEOUT
    } else {
        EXIT_LAUNCH_FAILED
    };
    unsafe {
        let _ = CloseHandle(process);
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::ffi::{OsStr, OsString};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use monitor_core::cpu_ipc::{CpuIpcError, CpuReading};
    use monitor_core::ui_ipc::HelperStatus;

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let id = NEXT_TEMP.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "monitor-de-barra-setup-test-{}-{tag}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("criar diretório temporário");
        dir
    }

    fn write_file(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("criar pasta");
        }
        fs::write(path, content).expect("gravar arquivo de teste");
    }

    fn create_layout(root: &Path) {
        write_file(&root.join("monitor-cputemp.exe"), b"fake-exe");
        write_file(&root.join("pawnio").join("AMDFamily17.bin"), b"fake-amd");
        write_file(&root.join("pawnio").join("IntelMSR.bin"), b"fake-intel");
        write_file(&root.join("pawnio").join("COPYING"), b"license");
    }

    #[test]
    fn service_bin_path_uses_program_files_cpu_helper() {
        let program_files = Path::new(r"C:\Program Files");
        let exe_dir = Path::new(r"C:\Apps\Monitor");
        assert_eq!(
            helper_dir(program_files),
            PathBuf::from(r"C:\Program Files\Monitor de Barra\cpu-helper")
        );
        assert_eq!(
            service_bin_path(program_files, exe_dir),
            PathBuf::from(r"C:\Program Files\Monitor de Barra\cpu-helper\monitor-cputemp.exe")
        );
        assert_eq!(
            quoted_service_bin_path(program_files, exe_dir),
            "\"C:\\Program Files\\Monitor de Barra\\cpu-helper\\monitor-cputemp.exe\""
        );
    }

    #[test]
    fn required_files_lists_helper_and_three_pawnio_files() {
        let exe_dir = Path::new(r"C:\Pkg");
        let files = required_files(exe_dir);
        let expected = vec![
            exe_dir.join("monitor-cputemp.exe"),
            exe_dir.join("pawnio").join("AMDFamily17.bin"),
            exe_dir.join("pawnio").join("IntelMSR.bin"),
            exe_dir.join("pawnio").join("COPYING"),
        ];
        assert_eq!(files, expected);
    }

    #[test]
    fn missing_required_files_detects_complete_and_incomplete_package_layout() {
        let root = temp_dir("layout");
        create_layout(&root);
        assert!(missing_required_files(&root).is_empty());

        fs::remove_file(root.join("pawnio").join("IntelMSR.bin")).unwrap();
        assert_eq!(
            missing_required_files(&root),
            vec![PathBuf::from("pawnio").join("IntelMSR.bin")]
        );

        fs::remove_file(root.join("monitor-cputemp.exe")).unwrap();
        let missing = missing_required_files(&root);
        assert!(missing.contains(&PathBuf::from("monitor-cputemp.exe")));
        assert!(missing.contains(&PathBuf::from("pawnio").join("IntelMSR.bin")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_source_file_falls_back_to_repo_helper_pawnio_in_dev_layout() {
        let root = temp_dir("devlayout");
        let exe_dir = root.join("target").join("debug");
        fs::create_dir_all(&exe_dir).unwrap();
        write_file(&exe_dir.join("monitor-cputemp.exe"), b"exe");
        write_file(
            &root.join("helper").join("pawnio").join("AMDFamily17.bin"),
            b"amd",
        );
        write_file(
            &root.join("helper").join("pawnio").join("IntelMSR.bin"),
            b"intel",
        );
        write_file(
            &root.join("helper").join("pawnio").join("COPYING"),
            b"copying",
        );
        assert!(
            missing_required_files(&exe_dir).is_empty(),
            "fallback para helper/pawnio do repositório"
        );
        assert_eq!(
            resolve_source_file(&exe_dir, &PathBuf::from("pawnio").join("COPYING")),
            Some(root.join("helper").join("pawnio").join("COPYING"))
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_helper_files_copies_required_and_optional_notice() {
        let root = temp_dir("copy");
        let source = root.join("pkg");
        create_layout(&source);
        write_file(&source.join("pawnio").join("NOTICE.md"), b"notice");
        let dest = root.join("dest").join("cpu-helper");
        copy_helper_files(&source, &dest).expect("cópia");
        for rel in [
            "monitor-cputemp.exe",
            "pawnio/AMDFamily17.bin",
            "pawnio/IntelMSR.bin",
            "pawnio/COPYING",
            "pawnio/NOTICE.md",
        ] {
            assert!(dest.join(rel).is_file(), "{rel}");
        }
        assert_eq!(
            fs::read(dest.join("monitor-cputemp.exe")).unwrap(),
            b"fake-exe"
        );
        assert_eq!(
            fs::read(dest.join("pawnio").join("AMDFamily17.bin")).unwrap(),
            b"fake-amd"
        );

        let incomplete = root.join("incomplete");
        write_file(&incomplete.join("monitor-cputemp.exe"), b"exe");
        let err = copy_helper_files(&incomplete, &root.join("dest2")).unwrap_err();
        assert_eq!(err.exit_code(), 3);
        assert!(
            !root.join("dest2").exists(),
            "não cria destino quando faltam fontes"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_helper_dir_only_deletes_folders_with_our_files() {
        let root = temp_dir("remove");
        let ours = root.join("ours").join("cpu-helper");
        create_layout(&ours);
        assert!(helper_dir_contains_our_files(&ours));
        assert!(remove_helper_dir_if_ours(&ours).unwrap());
        assert!(!ours.exists());

        let foreign = root.join("foreign").join("cpu-helper");
        write_file(&foreign.join("notes.txt"), b"manter");
        assert!(!helper_dir_contains_our_files(&foreign));
        assert!(!remove_helper_dir_if_ours(&foreign).unwrap());
        assert!(foreign.join("notes.txt").is_file());

        assert!(!remove_helper_dir_if_ours(&root.join("missing")).unwrap());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_service_removal_preserves_helper_folder_and_reports_partial_removal() {
        let root = temp_dir("remove-service-fail");
        let helper = root
            .join("Program Files")
            .join("Monitor de Barra")
            .join("cpu-helper");
        create_layout(&helper);

        let error = remove_service_and_helper_dir(
            Err("DeleteService falhou (código 5)".to_string()),
            &helper,
        )
        .expect_err("falha do serviço vira PartialRemoval");
        match error {
            SetupError::PartialRemoval(message) => {
                assert!(message.contains("serviço"), "{message}");
                assert!(message.contains("DeleteService"), "{message}");
                assert!(!message.contains("pasta"), "{message}");
            }
            other => panic!("esperado PartialRemoval, veio {other:?}"),
        }
        assert!(
            helper.exists(),
            "pasta não pode ser apagada se o serviço falhou"
        );
        assert!(helper.join("monitor-cputemp.exe").is_file());
        assert!(helper.join("pawnio").join("COPYING").is_file());

        // Com o serviço removido (ou já ausente), a pasta some.
        remove_service_and_helper_dir(Ok(()), &helper).expect("remoção completa");
        assert!(!helper.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn exit_code_to_status_maps_all_documented_codes() {
        assert_eq!(exit_code_to_status(2), HelperStatus::DriverMissing);
        assert_eq!(exit_code_to_status(10), HelperStatus::NotInstalled);
        assert_eq!(exit_code_to_status(1223), HelperStatus::Cancelled);
        for code in [3, 4, 5, 6, 11] {
            match exit_code_to_status(code) {
                HelperStatus::Error { code: got, message } => {
                    assert_eq!(got, code);
                    assert_eq!(message, exit_code_message(code));
                    assert!(!message.is_empty());
                }
                other => panic!("código {code}: esperado Error, veio {other:?}"),
            }
        }
        // 0 não carrega leitura; nunca vira Active sem o IPC.
        match exit_code_to_status(0) {
            HelperStatus::Error { code: 0, .. } => {}
            other => panic!("código 0 deveria ser Error sem leitura, veio {other:?}"),
        }
        for code in [-1, -2, 1, 99] {
            assert!(
                matches!(exit_code_to_status(code), HelperStatus::Error { code: got, .. } if got == code)
            );
        }
        assert!(exit_code_message(5).contains("Reinicie o Windows"));
        assert!(exit_code_message(6).contains("administrador"));
        assert!(exit_code_message(1223).contains("cancelada"));
    }

    #[test]
    fn setup_error_maps_to_cli_exit_codes() {
        let cases = [
            (SetupError::NotAdmin, 6),
            (SetupError::PawnIoUnavailable("x".into()), 2),
            (SetupError::CopyFailed("x".into()), 3),
            (SetupError::ServiceFailed("x".into()), 4),
            (SetupError::NoReading("x".into()), 5),
            (SetupError::PartialRemoval("x".into()), 11),
        ];
        for (error, code) in cases {
            assert_eq!(error.exit_code(), code, "{error:?}");
        }
    }

    #[test]
    fn setup_command_args_and_mode_parsing() {
        assert_eq!(setup_command_args(SetupMode::Install), "--cpu-setup");
        assert_eq!(setup_command_args(SetupMode::Remove), "--cpu-remove");
        assert_eq!(mode_from_args(["--cpu-setup"]), Some(SetupMode::Install));
        assert_eq!(mode_from_args(["--cpu-remove"]), Some(SetupMode::Remove));
        assert_eq!(
            mode_from_args(["--hidden", "--cpu-remove"]),
            Some(SetupMode::Remove)
        );
        assert_eq!(mode_from_args(["--hidden", "--autostart"]), None);
        assert_eq!(
            mode_from_args(["--cpu-setup", "--cpu-remove"]),
            Some(SetupMode::Install)
        );
        assert_eq!(mode_from_args(Vec::<String>::new()), None);
        assert_eq!(SetupMode::Install.success_code(), 0);
        assert_eq!(SetupMode::Remove.success_code(), 10);
    }

    #[test]
    fn setup_stage_labels_are_stable() {
        assert_eq!(SetupStage::Checking.label(), "checking");
        assert_eq!(SetupStage::InstallingPawnIo.label(), "installing_pawnio");
        assert_eq!(SetupStage::Copying.label(), "copying");
        assert_eq!(SetupStage::CreatingService.label(), "creating_service");
        assert_eq!(SetupStage::Starting.label(), "starting");
        assert_eq!(SetupStage::WaitingReading.label(), "waiting_reading");
    }

    #[test]
    fn winget_arguments_match_plan() {
        assert_eq!(
            WINGET_ARGS,
            [
                "install",
                "--id",
                "namazso.PawnIO",
                "--exact",
                "--silent",
                "--accept-package-agreements",
                "--accept-source-agreements",
                "--disable-interactivity",
            ]
        );
    }

    #[test]
    fn find_winget_searches_path_then_local_appdata() {
        let root = temp_dir("winget");
        let path_dir = root.join("bin");
        write_file(&path_dir.join("winget.exe"), b"winget");
        let local = root.join("local");
        let path_var = OsString::from(format!("\"{}\";C:\\nao-existe", path_dir.display()));
        assert_eq!(
            find_winget_in(Some(path_var.as_os_str()), Some(&local)),
            Some(path_dir.join("winget.exe"))
        );

        let local_winget = local
            .join("Microsoft")
            .join("WindowsApps")
            .join("winget.exe");
        write_file(&local_winget, b"winget");
        assert_eq!(
            find_winget_in(Some(OsStr::new("C:\\nao-existe")), Some(&local)),
            Some(local_winget)
        );
        assert_eq!(find_winget_in(None, Some(&root.join("vazio"))), None);
        assert_eq!(find_winget_in(Some(OsStr::new("")), None), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn wait_for_condition_uses_virtual_clock_until_timeout() {
        let start = Instant::now();
        let elapsed_ms = Cell::new(0u64);
        let checks = Cell::new(0u32);
        let mut now = || start + Duration::from_millis(elapsed_ms.get());
        let mut sleep =
            |duration: Duration| elapsed_ms.set(elapsed_ms.get() + duration.as_millis() as u64);
        let mut poll = || {
            checks.set(checks.get() + 1);
            checks.get() >= 3
        };
        assert!(wait_for_condition(
            Duration::from_millis(500),
            Duration::from_millis(100),
            &mut poll,
            &mut now,
            &mut sleep,
        ));
        assert_eq!(checks.get(), 3);
        assert_eq!(elapsed_ms.get(), 200);

        let start = Instant::now();
        let elapsed_ms = Cell::new(0u64);
        let checks = Cell::new(0u32);
        let mut now = || start + Duration::from_millis(elapsed_ms.get());
        let mut sleep =
            |duration: Duration| elapsed_ms.set(elapsed_ms.get() + duration.as_millis() as u64);
        let mut never = || {
            checks.set(checks.get() + 1);
            false
        };
        assert!(!wait_for_condition(
            Duration::from_millis(250),
            Duration::from_millis(100),
            &mut never,
            &mut now,
            &mut sleep,
        ));
        // Checagem em t=0, 100, 200 e no limite de 250 ms; sem dormir além do timeout.
        assert_eq!(checks.get(), 4);
        assert_eq!(elapsed_ms.get(), 250);
    }

    #[test]
    fn reading_poll_accepts_ok_and_unsupported_and_times_out_on_publisher_errors() {
        let start = Instant::now();
        let elapsed = Cell::new(0u64);
        let mut now = || start + Duration::from_millis(elapsed.get());
        let mut sleep = |d: Duration| elapsed.set(elapsed.get() + d.as_millis() as u64);
        let mut results = vec![
            Err(CpuIpcError::NotCreated),
            Err(CpuIpcError::DriverMissing),
            Err(CpuIpcError::UnsupportedCpu),
        ]
        .into_iter();
        let mut read = || results.next().unwrap_or(Err(CpuIpcError::NotCreated));
        assert!(wait_for_published_reading(
            Duration::from_secs(15),
            Duration::from_millis(100),
            &mut read,
            &mut now,
            &mut sleep,
        ));
        assert_eq!(elapsed.get(), 200, "para assim que publica status válido");

        let start = Instant::now();
        let elapsed = Cell::new(0u64);
        let mut now = || start + Duration::from_millis(elapsed.get());
        let mut sleep = |d: Duration| elapsed.set(elapsed.get() + d.as_millis() as u64);
        let mut results = vec![
            Err(CpuIpcError::NotCreated),
            Ok(CpuReading {
                temp_c: 52.0,
                at_unix_ms: 1_000,
            }),
        ]
        .into_iter();
        let mut read = || results.next().unwrap_or(Err(CpuIpcError::NotCreated));
        assert!(wait_for_published_reading(
            Duration::from_secs(15),
            Duration::from_millis(100),
            &mut read,
            &mut now,
            &mut sleep,
        ));
        assert_eq!(
            elapsed.get(),
            100,
            "Ok na segunda checagem encerra a espera"
        );

        let start = Instant::now();
        let elapsed = Cell::new(0u64);
        let mut now = || start + Duration::from_millis(elapsed.get());
        let mut sleep = |d: Duration| elapsed.set(elapsed.get() + d.as_millis() as u64);
        let calls = Cell::new(0u32);
        let mut read = || {
            calls.set(calls.get() + 1);
            Err(if calls.get() % 2 == 0 {
                CpuIpcError::ReadError
            } else {
                CpuIpcError::DriverMissing
            })
        };
        assert!(!wait_for_published_reading(
            Duration::from_millis(300),
            Duration::from_millis(100),
            &mut read,
            &mut now,
            &mut sleep,
        ));
        assert_eq!(elapsed.get(), 300);
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn is_admin_returns_bool_without_panicking() {
        let is_admin: bool = super::is_admin();
        let _ = is_admin;
    }

    #[test]
    fn setup_log_appends_stage_and_exit_lines_inside_config_dir() {
        let root = temp_dir("log");
        append_setup_log(&root, "mode=install stage=checking");
        append_setup_log(&root, "mode=install exit=0");
        let content = fs::read_to_string(root.join("logs").join("setup.log")).unwrap();
        assert!(content.contains("mode=install stage=checking"));
        assert!(content.contains("mode=install exit=0"));
        assert_eq!(content.lines().count(), 2);
        let _ = fs::remove_dir_all(&root);
    }
}
