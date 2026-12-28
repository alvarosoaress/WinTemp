//! Clima, localização por IP, geocodificação e cache local.
//!
//! Regras:
//! - Localização por IP só é consultada quando o chamador usa
//!   [`LocationSetting::Ip`] (ou chama [`WeatherEngine::resolve_location`] com
//!   ela); [`LocationSetting::Unset`] e [`LocationSetting::Manual`] nunca fazem
//!   chamadas de rede.
//! - Coordenadas de localização por IP são arredondadas para 2 casas antes de
//!   sair do módulo; o IP nunca é guardado.
//! - Nenhuma URL com coordenadas nem corpo de resposta é logado ou embutido em
//!   mensagens de erro.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize};

use crate::config::{LocationSetting, Place, PlaceSource};
use crate::config_store::StoreError;
use crate::domain::{WeatherCondition, WmoCode};
use crate::i18n::{Language, fill, strings};
use crate::net::{HttpClient, HttpError, HttpResponse};

pub mod cache;
pub mod geocode;
pub mod geolocate;
pub mod open_meteo;

pub use cache::{WEATHER_CACHE_SCHEMA, WeatherCache};

/// Atribuição canônica dos dados meteorológicos (CC BY 4.0), usada na validação do cache.
pub const WEATHER_ATTRIBUTION: &str = "Weather data: Open-Meteo.com (CC BY 4.0)";
/// Atribuição exigida quando a localização veio do `ipdata.free`.
pub const IPDATA_ATTRIBUTION: &str = "IP geolocation by ipdata.co";
/// Atribuição exibida na busca manual de cidades.
pub const GEOCODING_ATTRIBUTION: &str = "Open-Meteo Geocoding / GeoNames";

/// Limites de plausibilidade para temperatura (°C).
pub(crate) const MIN_TEMP_C: f32 = -90.0;
pub(crate) const MAX_TEMP_C: f32 = 60.0;
/// Maior código WMO documentado pela Open-Meteo.
pub(crate) const MAX_WEATHER_CODE: u16 = 99;
/// Faixa plausível de deslocamento UTC, em segundos (-12:00 a +14:00).
pub(crate) const MIN_UTC_OFFSET_SECONDS: i32 = -12 * 3600;
pub(crate) const MAX_UTC_OFFSET_SECONDS: i32 = 14 * 3600;

/// TTL do cache de clima para tentar atualizar: 30 min.
pub const CACHE_TTL_SECS: i64 = 30 * 60;
/// Acima de 2 h sem atualização o estado vira [`Freshness::Stale`].
pub const STALE_AFTER_SECS: i64 = 2 * 60 * 60;
/// Acima de 24 h sem atualização o estado vira [`Freshness::VeryOld`].
pub const VERY_OLD_AFTER_SECS: i64 = 24 * 60 * 60;
/// Teto de espera aceito de um `Retry-After` (30 min), igual ao teto do backoff.
pub const MAX_RETRY_AFTER_SECS: i64 = 30 * 60;
/// Localização por IP é reutilizada por 24 h antes de nova consulta.
pub const IP_LOCATION_TTL_SECS: i64 = 24 * 60 * 60;

/// Fatores base do backoff, em minutos: 1, 2, 5, 15, 30 e 30 (teto).
pub const BACKOFF_FACTORS_MINUTES: [u64; 6] = [1, 2, 5, 15, 30, 30];
/// Menor fator de jitter aplicado ao backoff.
pub const MIN_JITTER_FACTOR: f64 = 0.8;
/// Maior fator de jitter aplicado ao backoff.
pub const MAX_JITTER_FACTOR: f64 = 1.2;

/// Provedor meteorológico de um [`WeatherNow`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherProviderId {
    OpenMeteo,
}

impl WeatherProviderId {
    /// Texto de atribuição exibido junto ao clima.
    pub fn attribution(self) -> &'static str {
        match self {
            Self::OpenMeteo => WEATHER_ATTRIBUTION,
        }
    }
}

/// Snapshot normalizado do clima atual.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WeatherNow {
    pub temp_c: f32,
    pub code: u16,
    pub is_day: bool,
    pub observed_at_unix: i64,
    pub utc_offset_seconds: i32,
    pub timezone: String,
    pub provider: WeatherProviderId,
    #[serde(skip_serializing)]
    pub attribution: &'static str,
}

impl WeatherNow {
    /// Condição classificada a partir do código WMO e de `is_day`.
    pub fn condition(&self) -> WeatherCondition {
        WmoCode::classify(self.code, self.is_day)
    }
}

impl<'de> Deserialize<'de> for WeatherNow {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct RawWeatherNow {
            temp_c: f32,
            code: u16,
            is_day: bool,
            observed_at_unix: i64,
            utc_offset_seconds: i32,
            timezone: String,
            provider: WeatherProviderId,
        }

        let raw = RawWeatherNow::deserialize(deserializer)?;
        Ok(Self {
            temp_c: raw.temp_c,
            code: raw.code,
            is_day: raw.is_day,
            observed_at_unix: raw.observed_at_unix,
            utc_offset_seconds: raw.utc_offset_seconds,
            timezone: raw.timezone,
            provider: raw.provider,
            attribution: raw.provider.attribution(),
        })
    }
}

