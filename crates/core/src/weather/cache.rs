//! Cache local do clima em JSON versionado, com escrita atômica.
//!
//! Grava em `<arquivo>.tmp`, sincroniza e troca pelo arquivo final. Um cache
//! ausente, corrompido, de schema desconhecido ou com valores fora das faixas é
//! ignorado na carga (`None`) e recusado na gravação sem tocar no arquivo atual.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{WeatherNow, weather_now_is_valid};
use crate::config::Place;
use crate::config_store::StoreError;

/// Versão do schema de `weather-cache.json`.
pub const WEATHER_CACHE_SCHEMA: u32 = 1;

/// Snapshot persistido da localização e do último clima válido.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherCache {
    pub schema_version: u32,
    pub place: Place,
    pub located_at_unix: i64,
    #[serde(default)]
    pub weather: Option<WeatherNow>,
    #[serde(default)]
    pub fetched_at_unix: Option<i64>,
}

fn validate_cache(cache: &WeatherCache) -> Result<(), StoreError> {
    if cache.schema_version > WEATHER_CACHE_SCHEMA {
        return Err(StoreError::FutureVersion {
            found: cache.schema_version,
            supported: WEATHER_CACHE_SCHEMA,
        });
    }
    if cache.schema_version != WEATHER_CACHE_SCHEMA {
        return Err(StoreError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            "versão de cache de clima não suportada",
        )));
    }
    cache.place.validate().map_err(StoreError::InvalidConfig)?;
    if cache.located_at_unix < 0 {
        return Err(invalid_data("instante de localização negativo no cache"));
    }
    match (&cache.weather, cache.fetched_at_unix) {
        (Some(weather), Some(fetched_at)) => {
            if !weather_now_is_valid(weather) {
                return Err(invalid_data("clima inválido no cache"));
            }
            if fetched_at < 0 {
                return Err(invalid_data("instante de atualização negativo no cache"));
            }
        }
        (None, None) => {}
        _ => {
            return Err(invalid_data(
                "clima e instante de atualização precisam estar ambos presentes ou ausentes",
            ));
        }
    }
    Ok(())
}

