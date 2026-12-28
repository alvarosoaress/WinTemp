//! Textos compartilhados entre o coordenador, a bandeja e o painel.
//!
//! O idioma padrão é inglês; português do Brasil é uma opção explícita salva em
//! `Config::language`. Tudo que é gerado fora do painel (clima, dicas, menus
//! nativos e erros de comando) passa por aqui para acompanhar a mesma escolha.

use serde::{Deserialize, Serialize};

use crate::weather::Freshness;

/// Códigos de saída do auxiliar de CPU compartilhados com o painel.
pub const EXIT_OK_INSTALL: i32 = 0;
pub const EXIT_PAWNIO: i32 = 2;
pub const EXIT_COPY: i32 = 3;
pub const EXIT_SERVICE: i32 = 4;
pub const EXIT_NO_READING: i32 = 5;
pub const EXIT_NOT_ADMIN: i32 = 6;
pub const EXIT_OK_REMOVE: i32 = 10;
pub const EXIT_PARTIAL_REMOVE: i32 = 11;
pub const EXIT_CANCELLED: i32 = 1223;
pub const EXIT_ELEVATED_TIMEOUT: i32 = -1;
pub const EXIT_LAUNCH_FAILED: i32 = -2;

/// Idioma da interface e dos textos gerados pelo app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "pt_br")]
    PortugueseBrazil,
}

impl Language {
    /// Idiomas oferecidos no painel, na ordem exibida.
    pub const ALL: [Self; 2] = [Self::English, Self::PortugueseBrazil];

    /// Código aceito pela busca de cidades da Open-Meteo (`language=`).
    pub fn geocode_code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::PortugueseBrazil => "pt",
        }
    }
}

/// Substitui marcadores `{nome}` em um texto traduzido.
pub fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut text = template.to_string();
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

/// Textos fixos e modelos com marcadores para cada idioma.
pub struct Strings {
    pub weather: &'static str,
    pub open_settings: &'static str,
    pub refresh_now: &'static str,
    pub exit: &'static str,
    pub reset_position: &'static str,

    pub weather_loading_label: &'static str,
    pub weather_loading_description: &'static str,
    pub weather_location_missing: &'static str,
    pub weather_offline: &'static str,
    pub weather_unavailable: &'static str,
    pub weather_fresh_note: &'static str,
    pub weather_stale_note: &'static str,
    pub weather_very_stale_note: &'static str,
    pub weather_stale_marker: &'static str,
    pub weather_very_stale_marker: &'static str,

    pub sensor_stale_read: &'static str,
    pub sensor_waiting: &'static str,
    pub sensor_read_failed: &'static str,

    pub attribution_weather: &'static str,
    pub attribution_cc_by: &'static str,
    pub attribution_geocoding: &'static str,
    pub attribution_ipdata: &'static str,
    pub attribution_pawnio: &'static str,

    pub monitor_primary_suffix: &'static str,

    pub error_move_direction: &'static str,
    pub error_search_min_chars: &'static str,
    pub error_location_not_set: &'static str,
    pub error_link_not_allowed: &'static str,
    pub error_city_name_empty: &'static str,
    pub error_latitude_range: &'static str,
    pub error_longitude_range: &'static str,
    pub error_helper_busy: &'static str,
    pub error_too_many_pending: &'static str,
    pub error_weather_rate_limited: &'static str,
    pub error_open_external: &'static str,
    pub error_open_logs: &'static str,
    pub error_autostart: &'static str,

    pub weather_error_network: &'static str,
    pub weather_error_rate_limited_secs: &'static str,
    pub weather_error_rate_limited: &'static str,
    pub weather_error_http: &'static str,
    pub weather_error_invalid_response: &'static str,
    pub weather_error_no_location: &'static str,

    pub store_io: &'static str,
    pub store_invalid_config: &'static str,
    pub store_future_version: &'static str,
    pub store_quarantine_failed: &'static str,
    pub store_serialize: &'static str,

    pub config_future_version: &'static str,
    pub config_invalid_sensors_interval: &'static str,
    pub config_invalid_weather_interval: &'static str,
    pub config_invalid_indicator_order: &'static str,
    pub config_invalid_place_name: &'static str,
    pub config_invalid_place_coords: &'static str,
    pub config_invalid_monitor: &'static str,
    pub config_invalid_tray_position: &'static str,

    pub helper_install_unverified: &'static str,
    pub helper_pawnio_missing: &'static str,
    pub helper_copy_failed: &'static str,
    pub helper_service_failed: &'static str,
    pub helper_no_reading_published: &'static str,
    pub helper_not_admin: &'static str,
    pub helper_removed: &'static str,
    pub helper_partial_remove: &'static str,
    pub helper_cancelled: &'static str,
    pub helper_timeout: &'static str,
    pub helper_launch_failed: &'static str,
    pub helper_unknown_code: &'static str,
    pub helper_no_cpu_reading: &'static str,
    pub helper_read_failed: &'static str,
}

