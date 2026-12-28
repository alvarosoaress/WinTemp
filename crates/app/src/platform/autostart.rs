//! Início com o Windows: valor em `HKCU\...\Run` e estado efetivo considerando
//! `StartupApproved\Run` (o Gerenciador de Tarefas desabilita a entrada com o
//! primeiro byte ímpar).

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use monitor_core::config::Config;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::PCWSTR;

/// Chave `Run` do usuário atual.
pub const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Chave onde o Windows guarda o estado habilitado/desabilitado da inicialização.
pub const STARTUP_APPROVED_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
/// Nome do valor gravado nas duas chaves.
pub const VALUE_NAME: &str = "MonitorDeBarra";
/// Argumento que inicia o app em segundo plano sem abrir o painel.
pub const AUTOSTART_FLAG: &str = "--autostart";

/// Erro de leitura/gravação do registro ou de estado inválido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutostartError {
    message: String,
}

impl AutostartError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for AutostartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AutostartError {}

impl From<windows::core::Error> for AutostartError {
    fn from(error: windows::core::Error) -> Self {
        Self::new(error.to_string())
    }
}

/// Acesso ao registro usado pelo autostart (real em produção, falso nos testes).
pub trait RegistryOps {
    fn read_run_value(&self, name: &str) -> Option<String>;
    fn write_run_value(&self, name: &str, value: &str) -> Result<(), AutostartError>;
    fn delete_run_value(&self, name: &str) -> Result<(), AutostartError>;
    fn read_startup_approved(&self, name: &str) -> Option<Vec<u8>>;
    fn delete_startup_approved(&self, name: &str) -> Result<(), AutostartError>;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Linha de comando gravada em `Run`.
///
/// Caminhos com espaços ficam entre aspas; a flag `--autostart` vem sempre no fim.
pub fn command_line(exe_path: &Path) -> String {
    let exe = exe_path.display().to_string();
    if exe.contains(' ') {
        format!("\"{exe}\" {AUTOSTART_FLAG}")
    } else {
        format!("{exe} {AUTOSTART_FLAG}")
    }
}

/// Diz se o primeiro byte de `StartupApproved` marca a entrada como desabilitada.
///
/// O Windows grava valores como `0x02`/`0x06` quando habilitado e `0x03`/`0x07`
/// quando o usuário desabilita pelo Gerenciador de Tarefas; o bit menos
/// significativo do primeiro byte é o sinal de desabilitado.
pub fn startup_approved_is_disabled(bytes: Option<&[u8]>) -> bool {
    bytes
        .and_then(|bytes| bytes.first())
        .is_some_and(|first| first & 1 == 1)
}

/// Ajusta `config.startup.with_windows` ao estado efetivo do registro.
///
/// Devolve `true` quando o campo mudou.
pub fn reconcile_startup(config: &mut Config, effective: bool) -> bool {
    let changed = config.startup.with_windows != effective;
    config.startup.with_windows = effective;
    changed
}

fn same_exe_path(value: &str, exe_path: &Path) -> bool {
    let expected = exe_path.to_string_lossy();
    value
        .replace('/', "\\")
        .eq_ignore_ascii_case(&expected.replace('/', "\\"))
}

fn run_value_matches(value: &str, exe_path: &Path) -> bool {
    let suffix = format!(" {AUTOSTART_FLAG}");
    let Some(rest) = value.strip_suffix(&suffix) else {
        return false;
    };
    let exe = if let Some(inner) = rest.strip_prefix('"') {
        let Some(inner) = inner.strip_suffix('"') else {
            return false;
        };
        inner
    } else {
        rest
    };
    if exe.contains('"') {
        return false;
    }
    same_exe_path(exe, exe_path)
}

/// Diz se o app está habilitado para iniciar com o Windows, usando `ops`.
///
/// Verdadeiro só quando o valor em `Run` aponta para `exe_path` com ` --autostart`
/// e `StartupApproved\Run\MonitorDeBarra` não está marcado como desabilitado.
pub fn is_enabled_with_ops(ops: &dyn RegistryOps, exe_path: &Path) -> bool {
    let Some(value) = ops.read_run_value(VALUE_NAME) else {
        return false;
    };
    if !run_value_matches(&value, exe_path) {
        return false;
    }
    !startup_approved_is_disabled(ops.read_startup_approved(VALUE_NAME).as_deref())
}

/// Liga ou desliga o início com o Windows, usando `ops`.
///
/// Ligar grava o valor em `Run` e apaga `StartupApproved`; desligar apaga os dois.
pub fn set_with_ops(
    ops: &dyn RegistryOps,
    enabled: bool,
    exe_path: &Path,
) -> Result<(), AutostartError> {
    if enabled {
        ops.write_run_value(VALUE_NAME, &command_line(exe_path))?;
        ops.delete_startup_approved(VALUE_NAME)?;
    } else {
        let run = ops.delete_run_value(VALUE_NAME);
        let approved = ops.delete_startup_approved(VALUE_NAME);
        run?;
        approved?;
    }
    Ok(())
}

fn with_default_ops<T>(f: impl FnOnce(&dyn RegistryOps) -> T) -> T {
    if crate::is_fake_mode() {
        // Modo fake nunca toca o registro real: usa o registro em memória do processo.
        let ops = FakeRegistryOps::shared();
        f(&ops)
    } else {
        f(&WinRegistryOps)
    }
}

/// Estado efetivo do início com o Windows para o executável atual.
pub fn is_enabled(exe_path: &Path) -> bool {
    with_default_ops(|ops| is_enabled_with_ops(ops, exe_path))
}

/// Liga ou desliga o início com o Windows para o executável atual.
pub fn set(enabled: bool, exe_path: &Path) -> Result<(), AutostartError> {
    with_default_ops(|ops| set_with_ops(ops, enabled, exe_path))
}

fn query_raw(root: HKEY, subkey: &str, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let subkey_wide = wide(subkey);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(subkey_wide.as_ptr()),
            None,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if status.is_err() {
        return None;
    }
    let name_wide = wide(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut size: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name_wide.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
    };
    if status.is_err() || size == 0 {
        let _ = unsafe { RegCloseKey(key) };
        return None;
    }
    let mut data = vec![0u8; size as usize];
    let status = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name_wide.as_ptr()),
            None,
            Some(&mut kind),
            Some(data.as_mut_ptr()),
            Some(&mut size),
        )
    };
    let _ = unsafe { RegCloseKey(key) };
    if status.is_err() {
        return None;
    }
    data.truncate(size as usize);
    Some((kind, data))
}