fn invalid_data(message: &'static str) -> StoreError {
    StoreError::Io(io::Error::new(io::ErrorKind::InvalidData, message))
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Lê o cache de `path`; ausente ou inválido devolve `None`.
pub fn load_cache(path: &Path) -> Option<WeatherCache> {
    let bytes = fs::read(path).ok()?;
    let cache: WeatherCache = serde_json::from_slice(&bytes).ok()?;
    validate_cache(&cache).ok()?;
    Some(cache)
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Grava o cache de forma atômica em `path`.
///
/// Recusa cache inválido ou de schema futuro sem tocar no arquivo existente.
/// Em qualquer falha o arquivo anterior permanece intacto.
pub fn save_cache(path: &Path, cache: &WeatherCache) -> Result<(), StoreError> {
    validate_cache(cache)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut bytes = serde_json::to_vec_pretty(cache).map_err(StoreError::Serialize)?;
    bytes.push(b'\n');
    let tmp = tmp_path(path);
    if let Err(error) = write_synced(&tmp, &bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(StoreError::Io(error));
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(first_error) => {
            if !path.exists() {
                let _ = fs::remove_file(&tmp);
                return Err(StoreError::Io(first_error));
            }
            // O .tmp já está sincronizado: remove o destino e tenta a troca uma vez.
            if let Err(error) = fs::remove_file(path) {
                let _ = fs::remove_file(&tmp);
                return Err(StoreError::Io(error));
            }
            match fs::rename(&tmp, path) {
                Ok(()) => Ok(()),
                Err(second_error) => {
                    let _ = fs::remove_file(&tmp);
                    Err(StoreError::Io(second_error))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::WEATHER_ATTRIBUTION;
    use super::super::open_meteo::parse_forecast;
    use super::super::test_support::*;
    use super::*;
    use crate::config_store::StoreError;

    fn sample_cache() -> WeatherCache {
        let weather = parse_forecast(fixture("open_meteo.json").as_bytes()).unwrap();
        WeatherCache {
            schema_version: WEATHER_CACHE_SCHEMA,
            place: sample_manual_place(),
            located_at_unix: 1_798_413_000,
            weather: Some(weather),
            fetched_at_unix: Some(1_798_413_300),
        }
    }

    #[test]
    fn load_cache_missing_or_invalid_returns_none() {
        let temp = TempDir::new("cache-invalid");
        let path = temp.path("weather-cache.json");
        assert_eq!(load_cache(&path), None);

        fs::write(&path, b"nao e json").unwrap();
        assert_eq!(load_cache(&path), None);
        fs::write(&path, br#"{"schema_version":1,"place":"#).unwrap();
        assert_eq!(load_cache(&path), None);

        let valid = sample_cache();
        let json = serde_json::to_value(&valid).unwrap();
        for version in [0u32, 2, 99] {
            let mut mutated = json.clone();
            mutated["schema_version"] = serde_json::json!(version);
            fs::write(&path, serde_json::to_vec(&mutated).unwrap()).unwrap();
            assert_eq!(load_cache(&path), None, "schema {version}");
        }

        let mut bad_place = json.clone();
        bad_place["place"]["name"] = serde_json::json!("   ");
        fs::write(&path, serde_json::to_vec(&bad_place).unwrap()).unwrap();
        assert_eq!(load_cache(&path), None);

        let mut bad_lat = json.clone();
        bad_lat["place"]["latitude"] = serde_json::json!(91.0);
        fs::write(&path, serde_json::to_vec(&bad_lat).unwrap()).unwrap();
        assert_eq!(load_cache(&path), None);

        let mut bad_temp = json.clone();
        bad_temp["weather"]["temp_c"] = serde_json::json!(150.0);
        fs::write(&path, serde_json::to_vec(&bad_temp).unwrap()).unwrap();
        assert_eq!(load_cache(&path), None);

        let mut bad_code = json.clone();
        bad_code["weather"]["code"] = serde_json::json!(500);
        fs::write(&path, serde_json::to_vec(&bad_code).unwrap()).unwrap();
        assert_eq!(load_cache(&path), None);

        let mut missing_fetch = json.clone();
        missing_fetch["fetched_at_unix"] = serde_json::Value::Null;
        fs::write(&path, serde_json::to_vec(&missing_fetch).unwrap()).unwrap();
        assert_eq!(load_cache(&path), None);

        let mut dangling = json.clone();
        dangling["weather"] = serde_json::Value::Null;
        fs::write(&path, serde_json::to_vec(&dangling).unwrap()).unwrap();
        assert_eq!(load_cache(&path), None);

        let mut bad_provider = json.clone();
        bad_provider["weather"]["provider"] = serde_json::json!("desconhecido");
        fs::write(&path, serde_json::to_vec(&bad_provider).unwrap()).unwrap();
        assert_eq!(load_cache(&path), None);

        save_cache(&path, &valid).unwrap();
        let loaded = load_cache(&path).expect("cache válido");
        assert_eq!(loaded, valid);
        assert_eq!(
            loaded.weather.as_ref().unwrap().attribution,
            WEATHER_ATTRIBUTION
        );

        let located_only = WeatherCache {
            schema_version: WEATHER_CACHE_SCHEMA,
            place: valid.place.clone(),
            located_at_unix: valid.located_at_unix,
            weather: None,
            fetched_at_unix: None,
        };
        save_cache(&path, &located_only).unwrap();
        assert_eq!(load_cache(&path), Some(located_only));
    }

    #[test]
    fn save_cache_writes_atomically() {
        let temp = TempDir::new("cache-atomic");
        let dir = temp.path("sub");
        let path = dir.join("weather-cache.json");
        let cache = sample_cache();

        save_cache(&path, &cache).unwrap();
        assert!(path.exists());
        assert!(!dir.join("weather-cache.json.tmp").exists());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.ends_with('\n'));
        assert!(text.contains("\"schema_version\": 1"), "{text}");
        assert!(
            !text.contains("attribution"),
            "atribuição é derivada do provedor: {text}"
        );
        assert_eq!(load_cache(&path), Some(cache.clone()));

        let mut updated = cache.clone();
        updated.fetched_at_unix = Some(1_798_500_000);
        save_cache(&path, &updated).unwrap();
        assert_eq!(load_cache(&path), Some(updated.clone()));

        // Falha ao criar o temporário mantém o arquivo anterior intacto.
        let blocker = dir.join("weather-cache.json.tmp");
        fs::create_dir(&blocker).unwrap();
        let before = fs::read(&path).unwrap();
        let mut newer = cache.clone();
        newer.fetched_at_unix = Some(1_799_000_000);
        let err = save_cache(&path, &newer).unwrap_err();
        assert!(matches!(err, StoreError::Io(_)), "{err:?}");
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(load_cache(&path), Some(updated));
        fs::remove_dir(&blocker).unwrap();

        // Schema futuro e cache inválido são recusados sem tocar no arquivo.
        let before = fs::read(&path).unwrap();
        let future = WeatherCache {
            schema_version: WEATHER_CACHE_SCHEMA + 1,
            ..cache.clone()
        };
        assert!(matches!(
            save_cache(&path, &future),
            Err(StoreError::FutureVersion {
                found: 2,
                supported: 1
            })
        ));
        assert_eq!(fs::read(&path).unwrap(), before);

        let mut invalid_place = cache.clone();
        invalid_place.place.name = "  ".to_string();
        assert!(matches!(
            save_cache(&path, &invalid_place),
            Err(StoreError::InvalidConfig(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), before);

        let mut invalid_weather = cache.clone();
        invalid_weather.weather.as_mut().unwrap().temp_c = 99.0;
        assert!(save_cache(&path, &invalid_weather).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);

        let mut invalid_weather_attribution = cache.clone();
        invalid_weather_attribution
            .weather
            .as_mut()
            .unwrap()
            .attribution = "atribuição adulterada";
        assert!(save_cache(&path, &invalid_weather_attribution).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(!dir.join("weather-cache.json.tmp").exists());
    }
}
