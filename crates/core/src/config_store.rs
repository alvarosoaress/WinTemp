//! Persistência da configuração em `config.json`.
//!
//! Usa só `std::fs` e `serde_json`. A gravação é atômica: escreve e sincroniza
//! `config.json.tmp`, guarda a versão anterior válida em `config.json.bak` e só
//! então troca o arquivo principal. Um arquivo de schema futuro nunca é
//! sobrescrito. Sempre que um `config.json` corrompido é detectado, na carga ou
//! antes de um `save`, os bytes originais são preservados em
//! `config.corrompido-<timestamp em ms>.json`. Se a preservação falhar, o
//! arquivo corrompido não é sobrescrito.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{CURRENT_SCHEMA, Config, ConfigError};
use crate::i18n::{Language, fill, strings};

const CONFIG_FILE: &str = "config.json";
const TMP_FILE: &str = "config.json.tmp";
const BACKUP_FILE: &str = "config.json.bak";
const QUARANTINE_PREFIX: &str = "config.corrompido-";

/// Resultado de [`ConfigStore::load`]: a configuração utilizável e o que houve.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigLoad {
    pub config: Config,
    pub status: LoadStatus,
}

/// Como a configuração foi obtida na carga.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    /// Arquivo principal ausente (primeira execução) ou lido com sucesso.
    Normal,
    /// Principal inválido ou ausente; a última cópia boa veio do `.bak`.
    ///
    /// Se o principal estava corrompido, os bytes originais foram preservados
    /// em `config.corrompido-<timestamp em ms>.json` antes da restauração. Se a
    /// preservação falhar, o principal corrompido não é sobrescrito.
    FromBackup,
    /// Nada aproveitável: valem os padrões. O principal corrompido foi movido
    /// (ou copiado) para `quarantined`. Se a preservação falhar, o original
    /// permanece em `config.json` e o próximo `save` só o sobrescreve depois de
    /// conseguir preservá-lo.
    DefaultsAfterCorruption { quarantined: PathBuf },
    /// O arquivo é de um schema mais novo que o suportado; foi lido, não alterado.
    FutureVersion,
}

/// Falha ao gravar a configuração.
#[derive(Debug)]
pub enum StoreError {
    Io(io::Error),
    InvalidConfig(ConfigError),
    /// O arquivo em disco ou o config recebido é de uma versão futura.
    FutureVersion {
        found: u32,
        supported: u32,
    },
    /// O `config.json` em disco está corrompido e não pôde ser preservado em
    /// quarentena; a gravação foi abortada sem tocar no arquivo original.
    QuarantineFailed {
        path: PathBuf,
        source: io::Error,
    },
    Serialize(serde_json::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "não foi possível gravar a configuração: {err}"),
            Self::InvalidConfig(err) => write!(f, "configuração inválida: {err}"),
            Self::FutureVersion { found, supported } => write!(
                f,
                "a configuração em disco é da versão {found}, mais nova que a suportada ({supported}); nada foi sobrescrito"
            ),
            Self::QuarantineFailed { path, source } => write!(
                f,
                "não foi possível preservar o config.json corrompido em {}: {source}; o arquivo original não foi sobrescrito",
                path.display()
            ),
            Self::Serialize(err) => write!(f, "não foi possível serializar a configuração: {err}"),
        }
    }
}

impl StoreError {
    /// Mensagem no idioma da interface, preservando o erro de origem.
    pub fn localized(&self, language: Language) -> String {
        let t = strings(language);
        match self {
            Self::Io(err) => fill(t.store_io, &[("error", &err.to_string())]),
            Self::InvalidConfig(err) => fill(
                t.store_invalid_config,
                &[("error", &err.localized(language))],
            ),
            Self::FutureVersion { found, supported } => fill(
                t.store_future_version,
                &[
                    ("found", &found.to_string()),
                    ("supported", &supported.to_string()),
                ],
            ),
            Self::QuarantineFailed { path, source } => fill(
                t.store_quarantine_failed,
                &[
                    ("path", &path.display().to_string()),
                    ("source", &source.to_string()),
                ],
            ),
            Self::Serialize(err) => fill(t.store_serialize, &[("error", &err.to_string())]),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::InvalidConfig(err) => Some(err),
            Self::Serialize(err) => Some(err),
            Self::QuarantineFailed { source, .. } => Some(source),
            Self::FutureVersion { .. } => None,
        }
    }
}