pub(crate) fn weather_now_is_valid(now: &WeatherNow) -> bool {
    now.temp_c.is_finite()
        && (MIN_TEMP_C..=MAX_TEMP_C).contains(&now.temp_c)
        && now.code <= MAX_WEATHER_CODE
        && now.observed_at_unix >= 0
        && (MIN_UTC_OFFSET_SECONDS..=MAX_UTC_OFFSET_SECONDS).contains(&now.utc_offset_seconds)
        && !now.timezone.trim().is_empty()
        && now.attribution == now.provider.attribution()
}

/// Falhas de clima, geolocalização e geocodificação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeatherError {
    InvalidInput(String),
    Network(String),
    RateLimited {
        retry_after_secs: Option<u64>,
    },
    Http {
        status: u16,
        retry_after_secs: Option<u64>,
    },
    InvalidResponse(String),
    NoLocation,
}

impl WeatherError {
    /// Mensagem para a interface no idioma escolhido.
    pub fn localized_message(&self, language: Language) -> String {
        let t = strings(language);
        match self {
            Self::InvalidInput(detail) => detail.clone(),
            Self::Network(_) => t.weather_error_network.to_string(),
            Self::RateLimited {
                retry_after_secs: Some(secs),
            } => fill(
                t.weather_error_rate_limited_secs,
                &[("secs", &secs.to_string())],
            ),
            Self::RateLimited {
                retry_after_secs: None,
            } => t.weather_error_rate_limited.to_string(),
            Self::Http { status, .. } => {
                fill(t.weather_error_http, &[("status", &status.to_string())])
            }
            Self::InvalidResponse(_) => t.weather_error_invalid_response.to_string(),
            Self::NoLocation => t.weather_error_no_location.to_string(),
        }
    }

    /// Segundos de `Retry-After` quando o serviço os informou.
    pub fn retry_after_secs(&self) -> Option<u64> {
        match self {
            Self::RateLimited { retry_after_secs }
            | Self::Http {
                retry_after_secs, ..
            } => *retry_after_secs,
            _ => None,
        }
    }
}

impl fmt::Display for WeatherError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(detail) => write!(f, "entrada inválida: {detail}"),
            Self::Network(detail) => write!(f, "falha de rede: {detail}"),
            Self::RateLimited { retry_after_secs } => match retry_after_secs {
                Some(secs) => write!(f, "limite do serviço atingido; tente de novo em {secs} s"),
                None => write!(f, "limite do serviço atingido"),
            },
            Self::Http { status, .. } => {
                write!(f, "o serviço respondeu com status HTTP {status}")
            }
            Self::InvalidResponse(detail) => write!(f, "resposta inválida do serviço: {detail}"),
            Self::NoLocation => write!(f, "nenhuma localização definida"),
        }
    }
}

impl std::error::Error for WeatherError {}

/// Estado de idade de um dado de clima em cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    Fresh,
    Stale,
    VeryOld,
    Missing,
}

/// Classifica a idade de `fetched_at_unix` em relação a `now_unix`.
///
/// `Fresh` até 2 h; `Stale` acima de 2 h até 24 h; `VeryOld` acima de 24 h.
pub fn age_state(fetched_at_unix: Option<i64>, now_unix: i64) -> Freshness {
    let Some(fetched_at) = fetched_at_unix else {
        return Freshness::Missing;
    };
    let age = now_unix.saturating_sub(fetched_at);
    if age > VERY_OLD_AFTER_SECS {
        Freshness::VeryOld
    } else if age > STALE_AFTER_SECS {
        Freshness::Stale
    } else {
        Freshness::Fresh
    }
}

/// Diz se o cache (TTL de 30 min) já pede nova tentativa de atualização.
pub fn refresh_due(fetched_at_unix: Option<i64>, now_unix: i64) -> bool {
    match fetched_at_unix {
        None => true,
        Some(fetched_at) => now_unix.saturating_sub(fetched_at) >= CACHE_TTL_SECS,
    }
}

/// Atraso de backoff para a N-ésima falha consecutiva (1 = primeira falha).
///
/// Fatores base de 1, 2, 5, 15, 30 e 30 min, multiplicados por `jitter_factor`
/// limitado a `[0.8, 1.2]`.
pub fn backoff_delay(failures: u32, jitter_factor: f64) -> Duration {
    let index = failures
        .saturating_sub(1)
        .min((BACKOFF_FACTORS_MINUTES.len() - 1) as u32) as usize;
    let base_ms = BACKOFF_FACTORS_MINUTES[index] * 60 * 1000;
    let factor = if jitter_factor.is_finite() {
        jitter_factor.clamp(MIN_JITTER_FACTOR, MAX_JITTER_FACTOR)
    } else {
        1.0
    };
    let jittered_ms = (base_ms as f64 * factor).round().max(0.0) as u64;
    Duration::from_millis(jittered_ms)
}

/// Fator de jitter pseudoaleatório em `[0.8, 1.2]` derivado do relógio.
pub fn jitter_factor_now() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0);
    let mut x = nanos.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let unit = ((x >> 11) as f64) / ((1u64 << 53) as f64);
    MIN_JITTER_FACTOR + (MAX_JITTER_FACTOR - MIN_JITTER_FACTOR) * unit
}