fn delete_value(root: HKEY, subkey: &str, name: &str) -> Result<(), AutostartError> {
    let subkey_wide = wide(subkey);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(subkey_wide.as_ptr()),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if status.is_err() {
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        return Err(AutostartError::new(format!(
            "não foi possível abrir a chave do registro para remover {name}: {}",
            windows::core::Error::from(status)
        )));
    }
    let name_wide = wide(name);
    let status = unsafe { RegDeleteValueW(key, PCWSTR(name_wide.as_ptr())) };
    let _ = unsafe { RegCloseKey(key) };
    if status.is_err() && status != ERROR_FILE_NOT_FOUND {
        return Err(AutostartError::new(format!(
            "não foi possível remover {name} do registro: {}",
            windows::core::Error::from(status)
        )));
    }
    Ok(())
}

/// Implementação real sobre `HKCU`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WinRegistryOps;

impl RegistryOps for WinRegistryOps {
    fn read_run_value(&self, name: &str) -> Option<String> {
        let (kind, data) = query_raw(HKEY_CURRENT_USER, RUN_KEY, name)?;
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return None;
        }
        let mut units: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        while units.last() == Some(&0) {
            units.pop();
        }
        if units.is_empty() {
            return None;
        }
        Some(String::from_utf16_lossy(&units))
    }

    fn write_run_value(&self, name: &str, value: &str) -> Result<(), AutostartError> {
        let subkey_wide = wide(RUN_KEY);
        let mut key = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_wide.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                None,
                &mut key,
                None,
            )
        };
        if status.is_err() {
            return Err(AutostartError::new(format!(
                "não foi possível abrir a chave Run: {}",
                windows::core::Error::from(status)
            )));
        }
        let data: Vec<u8> = value
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        let name_wide = wide(name);
        let status =
            unsafe { RegSetValueExW(key, PCWSTR(name_wide.as_ptr()), None, REG_SZ, Some(&data)) };
        let _ = unsafe { RegCloseKey(key) };
        if status.is_err() {
            return Err(AutostartError::new(format!(
                "não foi possível gravar {name} em Run: {}",
                windows::core::Error::from(status)
            )));
        }
        Ok(())
    }

    fn delete_run_value(&self, name: &str) -> Result<(), AutostartError> {
        delete_value(HKEY_CURRENT_USER, RUN_KEY, name)
    }

    fn read_startup_approved(&self, name: &str) -> Option<Vec<u8>> {
        let (kind, data) = query_raw(HKEY_CURRENT_USER, STARTUP_APPROVED_KEY, name)?;
        if kind != REG_BINARY && kind != REG_VALUE_TYPE(0) {
            return None;
        }
        Some(data)
    }

    fn delete_startup_approved(&self, name: &str) -> Result<(), AutostartError> {
        delete_value(HKEY_CURRENT_USER, STARTUP_APPROVED_KEY, name)
    }
}