impl From<io::Error> for StoreError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<ConfigError> for StoreError {
    fn from(err: ConfigError) -> Self {
        Self::InvalidConfig(err)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(err: serde_json::Error) -> Self {
        Self::Serialize(err)
    }
}

/// Leitura e gravação de `config.json` dentro de um diretório.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    dir: PathBuf,
    /// Failpoint de teste: simula falha de preservação do principal corrompido.
    #[cfg(test)]
    fail_quarantine: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl ConfigStore {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            #[cfg(test)]
            fail_quarantine: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    fn main_path(&self) -> PathBuf {
        self.dir.join(CONFIG_FILE)
    }

    fn tmp_path(&self) -> PathBuf {
        self.dir.join(TMP_FILE)
    }

    fn backup_path(&self) -> PathBuf {
        self.dir.join(BACKUP_FILE)
    }

    /// Carrega a configuração, recuperando do backup ou colocando em quarentena
    /// quando necessário. Nunca apaga o conteúdo original de um arquivo inválido.
    pub fn load(&self) -> ConfigLoad {
        match read_config_file(&self.main_path()) {
            FileRead::Valid(config) => ConfigLoad {
                config,
                status: LoadStatus::Normal,
            },
            FileRead::Future(config) => ConfigLoad {
                config,
                status: LoadStatus::FutureVersion,
            },
            FileRead::Corrupt => self.recover_from_corruption(),
            FileRead::Missing => match read_config_file(&self.backup_path()) {
                FileRead::Valid(config) => {
                    // Principal sumiu, mas há backup bom: restaura sem tocar no .bak.
                    let _ = self.write_atomic(&config, false);
                    ConfigLoad {
                        config,
                        status: LoadStatus::FromBackup,
                    }
                }
                FileRead::Future(config) => ConfigLoad {
                    config,
                    status: LoadStatus::FutureVersion,
                },
                FileRead::Corrupt | FileRead::Missing => ConfigLoad {
                    config: Config::default(),
                    status: LoadStatus::Normal,
                },
            },
        }
    }

    fn recover_from_corruption(&self) -> ConfigLoad {
        match read_config_file(&self.backup_path()) {
            FileRead::Valid(config) => {
                // Preserva os bytes do principal corrompido antes de restaurar.
                // Se nem renomear nem copiar funcionar, o principal fica intacto.
                if self.quarantine_primary().is_ok() {
                    let _ = self.write_atomic(&config, false);
                }
                ConfigLoad {
                    config,
                    status: LoadStatus::FromBackup,
                }
            }
            FileRead::Future(config) => ConfigLoad {
                config,
                status: LoadStatus::FutureVersion,
            },
            FileRead::Corrupt | FileRead::Missing => {
                let quarantined = match self.quarantine_primary() {
                    Ok(path) | Err((path, _)) => path,
                };
                ConfigLoad {
                    config: Config::default(),
                    status: LoadStatus::DefaultsAfterCorruption { quarantined },
                }
            }
        }
    }

    /// Grava a configuração de forma atômica.
    ///
    /// Recusa config inválido, config de schema futuro e qualquer tentativa de
    /// sobrescrever um `config.json` de schema futuro. Um principal corrompido
    /// é colocado em quarentena antes da troca; se não puder ser preservado, o
    /// `save` falha com [`StoreError::QuarantineFailed`] sem tocar no arquivo.
    /// Em qualquer falha, o principal anterior permanece intacto.
    pub fn save(&self, config: &Config) -> Result<(), StoreError> {
        if config.schema_version > CURRENT_SCHEMA {
            return Err(StoreError::FutureVersion {
                found: config.schema_version,
                supported: CURRENT_SCHEMA,
            });
        }
        let mut candidate = config.clone();
        if candidate.schema_version < CURRENT_SCHEMA {
            candidate.schema_version = CURRENT_SCHEMA;
        }
        candidate.validate().map_err(StoreError::InvalidConfig)?;

        match read_config_file(&self.main_path()) {
            FileRead::Future(on_disk) => Err(StoreError::FutureVersion {
                found: on_disk.schema_version,
                supported: CURRENT_SCHEMA,
            }),
            FileRead::Corrupt => {
                // Nunca sobrescreve um principal corrompido sem preservar os bytes.
                self.quarantine_primary()
                    .map_err(|(path, source)| StoreError::QuarantineFailed { path, source })?;
                self.write_atomic(&candidate, true)
            }
            FileRead::Missing | FileRead::Valid(_) => self.write_atomic(&candidate, true),
        }
    }

    /// Preserva o `config.json` corrompido em `config.corrompido-<ts>.json`.
    ///
    /// Tenta primeiro mover o arquivo. Se o rename falhar (por exemplo, com o
    /// arquivo aberto por outro processo), copia os bytes para um arquivo novo
    /// e sincroniza. Em erro devolve o caminho pretendido e o motivo; nesse
    /// caso nenhum byte do principal foi alterado.
    fn quarantine_primary(&self) -> Result<PathBuf, (PathBuf, io::Error)> {
        #[cfg(test)]
        if self
            .fail_quarantine
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            let intended = self.quarantine_path();
            return Err((
                intended,
                io::Error::other("falha de quarentena simulada pelo teste"),
            ));
        }

        let main = self.main_path();
        let target = self.quarantine_path();
        match fs::rename(&main, &target) {
            Ok(()) => Ok(target),
            Err(rename_error) => {
                let bytes = fs::read(&main).map_err(|read_error| {
                    (
                        target.clone(),
                        io::Error::new(
                            read_error.kind(),
                            format!("rename: {rename_error}; leitura: {read_error}"),
                        ),
                    )
                })?;
                write_new_synced(&target, &bytes).map_err(|copy_error| {
                    (
                        target.clone(),
                        io::Error::new(
                            copy_error.kind(),
                            format!("rename: {rename_error}; cópia: {copy_error}"),
                        ),
                    )
                })?;
                // Cópia garantida em disco: remover o principal é melhor esforço.
                let _ = fs::remove_file(&main);
                Ok(target)
            }
        }
    }