static EN: Strings = Strings {
    weather: "Weather",
    open_settings: "Open settings",
    refresh_now: "Refresh now",
    exit: "Exit",
    reset_position: "Reset position",

    weather_loading_label: "Loading",
    weather_loading_description: "Loading weather data",
    weather_location_missing: "Location not set",
    weather_offline: "No connection",
    weather_unavailable: "Weather unavailable",
    weather_fresh_note: "Updated at {time}",
    weather_stale_note: "Stale · Updated at {time}",
    weather_very_stale_note: "Very stale · Updated at {time}",
    weather_stale_marker: "Stale",
    weather_very_stale_marker: "Very stale",

    sensor_stale_read: "stale reading",
    sensor_waiting: "Waiting for reading",
    sensor_read_failed: "Failed to read sensor",

    attribution_weather: "Weather data: Open-Meteo.com (CC BY 4.0)",
    attribution_cc_by: "CC BY 4.0 License",
    attribution_geocoding: "Open-Meteo Geocoding / GeoNames",
    attribution_ipdata: "IP geolocation by ipdata.co",
    attribution_pawnio: "Install PawnIO",

    monitor_primary_suffix: " (primary)",

    error_move_direction: "Invalid move direction",
    error_search_min_chars: "Type at least 3 characters.",
    error_location_not_set: "Location not set",
    error_link_not_allowed: "Link not allowed",
    error_city_name_empty: "The city name cannot be empty",
    error_latitude_range: "Latitude out of valid range",
    error_longitude_range: "Longitude out of valid range",
    error_helper_busy: "A CPU helper operation is already in progress",
    error_too_many_pending: "Too many pending changes; wait for saving to finish",
    error_weather_rate_limited: "Weather service rate limit reached",
    error_open_external: "Could not open link: {message}",
    error_open_logs: "Could not open logs folder: {message}",
    error_autostart: "Could not update startup: {message}",

    weather_error_network: "Could not reach the weather service. Check your internet connection.",
    weather_error_rate_limited_secs: "Service rate limit reached; try again in {secs} s",
    weather_error_rate_limited: "Service rate limit reached",
    weather_error_http: "The service returned HTTP status {status}",
    weather_error_invalid_response: "The weather service returned an invalid response.",
    weather_error_no_location: "No location set",

    store_io: "Could not save the configuration: {error}",
    store_invalid_config: "Invalid configuration: {error}",
    store_future_version: "The configuration on disk is version {found}, newer than the supported version ({supported}); nothing was overwritten",
    store_quarantine_failed: "Could not preserve the corrupted config.json at {path}: {source}; the original file was not overwritten",
    store_serialize: "Could not serialize the configuration: {error}",

    config_future_version: "The configuration is version {found}, newer than the supported version ({supported})",
    config_invalid_sensors_interval: "Invalid sensor interval: {value} s (use 2, 5, or 10)",
    config_invalid_weather_interval: "Invalid weather interval: {value} min (use 15, 30, or 60)",
    config_invalid_indicator_order: "The indicator order must contain GPU, CPU, and weather once each",
    config_invalid_place_name: "The city name cannot be empty",
    config_invalid_place_coords: "The city coordinates are out of the valid range",
    config_invalid_monitor: "The selected monitor is invalid",
    config_invalid_tray_position: "The strip position is invalid (unknown monitor or distance outside 0 to {max} DIP)",

    helper_install_unverified: "The CPU helper was installed; the CPU reading has not been verified yet.",
    helper_pawnio_missing: "The PawnIO driver was not found. Install PawnIO and try again.",
    helper_copy_failed: "Could not copy the CPU helper files. Check disk space and try again.",
    helper_service_failed: "Could not create or start the MonitorDeBarraCpu service. Restart Windows and try again.",
    helper_no_reading_published: "The service started but did not publish a valid CPU reading. Restart Windows and check.",
    helper_not_admin: "Administrator permission is required to install or remove the CPU helper.",
    helper_removed: "CPU helper removed.",
    helper_partial_remove: "CPU helper removal was incomplete. Restart Windows and try again.",
    helper_cancelled: "The operation was cancelled.",
    helper_timeout: "The CPU helper timed out after 240 s.",
    helper_launch_failed: "Could not start the elevated CPU helper process.",
    helper_unknown_code: "CPU helper error (code {code}).",
    helper_no_cpu_reading: "No CPU reading",
    helper_read_failed: "Failed to read the CPU",
};

