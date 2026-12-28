//! Adaptador da API de previsão atual da Open-Meteo.
//!
//! `timeformat=unixtime` com `timezone=auto` devolve o instante em unix time e o
//! fuso IANA, evitando ambiguidade na virada de horário de verão.

use serde::Deserialize;

use super::{
    MAX_TEMP_C, MAX_UTC_OFFSET_SECONDS, MAX_WEATHER_CODE, MIN_TEMP_C, MIN_UTC_OFFSET_SECONDS,
    WeatherError, WeatherNow, WeatherProviderId, check_success, transport_error,
};
use crate::config::Place;
use crate::net::HttpClient;

/// Endpoint da previsão atual da Open-Meteo.
pub const FORECAST_ENDPOINT: &str = "https://api.open-meteo.com/v1/forecast";

/// Monta a URL de previsão atual para um lugar (coordenadas com 4 casas).
pub fn forecast_url(place: &Place) -> String {
    format!(
        "{FORECAST_ENDPOINT}?latitude={:.4}&longitude={:.4}&current=temperature_2m,weather_code,is_day&timezone=auto&timeformat=unixtime",
        place.latitude, place.longitude
    )
}

#[derive(Deserialize)]
struct ForecastResponse {
    utc_offset_seconds: i32,
    timezone: String,
    current: CurrentBlock,
}

#[derive(Deserialize)]
struct CurrentBlock {
    time: i64,
    temperature_2m: f64,
    weather_code: u16,
    is_day: i64,
}

/// Valida e normaliza a resposta da Open-Meteo em [`WeatherNow`].
///
/// Rejeita JSON inválido ou truncado, temperatura fora de -90..=60 °C, código
/// WMO acima de 99, `is_day` fora de 0/1, instante negativo, fuso vazio e
/// deslocamento UTC fora de -12 h..=+14 h.
pub fn parse_forecast(body: &[u8]) -> Result<WeatherNow, WeatherError> {
    let parsed: ForecastResponse = serde_json::from_slice(body)
        .map_err(|_| WeatherError::InvalidResponse("JSON inválido da Open-Meteo".into()))?;
    let current = parsed.current;
    if !current.temperature_2m.is_finite()
        || !(f64::from(MIN_TEMP_C)..=f64::from(MAX_TEMP_C)).contains(&current.temperature_2m)
    {
        return Err(WeatherError::InvalidResponse(
            "temperatura fora da faixa de -90 a 60 °C".into(),
        ));
    }
    if current.weather_code > MAX_WEATHER_CODE {
        return Err(WeatherError::InvalidResponse(
            "código WMO acima de 99".into(),
        ));
    }
    let is_day = match current.is_day {
        0 => false,
        1 => true,
        _ => {
            return Err(WeatherError::InvalidResponse(
                "is_day deve ser 0 ou 1".into(),
            ));
        }
    };
    if current.time < 0 {
        return Err(WeatherError::InvalidResponse(
            "instante de observação negativo".into(),
        ));
    }
    if !(MIN_UTC_OFFSET_SECONDS..=MAX_UTC_OFFSET_SECONDS).contains(&parsed.utc_offset_seconds) {
        return Err(WeatherError::InvalidResponse(
            "deslocamento UTC fora da faixa válida".into(),
        ));
    }
    if parsed.timezone.trim().is_empty() {
        return Err(WeatherError::InvalidResponse("fuso horário vazio".into()));
    }
    let provider = WeatherProviderId::OpenMeteo;
    Ok(WeatherNow {
        temp_c: current.temperature_2m as f32,
        code: current.weather_code,
        is_day,
        observed_at_unix: current.time,
        utc_offset_seconds: parsed.utc_offset_seconds,
        timezone: parsed.timezone,
        provider,
        attribution: provider.attribution(),
    })
}