    fn write_atomic(&self, config: &Config, rotate_backup: bool) -> Result<(), StoreError> {
        fs::create_dir_all(&self.dir)?;
        let bytes = serialize_config(config)?;
        let tmp = self.tmp_path();
        write_synced(&tmp, &bytes).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })?;

        if rotate_backup {
            let main = self.main_path();
            if let Ok(previous) = fs::read(&main) {
                // Só promove a versão anterior a backup se ela for um config válido;
                // um principal corrompido não pode destruir o último .bak bom.
                if matches!(parse_config_bytes(&previous), FileRead::Valid(_))
                    && let Err(err) = write_synced(&self.backup_path(), &previous)
                {
                    let _ = fs::remove_file(&tmp);
                    return Err(err.into());
                }
            }
        }

        let main = self.main_path();
        match fs::rename(&tmp, &main) {
            Ok(()) => Ok(()),
            Err(first_error) => {
                if !main.exists() {
                    let _ = fs::remove_file(&tmp);
                    return Err(first_error.into());
                }
                // O .tmp já está sincronizado e o .bak guarda a versão anterior:
                // remove o destino e tenta a troca uma vez.
                if let Err(err) = fs::remove_file(&main) {
                    let _ = fs::remove_file(&tmp);
                    return Err(err.into());
                }
                match fs::rename(&tmp, &main) {
                    Ok(()) => Ok(()),
                    Err(second_error) => {
                        let _ = fs::remove_file(&tmp);
                        Err(second_error.into())
                    }
                }
            }
        }
    }

    fn quarantine_path(&self) -> PathBuf {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis())
            .unwrap_or(0);
        let candidate = self.dir.join(format!("{QUARANTINE_PREFIX}{millis}.json"));
        if !candidate.exists() {
            return candidate;
        }
        let mut suffix = 1u32;
        loop {
            let path = self
                .dir
                .join(format!("{QUARANTINE_PREFIX}{millis}-{suffix}.json"));
            if !path.exists() {
                return path;
            }
            suffix += 1;
        }
    }
}

enum FileRead {
    Missing,
    Valid(Config),
    Future(Config),
    Corrupt,
}

fn read_config_file(path: &Path) -> FileRead {
    match fs::read(path) {
        Ok(bytes) => parse_config_bytes(&bytes),
        Err(err) if err.kind() == io::ErrorKind::NotFound => FileRead::Missing,
        Err(_) => FileRead::Corrupt,
    }
}