static PT_BR: Strings = Strings {
    weather: "Clima",
    open_settings: "Abrir configurações",
    refresh_now: "Atualizar agora",
    exit: "Sair",
    reset_position: "Redefinir posição",

    weather_loading_label: "Carregando",
    weather_loading_description: "Carregando dados do clima",
    weather_location_missing: "Localização não definida",
    weather_offline: "Sem conexão",
    weather_unavailable: "Clima indisponível",
    weather_fresh_note: "Atualizado às {time}",
    weather_stale_note: "Desatualizado · Atualizado às {time}",
    weather_very_stale_note: "Muito desatualizado · Atualizado às {time}",
    weather_stale_marker: "Desatualizado",
    weather_very_stale_marker: "Muito desatualizado",

    sensor_stale_read: "leitura atrasada",
    sensor_waiting: "Aguardando leitura",
    sensor_read_failed: "Falha ao ler o sensor",

    attribution_weather: "Dados meteorológicos: Open-Meteo.com (CC BY 4.0)",
    attribution_cc_by: "Licença CC BY 4.0",
    attribution_geocoding: "Open-Meteo Geocoding / GeoNames",
    attribution_ipdata: "IP geolocation by ipdata.co",
    attribution_pawnio: "Instalar PawnIO",

    monitor_primary_suffix: " (principal)",

    error_move_direction: "direção de movimento inválida",
    error_search_min_chars: "A busca precisa de pelo menos 3 caracteres",
    error_location_not_set: "Localização não definida",
    error_link_not_allowed: "Link não permitido",
    error_city_name_empty: "O nome da cidade não pode ficar vazio",
    error_latitude_range: "Latitude fora da faixa válida",
    error_longitude_range: "Longitude fora da faixa válida",
    error_helper_busy: "Já existe uma operação do auxiliar de CPU em andamento",
    error_too_many_pending: "Muitas alterações pendentes; aguarde a gravação terminar",
    error_weather_rate_limited: "Limite do serviço de clima atingido",
    error_open_external: "Não foi possível abrir o link: {message}",
    error_open_logs: "Não foi possível abrir a pasta de logs: {message}",
    error_autostart: "Não foi possível atualizar a inicialização: {message}",

    weather_error_network: "Não foi possível acessar o serviço de clima. Verifique sua conexão.",
    weather_error_rate_limited_secs: "Limite do serviço atingido; tente de novo em {secs} s",
    weather_error_rate_limited: "Limite do serviço atingido",
    weather_error_http: "O serviço respondeu com status HTTP {status}",
    weather_error_invalid_response: "O serviço de clima retornou uma resposta inválida.",
    weather_error_no_location: "Nenhuma localização definida",

    store_io: "Não foi possível gravar a configuração: {error}",
    store_invalid_config: "Configuração inválida: {error}",
    store_future_version: "A configuração em disco é da versão {found}, mais nova que a suportada ({supported}); nada foi sobrescrito",
    store_quarantine_failed: "Não foi possível preservar o config.json corrompido em {path}: {source}; o arquivo original não foi sobrescrito",
    store_serialize: "Não foi possível serializar a configuração: {error}",

    config_future_version: "A configuração é da versão {found}, mais nova que a suportada ({supported})",
    config_invalid_sensors_interval: "Intervalo dos sensores inválido: {value} s (use 2, 5 ou 10)",
    config_invalid_weather_interval: "Intervalo do clima inválido: {value} min (use 15, 30 ou 60)",
    config_invalid_indicator_order: "A ordem dos indicadores deve conter GPU, CPU e clima uma vez cada",
    config_invalid_place_name: "O nome da cidade não pode ficar vazio",
    config_invalid_place_coords: "As coordenadas da cidade estão fora da faixa válida",
    config_invalid_monitor: "O monitor escolhido é inválido",
    config_invalid_tray_position: "A posição da faixa é inválida (monitor desconhecido ou distância fora de 0 a {max} DIP)",

    helper_install_unverified: "O auxiliar de CPU foi instalado; a leitura da CPU ainda não foi verificada.",
    helper_pawnio_missing: "O driver PawnIO não foi encontrado. Instale o PawnIO e tente novamente.",
    helper_copy_failed: "Não foi possível copiar os arquivos do auxiliar de CPU. Verifique o espaço em disco e tente novamente.",
    helper_service_failed: "Não foi possível criar ou iniciar o serviço MonitorDeBarraCpu. Reinicie o Windows e tente novamente.",
    helper_no_reading_published: "O serviço foi iniciado, mas não publicou uma leitura válida da CPU. Reinicie o Windows e verifique.",
    helper_not_admin: "Permissão de administrador necessária para instalar ou remover o auxiliar de CPU.",
    helper_removed: "Auxiliar de CPU removido.",
    helper_partial_remove: "A remoção do auxiliar de CPU ficou incompleta. Reinicie o Windows e tente novamente.",
    helper_cancelled: "A operação foi cancelada.",
    helper_timeout: "O auxiliar de CPU excedeu o tempo limite de 240 s.",
    helper_launch_failed: "Não foi possível iniciar o processo elevado do auxiliar de CPU.",
    helper_unknown_code: "Falha no auxiliar de CPU (código {code}).",
    helper_no_cpu_reading: "Sem leitura da CPU",
    helper_read_failed: "Falha ao ler a CPU",
};