pub(crate) fn fetch_current(
    client: &dyn HttpClient,
    place: &Place,
) -> Result<WeatherNow, WeatherError> {
    let url = forecast_url(place);
    let response = client
        .get(&url, &[("Accept", "application/json")])
        .map_err(transport_error)?;
    check_success(&response)?;
    parse_forecast(&response.body)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::*;
    use super::super::{WEATHER_ATTRIBUTION, WeatherError, WeatherProviderId};
    use super::*;
    use crate::domain::WeatherCondition;

    #[test]
    fn open_meteo_url_uses_unixtime_and_current_fields() {
        let place = sample_manual_place();
        let url = forecast_url(&place);
        assert!(
            url.starts_with("https://api.open-meteo.com/v1/forecast?"),
            "{url}"
        );
        assert!(url.contains("latitude=-23.5500"), "{url}");
        assert!(url.contains("longitude=-46.6300"), "{url}");
        assert!(
            url.contains("current=temperature_2m,weather_code,is_day"),
            "{url}"
        );
        assert!(url.contains("timezone=auto"), "{url}");
        assert!(url.contains("timeformat=unixtime"), "{url}");
    }

    #[test]
    fn parses_open_meteo_current() {
        let now = parse_forecast(fixture("open_meteo.json").as_bytes()).unwrap();
        assert!((now.temp_c - 29.3).abs() < 1e-4, "{}", now.temp_c);
        assert_eq!(now.code, 0);
        assert!(!now.is_day);
        assert_eq!(now.observed_at_unix, 1_798_413_300);
        assert_eq!(now.utc_offset_seconds, -10_800);
        assert_eq!(now.timezone, "America/Sao_Paulo");
        assert_eq!(now.provider, WeatherProviderId::OpenMeteo);
        assert_eq!(now.attribution, WEATHER_ATTRIBUTION);
        assert_eq!(now.condition(), WeatherCondition::ClearNight);
    }

    #[test]
    fn open_meteo_rejects_out_of_range_values_and_truncated_json() {
        let source = fixture("open_meteo.json");
        let check = |needle: &str, replacement: &str| {
            let mutated = source.replacen(needle, replacement, 1);
            assert_ne!(mutated, source, "mutação não encontrada: {needle}");
            let err = parse_forecast(mutated.as_bytes()).unwrap_err();
            assert!(matches!(err, WeatherError::InvalidResponse(_)), "{err:?}");
        };
        check("\"temperature_2m\": 29.3", "\"temperature_2m\": -90.1");
        check("\"temperature_2m\": 29.3", "\"temperature_2m\": 60.1");
        check("\"weather_code\": 0", "\"weather_code\": 100");
        check("\"is_day\": 0", "\"is_day\": 2");
        check("\"is_day\": 0", "\"is_day\": -1");
        check("\"is_day\": 0", "\"is_day\": true");
        check(
            "\"utc_offset_seconds\": -10800",
            "\"utc_offset_seconds\": 999999",
        );

        let cut = &source[..source.len() / 2];
        assert!(
            matches!(
                parse_forecast(cut.as_bytes()),
                Err(WeatherError::InvalidResponse(_))
            ),
            "JSON truncado deveria falhar"
        );
        assert!(matches!(
            parse_forecast(b""),
            Err(WeatherError::InvalidResponse(_))
        ));

        let low = source.replacen("\"temperature_2m\": 29.3", "\"temperature_2m\": -90.0", 1);
        assert!((parse_forecast(low.as_bytes()).unwrap().temp_c + 90.0).abs() < 1e-4);
        let high = source.replacen("\"temperature_2m\": 29.3", "\"temperature_2m\": 60.0", 1);
        assert!((parse_forecast(high.as_bytes()).unwrap().temp_c - 60.0).abs() < 1e-4);
        let code99 = source.replacen("\"weather_code\": 0", "\"weather_code\": 99", 1);
        assert_eq!(parse_forecast(code99.as_bytes()).unwrap().code, 99);
        let day = source.replacen("\"is_day\": 0", "\"is_day\": 1", 1);
        assert!(parse_forecast(day.as_bytes()).unwrap().is_day);
    }
}
