//! Geolocalização aproximada por IP com fallback em série.
//!
//! Ordem: `ipwho.is` -> `ipdata.free` -> `freeipapi.com`. A primeira resposta
//! válida encerra a consulta. Coordenadas são arredondadas para 2 casas e o IP
//! nunca é guardado. O `timezone` do `freeipapi` não é usado (não é confiável);
//! a Open-Meteo informa o fuso na resposta do clima.

use serde::Deserialize;

use super::{WeatherError, retry_after_from_headers, transport_error};
use crate::config::{Place, PlaceSource};
use crate::net::{HttpClient, HttpResponse};

/// Endpoint do ipwho.is.
pub const IPWHO_URL: &str = "https://ipwho.is/";
/// Endpoint do ipdata.free.
pub const IPDATA_URL: &str = "https://ipdata.free/";
/// Endpoint do freeipapi.com.
pub const FREEIPAPI_URL: &str = "https://freeipapi.com/api/json";

type Parser = fn(&[u8]) -> Result<Place, String>;

const PROVIDERS: [(&str, Parser); 3] = [
    (IPWHO_URL, parse_ipwho),
    (IPDATA_URL, parse_ipdata),
    (FREEIPAPI_URL, parse_freeipapi),
];

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

fn round_coordinate(value: f64) -> f64 {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn build_place(
    name: Option<String>,
    admin1: Option<String>,
    country_code: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    timezone: Option<String>,
    source: PlaceSource,
) -> Result<Place, String> {
    let name = name
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
        .ok_or_else(|| "cidade ausente".to_string())?;
    let latitude = latitude
        .filter(|value| value.is_finite() && (-90.0..=90.0).contains(value))
        .ok_or_else(|| "latitude ausente ou fora da faixa".to_string())?;
    let longitude = longitude
        .filter(|value| value.is_finite() && (-180.0..=180.0).contains(value))
        .ok_or_else(|| "longitude ausente ou fora da faixa".to_string())?;
    Ok(Place {
        name,
        admin1: non_empty(admin1),
        country_code: non_empty(country_code).map(|code| code.trim().to_ascii_uppercase()),
        latitude: round_coordinate(latitude),
        longitude: round_coordinate(longitude),
        timezone: non_empty(timezone),
        source,
    })
}

#[derive(Deserialize)]
struct IpWhoResponse {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    city: Option<String>,
    #[serde(default)]
    region: Option<String>,
    #[serde(default)]
    country_code: Option<String>,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
    #[serde(default)]
    timezone: Option<IpWhoTimezone>,
}

#[derive(Deserialize)]
struct IpWhoTimezone {
    #[serde(default)]
    id: Option<String>,
}

fn parse_ipwho(body: &[u8]) -> Result<Place, String> {
    let parsed: IpWhoResponse =
        serde_json::from_slice(body).map_err(|_| "JSON inválido do ipwho.is".to_string())?;
    if !parsed.success {
        return Err("ipwho.is recusou a consulta".into());
    }
    build_place(
        parsed.city,
        parsed.region,
        parsed.country_code,
        parsed.latitude,
        parsed.longitude,
        parsed.timezone.and_then(|timezone| timezone.id),
        PlaceSource::IpWhoIs,
    )
}

#[derive(Deserialize)]
#[serde(untagged)]
enum IpDataTimezone {
    Text(String),
    Object {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        name: Option<String>,
    },
}

impl IpDataTimezone {
    fn into_name(self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text),
            Self::Object { id, name } => id.or(name),
        }
    }
}

#[derive(Deserialize)]
struct IpDataResponse {
    #[serde(default)]
    city: Option<String>,
    #[serde(default)]
    region: Option<String>,
    #[serde(default, alias = "country_code")]
    country: Option<String>,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
    #[serde(default, alias = "time_zone")]
    timezone: Option<IpDataTimezone>,
}

fn parse_ipdata(body: &[u8]) -> Result<Place, String> {
    let parsed: IpDataResponse =
        serde_json::from_slice(body).map_err(|_| "JSON inválido do ipdata.free".to_string())?;
    build_place(
        parsed.city,
        parsed.region,
        parsed.country,
        parsed.latitude,
        parsed.longitude,
        parsed.timezone.and_then(IpDataTimezone::into_name),
        PlaceSource::IpData,
    )
}

#[derive(Deserialize)]
struct FreeIpApiResponse {
    #[serde(default, rename = "cityName")]
    city_name: Option<String>,
    #[serde(default, rename = "regionName")]
    region_name: Option<String>,
    #[serde(default, rename = "countryCode")]
    country_code: Option<String>,
    #[serde(default)]
    latitude: Option<f64>,
    #[serde(default)]
    longitude: Option<f64>,
}

fn parse_freeipapi(body: &[u8]) -> Result<Place, String> {
    let parsed: FreeIpApiResponse =
        serde_json::from_slice(body).map_err(|_| "JSON inválido do freeipapi".to_string())?;
    // `timeZones` do freeipapi não é um fuso IANA único confiável; fica None.
    build_place(
        parsed.city_name,
        parsed.region_name,
        parsed.country_code,
        parsed.latitude,
        parsed.longitude,
        None,
        PlaceSource::FreeIpApi,
    )
}

fn provider_failure(response: &HttpResponse) -> WeatherError {
    if response.status == 429 {
        WeatherError::RateLimited {
            retry_after_secs: retry_after_from_headers(&response.headers),
        }
    } else {
        WeatherError::Http {
            status: response.status,
            retry_after_secs: retry_after_from_headers(&response.headers),
        }
    }
}

