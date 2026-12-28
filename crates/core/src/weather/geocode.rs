//! Geocodificação de cidades pela API pública da Open-Meteo.
//!
//! Consulta só é feita a partir de 3 caracteres (após `trim`); no máximo 5
//! lugares são devolvidos, em pt-BR.

use serde::Deserialize;

use super::{WeatherError, check_success, transport_error};
use crate::config::{Place, PlaceSource};
use crate::i18n::{Language, strings};
use crate::net::HttpClient;

/// Endpoint de busca da Open-Meteo Geocoding.
pub const GEOCODING_ENDPOINT: &str = "https://geocoding-api.open-meteo.com/v1/search";
/// Quantidade máxima de resultados devolvidos.
pub const GEOCODING_MAX_RESULTS: usize = 5;

const MIN_QUERY_CHARS: usize = 3;

/// Codifica uma consulta para o parâmetro `name` (UTF-8, percent-encoding).
pub(crate) fn encode_query(query: &str) -> String {
    let mut encoded = String::with_capacity(query.len());
    for byte in query.as_bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            encoded.push(*byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn search_url(trimmed_query: &str, language: Language) -> String {
    format!(
        "{GEOCODING_ENDPOINT}?name={}&count={GEOCODING_MAX_RESULTS}&language={}&format=json",
        encode_query(trimmed_query),
        language.geocode_code()
    )
}

#[derive(Deserialize)]
struct GeocodeResponse {
    #[serde(default)]
    results: Option<Vec<GeocodeResult>>,
}

#[derive(Deserialize)]
struct GeocodeResult {
    name: String,
    #[serde(default)]
    admin1: Option<String>,
    #[serde(default)]
    country_code: Option<String>,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    timezone: Option<String>,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

/// Busca lugares pelo nome no idioma escolhido. Devolve no máximo 5; zero resultados vira `Ok(vec![])`.
pub(crate) fn search(
    client: &dyn HttpClient,
    query: &str,
    language: Language,
) -> Result<Vec<Place>, WeatherError> {
    let trimmed = query.trim();
    if trimmed.chars().count() < MIN_QUERY_CHARS {
        return Err(WeatherError::InvalidInput(
            strings(language).error_search_min_chars.to_string(),
        ));
    }
    let url = search_url(trimmed, language);
    let response = client
        .get(&url, &[("Accept", "application/json")])
        .map_err(transport_error)?;
    check_success(&response)?;
    let parsed: GeocodeResponse = serde_json::from_slice(&response.body).map_err(|_| {
        WeatherError::InvalidResponse("JSON inválido da geocodificação da Open-Meteo".into())
    })?;
    let results = parsed.results.unwrap_or_default();
    let mut places = Vec::with_capacity(results.len().min(GEOCODING_MAX_RESULTS));
    for result in results {
        if places.len() == GEOCODING_MAX_RESULTS {
            break;
        }
        let name = result.name.trim();
        let coordinates_ok = result.latitude.is_finite()
            && (-90.0..=90.0).contains(&result.latitude)
            && result.longitude.is_finite()
            && (-180.0..=180.0).contains(&result.longitude);
        if name.is_empty() || !coordinates_ok {
            continue;
        }
        places.push(Place {
            name: name.to_string(),
            admin1: non_empty(result.admin1),
            country_code: non_empty(result.country_code),
            latitude: result.latitude,
            longitude: result.longitude,
            timezone: non_empty(result.timezone),
            source: PlaceSource::Manual,
        });
    }
    Ok(places)
}

#[cfg(test)]
mod tests {
    use super::super::WeatherEngine;
    use super::super::WeatherError;
    use super::super::test_support::*;
    use super::*;
    use crate::config::PlaceSource;

    #[test]
    fn geocoding_uses_selected_language_and_limits_to_five() {
        let client = FakeClient::new(|url| {
            if url.starts_with("https://geocoding-api.open-meteo.com/v1/search?") {
                Ok(json_response(fixture("geocode.json")))
            } else {
                panic!("URL inesperada: {url}")
            }
        });
        let temp = TempDir::new("geocode-engine");
        let engine = WeatherEngine::new(client.clone(), temp.path("weather-cache.json"));
        let places = engine
            .search_places("São Paulo", Language::PortugueseBrazil)
            .unwrap();
        assert_eq!(places.len(), 3);
        let first = &places[0];
        assert_eq!(first.name, "São Paulo");
        assert_eq!(first.admin1.as_deref(), Some("São Paulo"));
        assert_eq!(first.country_code.as_deref(), Some("BR"));
        assert_eq!(first.latitude, -23.5475);
        assert_eq!(first.longitude, -46.63611);
        assert_eq!(first.timezone.as_deref(), Some("America/Sao_Paulo"));
        assert_eq!(first.source, PlaceSource::Manual);
        assert_eq!(places[1].name, "São Paulo do Potengi");

        let urls = client.urls();
        assert_eq!(urls.len(), 1);
        let url = &urls[0];
        assert!(
            url.starts_with(
                "https://geocoding-api.open-meteo.com/v1/search?name=S%C3%A3o%20Paulo&"
            ),
            "{url}"
        );
        assert!(url.contains("count=5"), "{url}");
        assert!(url.contains("language=pt"), "{url}");
        assert!(!url.contains("pt-BR"), "{url}");
        assert!(url.contains("format=json"), "{url}");

        let many: Vec<String> = (0..7)
            .map(|index| {
                format!(
                    r#"{{"id":{index},"name":"Cidade {index}","latitude":-20.0,"longitude":-44.0,"country_code":"BR","admin1":"MG","timezone":"America/Sao_Paulo"}}"#
                )
            })
            .collect();
        let body = format!("{{\"results\":[{}]}}", many.join(","));
        let limited_client = FakeClient::new(move |_| Ok(json_response(&body)));
        let limited = search(
            limited_client.as_ref(),
            "cidade",
            Language::PortugueseBrazil,
        )
        .unwrap();
        assert_eq!(limited.len(), 5);
        assert_eq!(limited[0].name, "Cidade 0");
        assert_eq!(limited[4].name, "Cidade 4");

        let english_client = FakeClient::new(|_| Ok(json_response(r#"{"results":[]}"#)));
        let _ = search(english_client.as_ref(), "London", Language::English).unwrap();
        assert!(
            english_client.urls()[0].contains("language=en"),
            "{}",
            english_client.urls()[0]
        );
    }

    #[test]
    fn geocoding_returns_empty_for_zero_results() {
        for body in [
            r#"{"generationtime_ms":0.1}"#,
            r#"{"results":[]}"#,
            r#"{"results":null}"#,
        ] {
            let client = FakeClient::new(move |_| Ok(json_response(body)));
            let places = search(client.as_ref(), "xyz", Language::English).unwrap();
            assert!(places.is_empty(), "{body}: {places:?}");
        }
    }

    #[test]
    fn geocoding_rejects_short_query_without_http() {
        let client = FakeClient::new(|url| panic!("não deveria chamar HTTP: {url}"));
        for query in ["", "   ", "a", "ab", "  ab  ", "á"] {
            let err = search(client.as_ref(), query, Language::English).unwrap_err();
            assert!(
                matches!(err, WeatherError::InvalidInput(_)),
                "{query:?} -> {err:?}"
            );
        }
        assert_eq!(client.call_count(), 0);

        let ok_client = FakeClient::new(|_| Ok(json_response(r#"{"results":[]}"#)));
        assert!(
            search(ok_client.as_ref(), "  São  ", Language::English)
                .unwrap()
                .is_empty()
        );
        assert_eq!(ok_client.call_count(), 1);
        assert!(
            ok_client.urls()[0].contains("name=S%C3%A3o&"),
            "{}",
            ok_client.urls()[0]
        );
    }

    #[test]
    fn geocoding_maps_errors_and_rejects_hostile_json() {
        let network = FakeClient::new(|_| Err(crate::net::HttpError::Network("offline".into())));
        assert!(matches!(
            search(network.as_ref(), "cidade", Language::English),
            Err(WeatherError::Network(_))
        ));

        let rate = FakeClient::new(|_| Ok(response(429, &[("Retry-After", "11")], "")));
        let err = search(rate.as_ref(), "cidade", Language::English).unwrap_err();
        assert_eq!(
            err,
            WeatherError::RateLimited {
                retry_after_secs: Some(11)
            }
        );

        let server = FakeClient::new(|_| Ok(response(500, &[], "erro")));
        assert_eq!(
            search(server.as_ref(), "cidade", Language::English).unwrap_err(),
            WeatherError::Http {
                status: 500,
                retry_after_secs: None
            }
        );

        let garbage = FakeClient::new(|_| Ok(json_response("<html>captive portal</html>")));
        assert!(matches!(
            search(garbage.as_ref(), "cidade", Language::English),
            Err(WeatherError::InvalidResponse(_))
        ));

        let truncated = FakeClient::new(|_| Ok(json_response(r#"{"results":[{"name":"São"#)));
        assert!(matches!(
            search(truncated.as_ref(), "cidade", Language::English),
            Err(WeatherError::InvalidResponse(_))
        ));
    }
}