/// Textos do idioma escolhido.
pub fn strings(language: Language) -> &'static Strings {
    match language {
        Language::English => &EN,
        Language::PortugueseBrazil => &PT_BR,
    }
}

/// Nota de frescor do clima: `Updated at 12:30`, `Stale · Updated at 12:30`...
pub fn freshness_note(language: Language, time: &str, freshness: Freshness) -> Option<String> {
    let t = strings(language);
    match freshness {
        Freshness::Missing => None,
        Freshness::Fresh => Some(fill(t.weather_fresh_note, &[("time", time)])),
        Freshness::Stale => Some(fill(t.weather_stale_note, &[("time", time)])),
        Freshness::VeryOld => Some(fill(t.weather_very_stale_note, &[("time", time)])),
    }
}

/// Garante que uma descrição de clima velho contenha o marcador de atraso.
pub fn ensure_weather_freshness_note(
    language: Language,
    base: String,
    freshness: Freshness,
) -> String {
    let t = strings(language);
    let lower = base.to_lowercase();
    match freshness {
        Freshness::Stale if !lower.contains(&t.weather_stale_marker.to_lowercase()) => {
            format!("{base} · {}", t.weather_stale_marker)
        }
        Freshness::VeryOld if !lower.contains(&t.weather_very_stale_marker.to_lowercase()) => {
            format!("{base} · {}", t.weather_very_stale_marker)
        }
        _ => base,
    }
}

/// Mensagem para um código de saída do auxiliar de CPU.
pub fn helper_exit_message(language: Language, code: i32) -> String {
    let t = strings(language);
    match code {
        EXIT_OK_INSTALL => t.helper_install_unverified.to_string(),
        EXIT_PAWNIO => t.helper_pawnio_missing.to_string(),
        EXIT_COPY => t.helper_copy_failed.to_string(),
        EXIT_SERVICE => t.helper_service_failed.to_string(),
        EXIT_NO_READING => t.helper_no_reading_published.to_string(),
        EXIT_NOT_ADMIN => t.helper_not_admin.to_string(),
        EXIT_OK_REMOVE => t.helper_removed.to_string(),
        EXIT_PARTIAL_REMOVE => t.helper_partial_remove.to_string(),
        EXIT_CANCELLED => t.helper_cancelled.to_string(),
        EXIT_ELEVATED_TIMEOUT => t.helper_timeout.to_string(),
        EXIT_LAUNCH_FAILED => t.helper_launch_failed.to_string(),
        other => fill(t.helper_unknown_code, &[("code", &other.to_string())]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_language_is_english_and_serializes_as_en() {
        assert_eq!(Language::default(), Language::English);
        assert_eq!(serde_json::to_string(&Language::English).unwrap(), "\"en\"");
        assert_eq!(
            serde_json::to_string(&Language::PortugueseBrazil).unwrap(),
            "\"pt_br\""
        );
        assert_eq!(Language::English.geocode_code(), "en");
        assert_eq!(Language::PortugueseBrazil.geocode_code(), "pt");
    }

    #[test]
    fn shared_labels_and_placeholders_follow_language() {
        assert_eq!(strings(Language::English).weather, "Weather");
        assert_eq!(strings(Language::PortugueseBrazil).weather, "Clima");
        assert_eq!(
            fill(
                strings(Language::English).weather_stale_note,
                &[("time", "12:30")]
            ),
            "Stale · Updated at 12:30"
        );
        assert_eq!(
            fill(
                strings(Language::PortugueseBrazil).weather_stale_note,
                &[("time", "12:30")]
            ),
            "Desatualizado · Atualizado às 12:30"
        );
        assert_eq!(
            helper_exit_message(Language::English, EXIT_NO_READING),
            "The service started but did not publish a valid CPU reading. Restart Windows and check."
        );
        assert_eq!(
            helper_exit_message(Language::PortugueseBrazil, EXIT_CANCELLED),
            "A operação foi cancelada."
        );
    }
}