/// Consulta os provedores de IP em série até um responder um lugar válido.
pub(crate) fn locate(client: &dyn HttpClient) -> Result<Place, WeatherError> {
    let mut last_error: Option<WeatherError> = None;
    let mut rate_limit: Option<WeatherError> = None;
    for (url, parse) in PROVIDERS {
        let response = match client.get(url, &[("Accept", "application/json")]) {
            Ok(response) => response,
            Err(error) => {
                last_error = Some(transport_error(error));
                continue;
            }
        };
        if response.status != 200 {
            let error = provider_failure(&response);
            if matches!(error, WeatherError::RateLimited { .. }) {
                rate_limit = Some(error.clone());
            }
            last_error = Some(error);
            continue;
        }
        match parse(&response.body) {
            Ok(place) => return Ok(place),
            Err(detail) => {
                last_error = Some(WeatherError::InvalidResponse(detail));
            }
        }
    }
    // Se algum provedor respondeu 429, o Retry-After dele guia o backoff.
    Err(rate_limit
        .or(last_error)
        .unwrap_or_else(|| WeatherError::Network("geolocalização indisponível".into())))
}

#[cfg(test)]
mod tests {
    use super::super::WeatherError;
    use super::super::test_support::*;
    use super::*;
    use crate::config::PlaceSource;

    #[test]
    fn parses_recorded_ip_fixtures_and_rounds_coordinates() {
        let who = parse_ipwho(fixture("ipwho.json").as_bytes()).unwrap();
        assert_eq!(who.name, "Belo Horizonte");
        assert_eq!(who.admin1.as_deref(), Some("Minas Gerais"));
        assert_eq!(who.country_code.as_deref(), Some("BR"));
        assert_eq!(who.latitude, -19.92);
        assert_eq!(who.longitude, -43.94);
        assert_eq!(who.timezone.as_deref(), Some("America/Sao_Paulo"));
        assert_eq!(who.source, PlaceSource::IpWhoIs);

        let data = parse_ipdata(fixture("ipdata.json").as_bytes()).unwrap();
        assert_eq!(data.name, "Belo Horizonte");
        assert_eq!(data.admin1.as_deref(), Some("Minas Gerais"));
        assert_eq!(data.country_code.as_deref(), Some("BR"));
        assert_eq!(data.latitude, -19.92);
        assert_eq!(data.longitude, -43.94);
        assert_eq!(data.timezone.as_deref(), Some("America/Sao_Paulo"));
        assert_eq!(data.source, PlaceSource::IpData);

        let free = parse_freeipapi(fixture("freeipapi.json").as_bytes()).unwrap();
        assert_eq!(free.name, "Caeté");
        assert_eq!(free.admin1.as_deref(), Some("Minas Gerais"));
        assert_eq!(free.country_code.as_deref(), Some("BR"));
        assert_eq!(free.latitude, -19.88);
        assert_eq!(free.longitude, -43.67);
        assert_eq!(
            free.timezone, None,
            "freeipapi não tem fuso único confiável"
        );
        assert_eq!(free.source, PlaceSource::FreeIpApi);
    }

    #[test]
    fn ip_parsers_reject_refusals_invalid_coordinates_and_truncated_json() {
        assert!(parse_ipwho(br#"{"success":false,"message":"reserved range"}"#).is_err());
        assert!(
            parse_ipwho(br#"{"success":true,"city":"","latitude":-19.9,"longitude":-43.9}"#)
                .is_err()
        );
        assert!(
            parse_ipwho(br#"{"success":true,"city":"X","latitude":95.0,"longitude":-43.9}"#)
                .is_err()
        );
        assert!(
            parse_ipwho(br#"{"success":true,"city":"X","latitude":-19.9,"longitude":-43.9"#)
                .is_err()
        );
        assert!(
            parse_ipwho(br#"{"success":true,"city":"X","latitude":"-19.9","longitude":-43.9}"#)
                .is_err()
        );
        assert!(parse_ipdata(br#"{"city":"X","latitude":0.0}"#).is_err());
        assert!(parse_ipdata(br#"lixo"#).is_err());
        assert!(parse_freeipapi(br#"{"cityName":"X","latitude":-19.9}"#).is_err());
        let fixture_text = fixture("freeipapi.json");
        let truncated = &fixture_text[..fixture_text.len() / 2];
        assert!(parse_freeipapi(truncated.as_bytes()).is_err());

        let minimal =
            parse_ipwho(br#"{"success":true,"city":"X","latitude":-19.9,"longitude":-43.9}"#)
                .unwrap();
        assert_eq!(minimal.admin1, None);
        assert_eq!(minimal.country_code, None);
        assert_eq!(minimal.timezone, None);
    }

    #[test]
    fn locate_returns_error_when_all_providers_fail() {
        let client = FakeClient::new(|_| Ok(response(500, &[], "")));
        let err = locate(client.as_ref()).unwrap_err();
        assert!(
            matches!(err, WeatherError::Http { status: 500, .. }),
            "{err:?}"
        );
        assert_eq!(client.call_count(), 3);

        let network = FakeClient::new(|_| Err(crate::net::HttpError::Network("offline".into())));
        let err = locate(network.as_ref()).unwrap_err();
        assert!(matches!(err, WeatherError::Network(_)), "{err:?}");
        assert_eq!(network.call_count(), 3);
    }
}