fn parse_config_bytes(bytes: &[u8]) -> FileRead {
    let value: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(_) => return FileRead::Corrupt,
    };

    let declared_version = value.get("schema_version").and_then(|v| v.as_u64());
    if let Some(version) = declared_version {
        if version > u64::from(CURRENT_SCHEMA) {
            let found = u32::try_from(version).unwrap_or(u32::MAX);
            // Mesmo que o restante não case com o schema atual, a versão futura
            // é reconhecida e o arquivo fica intocado.
            let config = match serde_json::from_value::<Config>(value) {
                Ok(mut config) => {
                    config.schema_version = found;
                    config
                }
                Err(_) => Config {
                    schema_version: found,
                    ..Config::default()
                },
            };
            return FileRead::Future(config);
        }
        if version != u64::from(CURRENT_SCHEMA) {
            return FileRead::Corrupt;
        }
    }

    match serde_json::from_value::<Config>(value) {
        Ok(mut config) => {
            if config.schema_version > CURRENT_SCHEMA {
                return FileRead::Future(config);
            }
            if config.schema_version != CURRENT_SCHEMA {
                return FileRead::Corrupt;
            }
            match config.validate() {
                Ok(()) => FileRead::Valid(config),
                Err(_) => FileRead::Corrupt,
            }
        }
        Err(_) => FileRead::Corrupt,
    }
}