#[derive(Debug, Default)]
struct FakeRegistryState {
    run: BTreeMap<String, String>,
    startup_approved: BTreeMap<String, Vec<u8>>,
    fail: Option<String>,
}

/// Registro em memória para testes e para `MONITOR_DE_BARRA_FAKE=1` (nunca toca `HKCU`).
#[derive(Debug, Clone, Default)]
pub struct FakeRegistryOps {
    state: Arc<Mutex<FakeRegistryState>>,
}

impl FakeRegistryOps {
    pub fn new() -> Self {
        Self::default()
    }

    /// Instância compartilhada do processo, usada no modo fake.
    pub fn shared() -> Self {
        static SHARED: OnceLock<FakeRegistryOps> = OnceLock::new();
        SHARED.get_or_init(Self::new).clone()
    }

    /// Registro falso cujas escritas e remoções falham com `message`.
    pub fn failing(message: impl Into<String>) -> Self {
        let ops = Self::new();
        ops.lock().fail = Some(message.into());
        ops
    }

    fn lock(&self) -> MutexGuard<'_, FakeRegistryState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Define diretamente o valor de `Run` (ou remove com `None`).
    pub fn set_run(&self, name: &str, value: Option<&str>) {
        let mut state = self.lock();
        match value {
            Some(value) => {
                state.run.insert(name.to_string(), value.to_string());
            }
            None => {
                state.run.remove(name);
            }
        }
    }

    /// Define diretamente o valor binário de `StartupApproved` (ou remove com `None`).
    pub fn set_startup_approved(&self, name: &str, bytes: Option<&[u8]>) {
        let mut state = self.lock();
        match bytes {
            Some(bytes) => {
                state
                    .startup_approved
                    .insert(name.to_string(), bytes.to_vec());
            }
            None => {
                state.startup_approved.remove(name);
            }
        }
    }

    fn check_writable(state: &FakeRegistryState) -> Result<(), AutostartError> {
        match &state.fail {
            Some(message) => Err(AutostartError::new(message.clone())),
            None => Ok(()),
        }
    }
}

impl RegistryOps for FakeRegistryOps {
    fn read_run_value(&self, name: &str) -> Option<String> {
        self.lock().run.get(name).cloned()
    }

    fn write_run_value(&self, name: &str, value: &str) -> Result<(), AutostartError> {
        let mut state = self.lock();
        Self::check_writable(&state)?;
        state.run.insert(name.to_string(), value.to_string());
        Ok(())
    }

    fn delete_run_value(&self, name: &str) -> Result<(), AutostartError> {
        let mut state = self.lock();
        Self::check_writable(&state)?;
        state.run.remove(name);
        Ok(())
    }

    fn read_startup_approved(&self, name: &str) -> Option<Vec<u8>> {
        self.lock().startup_approved.get(name).cloned()
    }