/// Lê `Retry-After` (segundos ou data HTTP) e devolve a espera em segundos.
///
/// Uma data no passado vira `Some(0)`; valor ausente ou inválido vira `None`.
/// A espera é limitada a [`MAX_RETRY_AFTER_SECS`] (30 min) para que um valor
/// numérico gigante ou uma data distante não bloqueiem o clima por anos.
pub fn parse_retry_after(headers: &[(String, String)], now_unix: i64) -> Option<i64> {
    let value = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
        .map(|(_, value)| value.trim())?;
    if value.is_empty() {
        return None;
    }
    let clamp = |seconds: i64| seconds.clamp(0, MAX_RETRY_AFTER_SECS);
    if value.bytes().all(|byte| byte.is_ascii_digit()) {
        let seconds = value.parse::<u64>().unwrap_or(u64::MAX);
        return Some(clamp(seconds.min(i64::MAX as u64) as i64));
    }
    let date = parse_http_date(value)?;
    Some(clamp(date.saturating_sub(now_unix).max(0)))
}

fn parse_http_date(value: &str) -> Option<i64> {
    let mut parts = value.split_whitespace();
    let weekday = parts.next()?;
    let day_text = parts.next()?;
    let month_text = parts.next()?;
    let year_text = parts.next()?;
    let time_text = parts.next()?;
    let zone = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let weekday_name = weekday.strip_suffix(',')?.to_ascii_lowercase();
    if !matches!(
        weekday_name.as_str(),
        "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun"
    ) {
        return None;
    }
    if !zone.eq_ignore_ascii_case("GMT") {
        return None;
    }
    if !(1..=2).contains(&day_text.len()) || !day_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let day = day_text.parse::<u32>().ok()?;
    let month = match month_text.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    if year_text.len() != 4 || !year_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let year = year_text.parse::<i64>().ok()?;
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    let mut time_parts = time_text.split(':');
    let hour_text = time_parts.next()?;
    let minute_text = time_parts.next()?;
    let second_text = time_parts.next()?;
    if time_parts.next().is_some() {
        return None;
    }
    let parse_two = |text: &str| -> Option<i64> {
        if text.len() != 2 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        text.parse::<i64>().ok()
    };
    let hour = parse_two(hour_text)?;
    let minute = parse_two(minute_text)?;
    let second = parse_two(second_text)?;
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Dias desde 1970-01-01 no calendário gregoriano proléptico.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = ((month + 9) % 12) as i64;
    let day_of_year = (153 * month_prime + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

pub(crate) fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn retry_after_from_headers(headers: &[(String, String)]) -> Option<u64> {
    parse_retry_after(headers, now_unix()).map(|seconds| seconds.max(0) as u64)
}

pub(crate) fn transport_error(error: HttpError) -> WeatherError {
    WeatherError::Network(error.to_string())
}

pub(crate) fn check_success(response: &HttpResponse) -> Result<(), WeatherError> {
    if response.status == 200 {
        return Ok(());
    }
    let retry_after_secs = retry_after_from_headers(&response.headers);
    if response.status == 429 {
        Err(WeatherError::RateLimited { retry_after_secs })
    } else {
        Err(WeatherError::Http {
            status: response.status,
            retry_after_secs,
        })
    }
}

/// Fachada de clima, localização e busca de lugares usada pelo worker de clima.
pub struct WeatherEngine {
    client: Arc<dyn HttpClient>,
    cache_path: PathBuf,
    /// Última localização obtida por IP e o instante (unix) em que foi obtida.
    ip_location: Option<(Place, i64)>,
}

impl WeatherEngine {
    pub fn new(client: Arc<dyn HttpClient>, cache_path: PathBuf) -> Self {
        Self {
            client,
            cache_path,
            ip_location: None,
        }
    }

    pub fn load_cache(&self) -> Option<WeatherCache> {
        cache::load_cache(&self.cache_path)
    }

    pub fn save_cache(&self, cache: &WeatherCache) -> Result<(), StoreError> {
        cache::save_cache(&self.cache_path, cache)
    }

    /// Resolve a localização conforme a configuração, sem rede em `Unset` e
    /// `Manual`. Em `Ip`, reutiliza a última localização por 24 h (ou quando
    /// `force` é falso e ela ainda vale).
    pub fn resolve_location(
        &mut self,
        setting: &LocationSetting,
        now_unix: i64,
        force: bool,
    ) -> Result<Option<Place>, WeatherError> {
        match setting {
            LocationSetting::Unset => Ok(None),
            LocationSetting::Manual { place } => {
                place
                    .validate()
                    .map_err(|error| WeatherError::InvalidInput(error.to_string()))?;
                Ok(Some(place.clone()))
            }
            LocationSetting::Ip => self.resolve_ip_location(now_unix, force).map(Some),
        }
    }

    /// Consulta a localização por IP em série (`ipwho.is`, `ipdata.free`,
    /// `freeipapi.com`) e arredonda as coordenadas para 2 casas.
    ///
    /// Só deve ser chamada para `LocationSetting::Ip`. Reutiliza o último lugar
    /// por 24 h (inclusive o persistido no cache, se a origem for por IP); se
    /// todos os provedores falharem, mantém o último lugar conhecido; sem lugar
    /// anterior, devolve o erro.
    pub fn resolve_ip_location(
        &mut self,
        now_unix: i64,
        force: bool,
    ) -> Result<Place, WeatherError> {
        if self.ip_location.is_none()
            && let Some(cache) = cache::load_cache(&self.cache_path)
            && matches!(
                cache.place.source,
                PlaceSource::IpWhoIs | PlaceSource::IpData | PlaceSource::FreeIpApi
            )
        {
            self.ip_location = Some((cache.place, cache.located_at_unix));
        }
        if !force
            && let Some((place, located_at)) = &self.ip_location
            && now_unix.saturating_sub(*located_at) < IP_LOCATION_TTL_SECS
        {
            return Ok(place.clone());
        }
        match geolocate::locate(self.client.as_ref()) {
            Ok(place) => {
                self.ip_location = Some((place.clone(), now_unix));
                Ok(place)
            }
            Err(error) => match &self.ip_location {
                Some((place, _)) => Ok(place.clone()),
                None => Err(error),
            },
        }
    }

    pub fn fetch_weather(&self, place: &Place) -> Result<WeatherNow, WeatherError> {
        place
            .validate()
            .map_err(|error| WeatherError::InvalidInput(error.to_string()))?;
        open_meteo::fetch_current(self.client.as_ref(), place)
    }

    pub fn search_places(
        &self,
        query: &str,
        language: Language,
    ) -> Result<Vec<Place>, WeatherError> {
        geocode::search(self.client.as_ref(), query, language)
    }

    pub fn age_state(fetched_at_unix: Option<i64>, now_unix: i64) -> Freshness {
        age_state(fetched_at_unix, now_unix)
    }
}

/// Atribuição de localização por IP para a origem de um [`Place`].
pub fn attribution_for_place(source: PlaceSource) -> Option<&'static str> {
    match source {
        PlaceSource::IpData => Some(IPDATA_ATTRIBUTION),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::config::{Place, PlaceSource};
    use crate::net::{HttpClient, HttpError, HttpResponse};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct RecordedCall {
        pub url: String,
        pub headers: Vec<(String, String)>,
    }

    pub type Responder = dyn Fn(&str) -> Result<HttpResponse, HttpError> + Send + Sync;

    pub struct FakeClient {
        calls: Mutex<Vec<RecordedCall>>,
        responder: Box<Responder>,
    }

    impl FakeClient {
        pub fn new<F>(responder: F) -> Arc<Self>
        where
            F: Fn(&str) -> Result<HttpResponse, HttpError> + Send + Sync + 'static,
        {
            Arc::new(Self {
                calls: Mutex::new(Vec::new()),
                responder: Box::new(responder),
            })
        }

        pub fn calls(&self) -> Vec<RecordedCall> {
            self.calls.lock().unwrap().clone()
        }

        pub fn urls(&self) -> Vec<String> {
            self.calls().into_iter().map(|call| call.url).collect()
        }

        pub fn call_count(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    impl HttpClient for FakeClient {
        fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, HttpError> {
            self.calls.lock().unwrap().push(RecordedCall {
                url: url.to_string(),
                headers: headers
                    .iter()
                    .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                    .collect(),
            });
            (self.responder)(url)
        }
    }

    pub fn response(status: u16, headers: &[(&str, &str)], body: &str) -> HttpResponse {
        HttpResponse {
            status,
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                .collect(),
            body: body.as_bytes().to_vec(),
        }
    }

    pub fn json_response(body: &str) -> HttpResponse {
        response(200, &[("Content-Type", "application/json")], body)
    }

    pub fn fixture(name: &str) -> &'static str {
        match name {
            "open_meteo.json" => include_str!("../../tests/fixtures/open_meteo.json"),
            "ipwho.json" => include_str!("../../tests/fixtures/ipwho.json"),
            "ipdata.json" => include_str!("../../tests/fixtures/ipdata.json"),
            "freeipapi.json" => include_str!("../../tests/fixtures/freeipapi.json"),
            "geocode.json" => include_str!("../../tests/fixtures/geocode.json"),
            other => panic!("fixture desconhecida: {other}"),
        }
    }

    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new(tag: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "monitor-core-weather-{tag}-{}-{n}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        pub fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub fn sample_manual_place() -> Place {
        Place {
            name: "São Paulo".to_string(),
            admin1: Some("São Paulo".to_string()),
            country_code: Some("BR".to_string()),
            latitude: -23.55,
            longitude: -46.63,
            timezone: Some("America/Sao_Paulo".to_string()),
            source: PlaceSource::Manual,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::test_support::*;
    use super::*;
    use crate::config::{LocationSetting, Place, PlaceSource};
    use crate::net::HttpError;

    #[test]
    fn backoff_sequence_has_cap_and_jitter() {
        let expected_secs = [60u64, 120, 300, 900, 1800, 1800, 1800];
        for (index, secs) in expected_secs.iter().enumerate() {
            let failures = index as u32 + 1;
            assert_eq!(
                backoff_delay(failures, 1.0),
                Duration::from_secs(*secs),
                "falhas={failures}"
            );
        }
        assert_eq!(backoff_delay(0, 1.0), Duration::from_secs(60));
        assert_eq!(backoff_delay(1000, 1.0), Duration::from_secs(1800));

        for failures in 1..=8u32 {
            let low = backoff_delay(failures, 0.8);
            let mid = backoff_delay(failures, 1.0);
            let high = backoff_delay(failures, 1.2);
            assert_eq!(low, Duration::from_secs(mid.as_secs() * 4 / 5));
            assert_eq!(high, Duration::from_secs(mid.as_secs() * 6 / 5));
            assert!(low <= mid && mid <= high);
            assert!(high <= Duration::from_secs(36 * 60));
        }
        assert_eq!(backoff_delay(30, 1.2), Duration::from_secs(36 * 60));
        assert_eq!(backoff_delay(1, 5.0), Duration::from_secs(72));
        assert_eq!(backoff_delay(1, 0.1), Duration::from_secs(48));
        assert_eq!(backoff_delay(1, f64::NAN), Duration::from_secs(60));

        let mut values = Vec::new();
        for _ in 0..64 {
            let factor = jitter_factor_now();
            assert!((0.8..=1.2).contains(&factor), "{factor}");
            values.push(factor);
        }
        assert!(
            values.windows(2).any(|pair| pair[0] != pair[1]),
            "jitter deveria variar entre chamadas: {values:?}"
        );
    }

    #[test]
    fn retry_after_seconds_and_http_date_are_parsed() {
        let secs = vec![("Retry-After".to_string(), "7".to_string())];
        assert_eq!(parse_retry_after(&secs, 1_000), Some(7));
        let case = vec![("retry-after".to_string(), " 120 ".to_string())];
        assert_eq!(parse_retry_after(&case, 1_000), Some(120));
        let zero = vec![("Retry-After".to_string(), "0".to_string())];
        assert_eq!(parse_retry_after(&zero, 1_000), Some(0));
        // Valores gigantes (inclusive acima de u64) são limitados ao teto de 30 min.
        let huge = vec![(
            "Retry-After".to_string(),
            "999999999999999999999999".to_string(),
        )];
        assert_eq!(parse_retry_after(&huge, 0), Some(1800));
        assert_eq!(MAX_RETRY_AFTER_SECS, 1800);
        let near_max = vec![("Retry-After".to_string(), i64::MAX.to_string())];
        assert_eq!(parse_retry_after(&near_max, 0), Some(1800));
        let overflow_u64 = vec![(
            "Retry-After".to_string(),
            "18446744073709551616".to_string(),
        )];
        assert_eq!(parse_retry_after(&overflow_u64, 0), Some(1800));
        let exact_cap = vec![("Retry-After".to_string(), "1800".to_string())];
        assert_eq!(parse_retry_after(&exact_cap, 0), Some(1800));
        let over_cap = vec![("Retry-After".to_string(), "1801".to_string())];
        assert_eq!(parse_retry_after(&over_cap, 0), Some(1800));
        // Data HTTP muito no futuro também é limitada a 1800 s.
        let far_date = vec![(
            "Retry-After".to_string(),
            "Fri, 01 Jan 2100 00:00:00 GMT".to_string(),
        )];
        assert_eq!(parse_retry_after(&far_date, 0), Some(1800));
        let far_date_now = vec![(
            "Retry-After".to_string(),
            "Fri, 01 Jan 2100 00:00:00 GMT".to_string(),
        )];
        assert_eq!(
            parse_retry_after(&far_date_now, 4_102_444_800 - 10),
            Some(10)
        );

        // 784111777 = Sun, 06 Nov 1994 08:49:37 GMT
        let date = vec![(
            "Retry-After".to_string(),
            "Sun, 06 Nov 1994 08:49:37 GMT".to_string(),
        )];
        assert_eq!(parse_retry_after(&date, 784_111_700), Some(77));
        assert_eq!(parse_retry_after(&date, 784_111_777), Some(0));
        assert_eq!(parse_retry_after(&date, 784_111_800), Some(0));
        let lower = vec![(
            "Retry-After".to_string(),
            "sun, 06 nov 1994 08:49:37 gmt".to_string(),
        )];
        assert_eq!(parse_retry_after(&lower, 784_111_700), Some(77));

        let invalid = vec![("Retry-After".to_string(), "logo mais".to_string())];
        assert_eq!(parse_retry_after(&invalid, 0), None);
        let negative = vec![("Retry-After".to_string(), "-5".to_string())];
        assert_eq!(parse_retry_after(&negative, 0), None);
        let empty = vec![("Retry-After".to_string(), String::new())];
        assert_eq!(parse_retry_after(&empty, 0), None);
        let other = vec![("X-Outro".to_string(), "7".to_string())];
        assert_eq!(parse_retry_after(&other, 0), None);
        assert_eq!(parse_retry_after(&[], 0), None);
        let bad_day = vec![(
            "Retry-After".to_string(),
            "Sun, 32 Nov 1994 08:49:37 GMT".to_string(),
        )];
        assert_eq!(parse_retry_after(&bad_day, 0), None);
        let bad_month = vec![(
            "Retry-After".to_string(),
            "Sun, 06 Foo 1994 08:49:37 GMT".to_string(),
        )];
        assert_eq!(parse_retry_after(&bad_month, 0), None);
        let bad_zone = vec![(
            "Retry-After".to_string(),
            "Sun, 06 Nov 1994 08:49:37 PST".to_string(),
        )];
        assert_eq!(parse_retry_after(&bad_zone, 0), None);
    }

    #[test]
    fn freshness_marks_stale_after_two_hours_and_very_old_after_24h() {
        let fetched = 1_800_000_000i64;
        assert_eq!(age_state(None, fetched), Freshness::Missing);
        assert_eq!(age_state(Some(fetched), fetched), Freshness::Fresh);
        assert_eq!(
            age_state(Some(fetched), fetched + 30 * 60),
            Freshness::Fresh
        );
        assert_eq!(
            age_state(Some(fetched), fetched + 2 * 60 * 60),
            Freshness::Fresh
        );
        assert_eq!(
            age_state(Some(fetched), fetched + 2 * 60 * 60 + 1),
            Freshness::Stale
        );
        assert_eq!(
            age_state(Some(fetched), fetched + 24 * 60 * 60),
            Freshness::Stale
        );
        assert_eq!(
            age_state(Some(fetched), fetched + 24 * 60 * 60 + 1),
            Freshness::VeryOld
        );
        assert_eq!(age_state(Some(fetched), fetched - 600), Freshness::Fresh);
        assert_eq!(
            WeatherEngine::age_state(Some(fetched), fetched + 2 * 60 * 60 + 1),
            Freshness::Stale
        );

        // TTL de 30 min para tentar atualizar.
        assert_eq!(CACHE_TTL_SECS, 30 * 60);
        assert!(refresh_due(None, fetched));
        assert!(!refresh_due(Some(fetched), fetched));
        assert!(!refresh_due(Some(fetched), fetched + 30 * 60 - 1));
        assert!(refresh_due(Some(fetched), fetched + 30 * 60));
        assert!(refresh_due(Some(fetched), fetched + 30 * 60 + 1));
    }

    fn scripted_ip_client() -> Arc<FakeClient> {
        FakeClient::new(|url| {
            if url.starts_with("https://ipwho.is") {
                Ok(response(500, &[], "erro"))
            } else if url.starts_with("https://ipdata.free") {
                Ok(response(429, &[("Retry-After", "7")], "limite"))
            } else if url.starts_with("https://freeipapi.com/api/json") {
                Ok(json_response(fixture("freeipapi.json")))
            } else {
                panic!("URL inesperada: {url}")
            }
        })
    }

    #[test]
    fn ip_geolocation_falls_back_in_order() {
        let client = scripted_ip_client();
        let temp = TempDir::new("geo-order");
        let mut engine = WeatherEngine::new(client.clone(), temp.path("weather-cache.json"));
        let place = engine.resolve_ip_location(1_000_000, false).expect("lugar");
        assert_eq!(
            client.urls(),
            vec![
                "https://ipwho.is/".to_string(),
                "https://ipdata.free/".to_string(),
                "https://freeipapi.com/api/json".to_string(),
            ]
        );
        assert_eq!(place.name, "Caeté");
        assert_eq!(place.admin1.as_deref(), Some("Minas Gerais"));
        assert_eq!(place.country_code.as_deref(), Some("BR"));
        assert_eq!(place.latitude, -19.88);
        assert_eq!(place.longitude, -43.67);
        assert_eq!(place.timezone, None);
        assert_eq!(place.source, PlaceSource::FreeIpApi);
    }

    #[test]
    fn ip_geolocation_stops_at_first_success_and_rounds_coordinates() {
        let client = FakeClient::new(|url| {
            if url == "https://ipwho.is/" {
                Ok(json_response(fixture("ipwho.json")))
            } else {
                panic!("não deveria chamar {url}")
            }
        });
        let temp = TempDir::new("geo-who");
        let mut engine = WeatherEngine::new(client.clone(), temp.path("weather-cache.json"));
        let place = engine.resolve_ip_location(500, false).unwrap();
        assert_eq!(client.urls(), vec!["https://ipwho.is/".to_string()]);
        assert_eq!(place.name, "Belo Horizonte");
        assert_eq!(place.admin1.as_deref(), Some("Minas Gerais"));
        assert_eq!(place.country_code.as_deref(), Some("BR"));
        assert_eq!(place.latitude, -19.92);
        assert_eq!(place.longitude, -43.94);
        assert_eq!(place.timezone.as_deref(), Some("America/Sao_Paulo"));
        assert_eq!(place.source, PlaceSource::IpWhoIs);

        let client = FakeClient::new(|url| {
            if url == "https://ipwho.is/" {
                Ok(response(500, &[], ""))
            } else if url == "https://ipdata.free/" {
                Ok(json_response(fixture("ipdata.json")))
            } else {
                panic!("não deveria chamar {url}")
            }
        });
        let mut engine = WeatherEngine::new(client.clone(), temp.path("weather-cache2.json"));
        let place = engine.resolve_ip_location(500, false).unwrap();
        assert_eq!(
            client.urls(),
            vec![
                "https://ipwho.is/".to_string(),
                "https://ipdata.free/".to_string(),
            ]
        );
        assert_eq!(place.name, "Belo Horizonte");
        assert_eq!(place.latitude, -19.92);
        assert_eq!(place.longitude, -43.94);
        assert_eq!(place.timezone.as_deref(), Some("America/Sao_Paulo"));
        assert_eq!(place.source, PlaceSource::IpData);
    }

    #[test]
    fn ip_geolocation_reuses_cache_and_keeps_last_place_on_failure() {
        let available = Arc::new(AtomicBool::new(true));
        let available_for_closure = available.clone();
        let client = FakeClient::new(move |url| {
            if url == "https://ipwho.is/" && available_for_closure.load(Ordering::SeqCst) {
                Ok(json_response(fixture("ipwho.json")))
            } else if url == "https://ipdata.free/" {
                Ok(response(429, &[("Retry-After", "7")], ""))
            } else {
                Ok(response(503, &[], ""))
            }
        });
        let temp = TempDir::new("geo-cache");
        let mut engine = WeatherEngine::new(client.clone(), temp.path("weather-cache.json"));
        let t = 1_000_000i64;
        let first = engine.resolve_ip_location(t, false).unwrap();
        assert_eq!(client.call_count(), 1);
        let cached = engine
            .resolve_ip_location(t + 24 * 3600 - 1, false)
            .unwrap();
        assert_eq!(cached, first);
        assert_eq!(client.call_count(), 1);

        // Expira exatamente ao completar 24 h: reconsulta e renova.
        assert_eq!(
            engine.resolve_ip_location(t + 24 * 3600, false).unwrap(),
            first
        );
        assert_eq!(client.call_count(), 2);
        assert_eq!(
            engine
                .resolve_ip_location(t + 24 * 3600 + 10, true)
                .unwrap(),
            first
        );
        assert_eq!(client.call_count(), 3);

        // Todos falham depois de 24 h: mantém o último lugar conhecido.
        available.store(false, Ordering::SeqCst);
        let kept = engine
            .resolve_ip_location(t + 48 * 3600 + 100, false)
            .unwrap();
        assert_eq!(kept, first);
        assert_eq!(client.call_count(), 6);

        // Sem lugar anterior, o 429 com Retry-After vira o erro devolvido.
        let temp2 = TempDir::new("geo-fail");
        let mut fresh = WeatherEngine::new(client.clone(), temp2.path("weather-cache.json"));
        let err = fresh.resolve_ip_location(t, false).unwrap_err();
        assert_eq!(
            err,
            WeatherError::RateLimited {
                retry_after_secs: Some(7)
            }
        );
        assert_eq!(err.retry_after_secs(), Some(7));
        assert_eq!(client.call_count(), 9);
    }

    fn ip_place(source: PlaceSource) -> Place {
        Place {
            name: "Belo Horizonte".to_string(),
            admin1: Some("Minas Gerais".to_string()),
            country_code: Some("BR".to_string()),
            latitude: -19.92,
            longitude: -43.94,
            timezone: Some("America/Sao_Paulo".to_string()),
            source,
        }
    }

    #[test]
    fn ip_geolocation_reuses_persisted_location_within_24h() {
        let temp = TempDir::new("geo-disk");
        let path = temp.path("weather-cache.json");
        let stored = ip_place(PlaceSource::IpWhoIs);
        let cache = WeatherCache {
            schema_version: WEATHER_CACHE_SCHEMA,
            place: stored.clone(),
            located_at_unix: 2_000_000,
            weather: None,
            fetched_at_unix: None,
        };
        cache::save_cache(&path, &cache).unwrap();

        let silent = FakeClient::new(|url| panic!("não deveria consultar IP: {url}"));
        let mut engine = WeatherEngine::new(silent.clone(), path.clone());
        assert_eq!(
            engine
                .resolve_ip_location(2_000_000 + 23 * 3600, false)
                .unwrap(),
            stored
        );
        assert_eq!(silent.call_count(), 0);

        // Depois de 24 h, reconsulta; se tudo falhar, mantém o último lugar persistido.
        let failing = FakeClient::new(|_| Ok(response(503, &[], "")));
        let mut engine = WeatherEngine::new(failing.clone(), path.clone());
        assert_eq!(
            engine
                .resolve_ip_location(2_000_000 + 24 * 3600, false)
                .unwrap(),
            stored
        );
        assert_eq!(failing.call_count(), 3);

        // Cache manual nunca é reutilizado como localização por IP.
        let manual_cache = WeatherCache {
            schema_version: WEATHER_CACHE_SCHEMA,
            place: sample_manual_place(),
            located_at_unix: 2_000_000,
            weather: None,
            fetched_at_unix: None,
        };
        cache::save_cache(&path, &manual_cache).unwrap();
        let fresh = FakeClient::new(|url| {
            if url == "https://ipwho.is/" {
                Ok(json_response(fixture("ipwho.json")))
            } else {
                panic!("inesperado: {url}")
            }
        });
        let mut engine = WeatherEngine::new(fresh.clone(), path.clone());
        let place = engine.resolve_ip_location(2_000_000 + 10, false).unwrap();
        assert_eq!(place.source, PlaceSource::IpWhoIs);
        assert_eq!(fresh.call_count(), 1);
    }

    #[test]
    fn manual_and_unset_locations_never_call_ip_providers() {
        let client = FakeClient::new(|url| panic!("nenhuma chamada esperada, recebeu {url}"));
        let temp = TempDir::new("geo-gate");
        let mut engine = WeatherEngine::new(client.clone(), temp.path("weather-cache.json"));
        assert_eq!(
            engine
                .resolve_location(&LocationSetting::Unset, 100, false)
                .unwrap(),
            None
        );
        let place = sample_manual_place();
        let resolved = engine
            .resolve_location(
                &LocationSetting::Manual {
                    place: place.clone(),
                },
                100,
                false,
            )
            .unwrap();
        assert_eq!(resolved, Some(place));
        assert_eq!(client.call_count(), 0);

        let mut invalid = sample_manual_place();
        invalid.name = "   ".to_string();
        let err = engine
            .resolve_location(&LocationSetting::Manual { place: invalid }, 100, false)
            .unwrap_err();
        assert!(matches!(err, WeatherError::InvalidInput(_)), "{err:?}");
        assert_eq!(client.call_count(), 0);
    }

    #[test]
    fn fetch_weather_uses_open_meteo_and_maps_errors() {
        let client = FakeClient::new(|url| {
            if url.starts_with("https://api.open-meteo.com/v1/forecast?") {
                Ok(json_response(fixture("open_meteo.json")))
            } else {
                panic!("URL inesperada: {url}")
            }
        });
        let temp = TempDir::new("fetch-ok");
        let engine = WeatherEngine::new(client.clone(), temp.path("weather-cache.json"));
        let place = sample_manual_place();
        let now = engine.fetch_weather(&place).unwrap();
        assert_eq!(now.provider, WeatherProviderId::OpenMeteo);
        assert_eq!(now.attribution, WEATHER_ATTRIBUTION);
        assert_eq!(now.condition(), crate::domain::WeatherCondition::ClearNight);
        let calls = client.calls();
        assert_eq!(calls.len(), 1);
        assert!(
            calls[0].url.starts_with(
                "https://api.open-meteo.com/v1/forecast?latitude=-23.5500&longitude=-46.6300&"
            ),
            "{}",
            calls[0].url
        );
        assert!(
            calls[0]
                .headers
                .iter()
                .any(|(name, value)| name.eq_ignore_ascii_case("accept")
                    && value == "application/json"),
            "{:?}",
            calls[0].headers
        );
        assert!(!calls[0].url.contains("ipwho"), "{}", calls[0].url);

        let rate_client = FakeClient::new(|_| Ok(response(429, &[("Retry-After", "7")], "limite")));
        let rate_engine = WeatherEngine::new(rate_client.clone(), temp.path("rate.json"));
        let err = rate_engine.fetch_weather(&place).unwrap_err();
        assert_eq!(
            err,
            WeatherError::RateLimited {
                retry_after_secs: Some(7)
            }
        );
        assert_eq!(err.retry_after_secs(), Some(7));

        let server_client = FakeClient::new(|_| Ok(response(503, &[], "erro")));
        let server_engine = WeatherEngine::new(server_client, temp.path("server.json"));
        let err = server_engine.fetch_weather(&place).unwrap_err();
        assert_eq!(
            err,
            WeatherError::Http {
                status: 503,
                retry_after_secs: None
            }
        );
        assert_eq!(err.retry_after_secs(), None);

        let network_client = FakeClient::new(|_| Err(HttpError::Timeout));
        let network_engine = WeatherEngine::new(network_client, temp.path("net.json"));
        let err = network_engine.fetch_weather(&place).unwrap_err();
        assert!(matches!(err, WeatherError::Network(_)), "{err:?}");

        let truncated: String = fixture("open_meteo.json").chars().take(80).collect();
        let truncated_client = FakeClient::new(move |_| Ok(json_response(&truncated)));
        let truncated_engine = WeatherEngine::new(truncated_client, temp.path("trunc.json"));
        let err = truncated_engine.fetch_weather(&place).unwrap_err();
        assert!(matches!(err, WeatherError::InvalidResponse(_)), "{err:?}");

        let mut invalid_place = sample_manual_place();
        invalid_place.name = "  ".to_string();
        assert!(matches!(
            engine.fetch_weather(&invalid_place),
            Err(WeatherError::InvalidInput(_))
        ));
        assert_eq!(client.call_count(), 1);
    }

    #[test]
    fn weather_engine_loads_and_saves_cache_through_its_path() {
        let client = FakeClient::new(|url| panic!("sem rede esperada: {url}"));
        let temp = TempDir::new("engine-cache");
        let path = temp.path("weather-cache.json");
        let engine = WeatherEngine::new(client, path.clone());
        assert!(engine.load_cache().is_none());
        let weather =
            crate::weather::open_meteo::parse_forecast(fixture("open_meteo.json").as_bytes())
                .unwrap();
        let cache = WeatherCache {
            schema_version: WEATHER_CACHE_SCHEMA,
            place: sample_manual_place(),
            located_at_unix: 1_798_413_000,
            weather: Some(weather),
            fetched_at_unix: Some(1_798_413_300),
        };
        engine.save_cache(&cache).unwrap();
        assert_eq!(engine.load_cache(), Some(cache));
    }
}
