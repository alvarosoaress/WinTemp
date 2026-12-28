//! Persistência da configuração em `config.json`.
//!
//! Usa só `std::fs` e `serde_json`. A gravação é atômica: escreve e sincroniza
//! `config.json.tmp`, guarda a versão anterior válida em `config.json.bak` e só
//! então troca o arquivo principal. Um arquivo de schema futuro nunca é
//! sobrescrito. Conteúdo inválido é preservado em
//! `config.corrompido-<timestamp em ms>.json` antes de voltar aos padrões.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::{CURRENT_SCHEMA, Config, ConfigError};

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
    FromBackup,
    /// Nada aproveitável: o principal foi movido para quarentena e valem os padrões.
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
            Self::Serialize(err) => write!(f, "não foi possível serializar a configuração: {err}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::InvalidConfig(err) => Some(err),
            Self::Serialize(err) => Some(err),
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
}

impl ConfigStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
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
                // Restaura o principal bom; o .bak continua sendo a cópia confiável.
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
            FileRead::Corrupt | FileRead::Missing => {
                let quarantined = self.quarantine_path();
                let _ = fs::rename(self.main_path(), &quarantined);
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
    /// sobrescrever um `config.json` de schema futuro. Em falha, o arquivo
    /// principal anterior permanece intacto.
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

        if let FileRead::Future(on_disk) = read_config_file(&self.main_path()) {
            return Err(StoreError::FutureVersion {
                found: on_disk.schema_version,
                supported: CURRENT_SCHEMA,
            });
        }

        self.write_atomic(&candidate, true)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        CURRENT_SCHEMA, Config, ConfigError, FallbackIconMode, LocationSetting, Place, PlaceSource,
        Theme, TrayMode,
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
        cfg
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
        fs::write(
            dir.file("config.json"),
            b"{\"schema_version\": 1, \"theme\": \"li",
        )
        .unwrap();

        let load = store.load();
        assert_eq!(load.status, LoadStatus::FromBackup);
        assert_eq!(load.config, first);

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
        fs::write(
            dir.file("config.json"),
            br#"{"schema_version":1,"indicators":{"order":["gpu","gpu","weather"]}}"#,
        )
        .unwrap();
        let from_backup = store.load();
        assert_eq!(from_backup.status, LoadStatus::FromBackup);
        assert_eq!(from_backup.config, good);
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
}