fn serialize_config(config: &Config) -> Result<Vec<u8>, StoreError> {
    let mut bytes = serde_json::to_vec_pretty(config).map_err(StoreError::Serialize)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Cria um arquivo novo sem sobrescrever um existente, grava e sincroniza.
fn write_new_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    if result.is_err() {
        drop(file);
        let _ = fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        CURRENT_SCHEMA, Config, ConfigError, CpuIconChoice, FallbackIconMode, GpuIconChoice,
        IconConfig, LocationSetting, Place, PlaceSource, Theme, TrayMode, WeatherIconChoice,
    };
    use crate::domain::IndicatorKind;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "monitor-core-test-{}-{n}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn store(&self) -> ConfigStore {
            ConfigStore::new(self.0.clone())
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn quarantine_files(dir: &TempDir) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with("config.corrompido-") && name.ends_with(".json")
                    })
            })
            .collect();
        files.sort();
        files
    }

    fn fail_quarantine(store: &ConfigStore) {
        store.fail_quarantine.store(true, Ordering::SeqCst);
    }

    fn sample_config() -> Config {
        let mut cfg = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        cfg.refresh.sensors_secs = 10;
        cfg.refresh.weather_mins = 15;
        cfg.indicators.order = vec![
            IndicatorKind::Weather,
            IndicatorKind::Gpu,
            IndicatorKind::Cpu,
        ];
        cfg.indicators.set_visible(IndicatorKind::Cpu, false);
        cfg.weather.location = LocationSetting::Manual {
            place: Place {
                name: "São Paulo".to_string(),
                admin1: Some("São Paulo".to_string()),
                country_code: Some("BR".to_string()),
                latitude: -23.55,
                longitude: -46.63,
                timezone: Some("America/Sao_Paulo".to_string()),
                source: PlaceSource::Manual,
            },
        };
        cfg.tray.mode = TrayMode::TrayOnly;
        cfg.tray.fallback_icon_mode = FallbackIconMode::Single;
        cfg.startup.with_windows = true;
        cfg.icons = IconConfig {
            gpu: GpuIconChoice::Fan,
            cpu: CpuIconChoice::Circuit,
            weather: WeatherIconChoice::None,
        };
        cfg
    }

    #[test]
    fn legacy_config_without_icons_loads_defaults_and_resaves() {
        let dir = TempDir::new();
        let store = dir.store();
        fs::write(
            dir.file("config.json"),
            r#"{"schema_version":1,"theme":"dark"}"#,
        )
        .unwrap();

        let load = store.load();
        assert_eq!(load.status, LoadStatus::Normal);
        assert_eq!(load.config.theme, Theme::Dark);
        assert_eq!(load.config.icons, IconConfig::default());

        store.save(&load.config).unwrap();
        let text = fs::read_to_string(dir.file("config.json")).unwrap();
        assert!(text.contains("\"icons\""), "{text}");
        assert_eq!(store.load().config.icons, IconConfig::default());
    }

    #[test]
    fn loads_defaults_when_no_config_exists() {
        let dir = TempDir::new();
        let load = dir.store().load();
        assert_eq!(load.config, Config::default());
        assert_eq!(load.status, LoadStatus::Normal);
        assert!(!dir.file("config.json").exists());
    }

    #[test]
    fn saves_and_reloads_in_temp_dir() {
        let dir = TempDir::new();
        let store = dir.store();
        let cfg = sample_config();

        store.save(&cfg).unwrap();

        let main = dir.file("config.json");
        assert!(main.exists());
        assert!(!dir.file("config.json.tmp").exists());
        assert!(!dir.file("config.json.bak").exists());
        let text = fs::read_to_string(&main).unwrap();
        assert!(text.contains("\"schema_version\": 1"), "{text}");
        assert!(
            text.contains("\"taskbar_preferred\"") || text.contains("\"tray_only\""),
            "{text}"
        );
        assert!(text.ends_with('\n'));

        let load = store.load();
        assert_eq!(load.status, LoadStatus::Normal);
        assert_eq!(load.config, cfg);
    }

    #[test]
    fn first_save_creates_missing_directory() {
        let dir = TempDir::new();
        let nested = dir.file("a").join("b");
        let store = ConfigStore::new(nested.clone());
        store.save(&Config::default()).unwrap();
        assert!(nested.join("config.json").exists());
    }

    #[test]
    fn backup_keeps_previous_version_and_recovers_truncated_primary() {
        let dir = TempDir::new();
        let store = dir.store();

        let first = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        store.save(&first).unwrap();

        let mut second = Config {
            theme: Theme::Light,
            ..Config::default()
        };
        second.refresh.sensors_secs = 2;
        store.save(&second).unwrap();
        assert_eq!(store.load().config, second);
        assert!(dir.file("config.json.bak").exists());

        // Trunca o principal no meio de um JSON.
        let truncated = b"{\"schema_version\": 1, \"theme\": \"li";
        fs::write(dir.file("config.json"), truncated).unwrap();

        let load = store.load();
        assert_eq!(load.status, LoadStatus::FromBackup);
        assert_eq!(load.config, first);

        // Os bytes corrompidos ficam preservados em quarentena, mesmo com o
        // principal restaurado a partir do backup.
        let quarantined = quarantine_files(&dir);
        assert_eq!(quarantined.len(), 1, "{quarantined:?}");
        assert_eq!(fs::read(&quarantined[0]).unwrap(), truncated);

        // O principal é restaurado e a próxima leitura é normal.
        let again = store.load();
        assert_eq!(again.status, LoadStatus::Normal);
        assert_eq!(again.config, first);

        // Um novo save depois da recuperação não estraga o .bak com lixo.
        let third = Config {
            theme: Theme::Light,
            ..Config::default()
        };
        store.save(&third).unwrap();
        fs::write(dir.file("config.json"), b"lixo").unwrap();
        let recovered = store.load();
        assert_eq!(recovered.status, LoadStatus::FromBackup);
        assert_eq!(recovered.config, first);
    }

    #[test]
    fn invalid_json_is_quarantined_and_defaults_are_returned() {
        let dir = TempDir::new();
        let store = dir.store();
        let garbage = b"{ isso nao e json";
        fs::write(dir.file("config.json"), garbage).unwrap();

        let load = store.load();
        assert_eq!(load.config, Config::default());
        match load.status {
            LoadStatus::DefaultsAfterCorruption { quarantined } => {
                assert_eq!(quarantined.parent(), Some(dir.path()));
                let name = quarantined.file_name().unwrap().to_str().unwrap();
                assert!(name.starts_with("config.corrompido-"), "{name}");
                assert!(name.ends_with(".json"), "{name}");
                let stamp: u128 = name
                    .trim_start_matches("config.corrompido-")
                    .trim_end_matches(".json")
                    .parse()
                    .unwrap();
                assert!(
                    stamp > 1_000_000_000_000,
                    "timestamp deveria estar em ms: {stamp}"
                );
                assert_eq!(fs::read(&quarantined).unwrap(), garbage);
            }
            other => panic!("status inesperado: {other:?}"),
        }
        assert!(!dir.file("config.json").exists());
        assert_eq!(store.load().status, LoadStatus::Normal);
    }

    #[test]
    fn invalid_values_are_treated_as_corruption() {
        let dir = TempDir::new();
        let store = dir.store();

        // JSON válido, mas sensors_secs fora do conjunto permitido.
        fs::write(
            dir.file("config.json"),
            br#"{"schema_version":1,"refresh":{"sensors_secs":7,"weather_mins":30}}"#,
        )
        .unwrap();
        let load = store.load();
        match load.status {
            LoadStatus::DefaultsAfterCorruption { quarantined } => assert!(quarantined.exists()),
            other => panic!("status inesperado: {other:?}"),
        }
        assert_eq!(load.config, Config::default());

        // Com backup válido, o backup vence a quarentena.
        let good = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        store.save(&good).unwrap();
        // A primeira gravação depois da quarentena não tem principal anterior;
        // a segunda promove `good` a config.json.bak.
        store.save(&good).unwrap();
        assert!(dir.file("config.json.bak").exists());
        let before_recovery = quarantine_files(&dir);
        let invalid_values =
            br#"{"schema_version":1,"indicators":{"order":["gpu","gpu","weather"]}}"#;
        fs::write(dir.file("config.json"), invalid_values).unwrap();
        let from_backup = store.load();
        assert_eq!(from_backup.status, LoadStatus::FromBackup);
        assert_eq!(from_backup.config, good);
        let after_recovery = quarantine_files(&dir);
        let added: Vec<_> = after_recovery
            .iter()
            .filter(|path| !before_recovery.contains(path))
            .collect();
        assert_eq!(added.len(), 1, "{after_recovery:?}");
        assert_eq!(fs::read(added[0]).unwrap(), invalid_values);
    }

    #[test]
    fn future_schema_loads_read_only_and_save_refuses_to_overwrite() {
        let dir = TempDir::new();
        let store = dir.store();
        let future = Config {
            schema_version: 99,
            theme: Theme::Dark,
            ..Config::default()
        };
        let bytes = serde_json::to_vec_pretty(&future).unwrap();
        fs::write(dir.file("config.json"), &bytes).unwrap();

        let load = store.load();
        assert_eq!(load.status, LoadStatus::FutureVersion);
        assert_eq!(load.config.schema_version, 99);
        assert_eq!(load.config.theme, Theme::Dark);

        let err = store.save(&Config::default()).unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::FutureVersion {
                    found: 99,
                    supported: CURRENT_SCHEMA
                }
            ),
            "{err:?}"
        );
        assert_eq!(fs::read(dir.file("config.json")).unwrap(), bytes);
        assert!(!dir.file("config.json.bak").exists());

        // Um config futuro em memória também não pode ser gravado.
        let empty = TempDir::new();
        let err = empty.store().save(&future).unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::FutureVersion {
                    found: 99,
                    supported: 1
                }
            ),
            "{err:?}"
        );
        assert!(!empty.file("config.json").exists());
    }

    #[test]
    fn future_schema_that_no_longer_parses_is_still_reported_as_future() {
        let dir = TempDir::new();
        fs::write(
            dir.file("config.json"),
            br#"{"schema_version": 99, "theme": "neon"}"#,
        )
        .unwrap();
        let load = dir.store().load();
        assert_eq!(load.status, LoadStatus::FutureVersion);
        assert_eq!(load.config.schema_version, 99);
        assert!(dir.file("config.json").exists());

        let err = dir.store().save(&Config::default()).unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::FutureVersion {
                    found: 99,
                    supported: CURRENT_SCHEMA
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn save_rejects_invalid_config_without_writing() {
        let dir = TempDir::new();
        let store = dir.store();
        let mut cfg = Config::default();
        cfg.refresh.sensors_secs = 3;
        let err = store.save(&cfg).unwrap_err();
        assert!(
            matches!(
                err,
                StoreError::InvalidConfig(ConfigError::InvalidSensorsInterval(3))
            ),
            "{err:?}"
        );
        assert!(!dir.file("config.json").exists());
        assert!(!dir.file("config.json.tmp").exists());
    }

    #[test]
    fn failed_save_keeps_previous_config_intact() {
        let dir = TempDir::new();
        let store = dir.store();
        let first = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        store.save(&first).unwrap();

        // Um diretório no lugar do .tmp força a falha ao criar o temporário,
        // simulando disco indisponível ou cheio antes da troca.
        let blocker = dir.file("config.json.tmp");
        fs::create_dir(&blocker).unwrap();
        let second = Config {
            theme: Theme::Light,
            ..Config::default()
        };
        let err = store.save(&second).unwrap_err();
        assert!(matches!(err, StoreError::Io(_)), "{err:?}");
        assert!(blocker.is_dir());

        let load = store.load();
        assert_eq!(load.status, LoadStatus::Normal);
        assert_eq!(load.config, first);
        assert!(!dir.file("config.json.bak").exists());
    }

    #[test]
    fn missing_primary_falls_back_to_backup() {
        let dir = TempDir::new();
        let store = dir.store();
        let first = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        let second = Config {
            theme: Theme::Light,
            ..Config::default()
        };
        store.save(&first).unwrap();
        store.save(&second).unwrap();
        fs::remove_file(dir.file("config.json")).unwrap();

        let load = store.load();
        assert_eq!(load.status, LoadStatus::FromBackup);
        assert_eq!(load.config, first);
        assert!(dir.file("config.json").exists());
        assert_eq!(store.load().status, LoadStatus::Normal);
    }

    #[test]
    fn unpreservable_corrupt_primary_with_backup_is_not_overwritten() {
        let dir = TempDir::new();
        let store = dir.store();
        let first = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        let second = Config {
            theme: Theme::Light,
            ..Config::default()
        };
        store.save(&first).unwrap();
        store.save(&second).unwrap();
        let corrupt = b"isto nao e um config valido";
        fs::write(dir.file("config.json"), corrupt).unwrap();
        let backup_bytes = fs::read(dir.file("config.json.bak")).unwrap();

        // Sem conseguir preservar, a carga usa o backup e não toca no principal.
        fail_quarantine(&store);
        let load = store.load();
        assert_eq!(load.status, LoadStatus::FromBackup);
        assert_eq!(load.config, first);
        assert_eq!(fs::read(dir.file("config.json")).unwrap(), corrupt);
        assert!(quarantine_files(&dir).is_empty());

        // O save se recusa a sobrescrever o principal corrompido sem preservá-lo.
        let err = store.save(&second).unwrap_err();
        assert!(
            matches!(err, StoreError::QuarantineFailed { .. }),
            "{err:?}"
        );
        assert_eq!(fs::read(dir.file("config.json")).unwrap(), corrupt);
        assert_eq!(fs::read(dir.file("config.json.bak")).unwrap(), backup_bytes);
        assert!(quarantine_files(&dir).is_empty());
        assert!(!dir.file("config.json.tmp").exists());

        // Quando a preservação volta a funcionar, o save guarda os bytes e grava.
        store.fail_quarantine.store(false, Ordering::SeqCst);
        store.save(&second).unwrap();
        let quarantined = quarantine_files(&dir);
        assert_eq!(quarantined.len(), 1, "{quarantined:?}");
        assert_eq!(fs::read(&quarantined[0]).unwrap(), corrupt);
        let load = store.load();
        assert_eq!(load.status, LoadStatus::Normal);
        assert_eq!(load.config, second);
    }

    #[test]
    fn unpreservable_corruption_without_backup_is_not_overwritten() {
        let dir = TempDir::new();
        let store = dir.store();
        let corrupt = b"lixo sem backup";
        fs::write(dir.file("config.json"), corrupt).unwrap();
        fail_quarantine(&store);

        let load = store.load();
        assert_eq!(load.config, Config::default());
        match load.status {
            LoadStatus::DefaultsAfterCorruption { quarantined } => {
                // A preservação falhou: o caminho é só a intenção, nada foi criado.
                assert!(!quarantined.exists());
            }
            other => panic!("status inesperado: {other:?}"),
        }
        assert_eq!(fs::read(dir.file("config.json")).unwrap(), corrupt);
        assert!(quarantine_files(&dir).is_empty());

        let err = store.save(&Config::default()).unwrap_err();
        assert!(
            matches!(err, StoreError::QuarantineFailed { .. }),
            "{err:?}"
        );
        assert_eq!(fs::read(dir.file("config.json")).unwrap(), corrupt);
        assert!(quarantine_files(&dir).is_empty());
        assert!(!dir.file("config.json.tmp").exists());
    }
}