    fn delete_startup_approved(&self, name: &str) -> Result<(), AutostartError> {
        let mut state = self.lock();
        Self::check_writable(&state)?;
        state.startup_approved.remove(name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe_with_spaces() -> std::path::PathBuf {
        std::path::PathBuf::from(r"C:\Program Files\Monitor de Barra\monitor-de-barra.exe")
    }

    fn exe_plain() -> std::path::PathBuf {
        std::path::PathBuf::from(r"C:\Apps\monitor-de-barra\monitor-de-barra.exe")
    }

    #[test]
    fn command_line_quotes_paths_with_spaces_and_appends_flag() {
        assert_eq!(
            command_line(&exe_with_spaces()),
            r#""C:\Program Files\Monitor de Barra\monitor-de-barra.exe" --autostart"#
        );
        assert_eq!(
            command_line(&exe_plain()),
            r"C:\Apps\monitor-de-barra\monitor-de-barra.exe --autostart"
        );
    }

    #[test]
    fn is_enabled_accepts_only_effective_path_with_flag() {
        let ops = FakeRegistryOps::new();
        let exe = exe_with_spaces();
        ops.set_run(VALUE_NAME, Some(&command_line(&exe)));
        assert!(is_enabled_with_ops(&ops, &exe));

        // Caminho sem espaços também funciona sem aspas.
        let plain = FakeRegistryOps::new();
        plain.set_run(VALUE_NAME, Some(&command_line(&exe_plain())));
        assert!(is_enabled_with_ops(&plain, &exe_plain()));

        // Caminho com barras para frente e caixa diferente continua sendo o mesmo arquivo.
        let slashes = FakeRegistryOps::new();
        slashes.set_run(
            VALUE_NAME,
            Some(r#"c:/apps/monitor-de-barra/monitor-de-barra.exe --autostart"#),
        );
        assert!(is_enabled_with_ops(&slashes, &exe_plain()));

        // Valor ausente.
        assert!(!is_enabled_with_ops(&FakeRegistryOps::new(), &exe));

        // Caminho diferente.
        let other = FakeRegistryOps::new();
        other.set_run(
            VALUE_NAME,
            Some(&command_line(Path::new(r"C:\Outro\monitor-de-barra.exe"))),
        );
        assert!(!is_enabled_with_ops(&other, &exe));

        // Sem a flag.
        let no_flag = FakeRegistryOps::new();
        no_flag.set_run(VALUE_NAME, Some(&format!("\"{}\"", exe.display())));
        assert!(!is_enabled_with_ops(&no_flag, &exe));

        // Argumentos extras além da flag.
        let extra = FakeRegistryOps::new();
        extra.set_run(VALUE_NAME, Some(&format!("{} --extra", command_line(&exe))));
        assert!(!is_enabled_with_ops(&extra, &exe));

        // Flag no lugar errado.
        let prefix = FakeRegistryOps::new();
        prefix.set_run(
            VALUE_NAME,
            Some(&format!("--autostart \"{}\"", exe.display())),
        );
        assert!(!is_enabled_with_ops(&prefix, &exe));

        // Valor com espaços extras no fim.
        let trailing = FakeRegistryOps::new();
        trailing.set_run(VALUE_NAME, Some(&format!("{} ", command_line(&exe))));
        assert!(!is_enabled_with_ops(&trailing, &exe));

        // Aspas abertas sem fechar são recusadas.
        let unbalanced = FakeRegistryOps::new();
        unbalanced.set_run(
            VALUE_NAME,
            Some(&format!("\"{} --autostart", exe.display())),
        );
        assert!(!is_enabled_with_ops(&unbalanced, &exe));
    }

    #[test]
    fn startup_approved_disabled_decisions() {
        assert!(!startup_approved_is_disabled(None));
        assert!(!startup_approved_is_disabled(Some(&[])));
        assert!(!startup_approved_is_disabled(Some(&[0x02, 0, 0, 0])));
        assert!(!startup_approved_is_disabled(Some(&[0x06, 0, 0, 0])));
        assert!(!startup_approved_is_disabled(Some(&[0x00, 0, 0, 0])));
        assert!(startup_approved_is_disabled(Some(&[0x03, 0, 0, 0])));
        assert!(startup_approved_is_disabled(Some(&[0x07, 0, 0, 0])));
        assert!(startup_approved_is_disabled(Some(&[0x03])));
        assert!(startup_approved_is_disabled(Some(&[0x01, 0x02])));
    }

    #[test]
    fn is_enabled_false_when_startup_approved_is_odd_even_with_run_value() {
        let ops = FakeRegistryOps::new();
        let exe = exe_with_spaces();
        ops.set_run(VALUE_NAME, Some(&command_line(&exe)));
        ops.set_startup_approved(VALUE_NAME, Some(&[0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!is_enabled_with_ops(&ops, &exe));

        // Byte par: habilitado.
        ops.set_startup_approved(VALUE_NAME, Some(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(is_enabled_with_ops(&ops, &exe));
    }

    #[test]
    fn set_true_writes_run_and_clears_startup_approved() {
        let ops = FakeRegistryOps::new();
        let exe = exe_with_spaces();
        ops.set_run(VALUE_NAME, Some(r"C:\Antigo\monitor-de-barra.exe"));
        ops.set_startup_approved(VALUE_NAME, Some(&[0x03, 0, 0, 0]));

        set_with_ops(&ops, true, &exe).expect("set(true)");
        assert_eq!(
            ops.read_run_value(VALUE_NAME).as_deref(),
            Some(command_line(&exe).as_str())
        );
        assert_eq!(ops.read_startup_approved(VALUE_NAME), None);
        assert!(is_enabled_with_ops(&ops, &exe));
    }

    #[test]
    fn set_false_deletes_run_and_startup_approved() {
        let ops = FakeRegistryOps::new();
        let exe = exe_with_spaces();
        set_with_ops(&ops, true, &exe).expect("set(true)");
        assert!(is_enabled_with_ops(&ops, &exe));

        set_with_ops(&ops, false, &exe).expect("set(false)");
        assert_eq!(ops.read_run_value(VALUE_NAME), None);
        assert_eq!(ops.read_startup_approved(VALUE_NAME), None);
        assert!(!is_enabled_with_ops(&ops, &exe));

        // Desligar de novo (valores já ausentes) continua Ok.
        set_with_ops(&ops, false, &exe).expect("set(false) idempotente");
    }

    #[test]
    fn set_false_clears_startup_approved_even_when_run_was_missing() {
        let ops = FakeRegistryOps::new();
        let exe = exe_plain();
        ops.set_startup_approved(VALUE_NAME, Some(&[0x03, 0, 0, 0]));
        set_with_ops(&ops, false, &exe).expect("set(false)");
        assert_eq!(ops.read_startup_approved(VALUE_NAME), None);
        assert_eq!(ops.read_run_value(VALUE_NAME), None);
    }

    #[test]
    fn failing_registry_ops_propagates_error() {
        let ops = FakeRegistryOps::failing("acesso negado ao registro");
        let exe = exe_plain();
        let error = set_with_ops(&ops, true, &exe).unwrap_err();
        assert!(error.to_string().contains("acesso negado ao registro"));
        let error = set_with_ops(&ops, false, &exe).unwrap_err();
        assert!(error.to_string().contains("acesso negado ao registro"));
    }

    #[test]
    fn reconcile_startup_adjusts_config_field() {
        let mut config = Config::default();
        assert!(!config.startup.with_windows);
        // Config ligado, mas registro não aponta para este exe: desliga e avisa mudança.
        config.startup.with_windows = true;
        assert!(reconcile_startup(&mut config, false));
        assert!(!config.startup.with_windows);
        // Já desligado e registro desligado: nada muda.
        assert!(!reconcile_startup(&mut config, false));
        assert!(!config.startup.with_windows);
        // Registro ligado, config desligado: sincroniza para ligado.
        assert!(reconcile_startup(&mut config, true));
        assert!(config.startup.with_windows);
        // Já ligado e registro ligado: nada muda.
        assert!(!reconcile_startup(&mut config, true));
        assert!(config.startup.with_windows);
    }
}
