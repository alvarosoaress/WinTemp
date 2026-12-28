//! Regras puras do coordenador: montagem do snapshot, validação de comandos,
//! aplicação de mudanças e descanso do "Atualizar agora" do clima.
//!
//! Este módulo não acessa Windows, rede nem disco.

use monitor_core::config::{
    Config, ConfigError, IconConfig, Language, LocationSetting, Place, PlaceSource, RefreshKind,
};
use monitor_core::cpu_ipc::{CpuIpcError, CpuReading};
use monitor_core::domain::{
    IndicatorKind, IndicatorState, IndicatorView, MonitorInfo, PlacementMode, ReadingState,
    UNAVAILABLE_TEXT, UnavailableReason, WeatherIcon, format_temp_full, format_temp_strip,
};
use monitor_core::i18n::{
    EXIT_NO_READING, ensure_weather_freshness_note as ensure_freshness_note, freshness_note,
    helper_exit_message, strings,
};
use monitor_core::ui_ipc::{
    AppSnapshot, AttributionLink, ConfigLoadStatus, HelperStatus, ReadingsView, SaveStatus,
    UiCommand, UiError, UiErrorCode, UiValue, WeatherView,
};
use monitor_core::weather::{Freshness, WeatherNow};

/// Descanso mínimo entre pedidos manuais de atualização do clima, em segundos.
pub const MANUAL_REFRESH_COOLDOWN_SECS: i64 = 300;

/// URL oficial do Open-Meteo (atribuição dos dados meteorológicos).
pub const OPEN_METEO_URL: &str = "https://open-meteo.com/";
/// URL da licença CC BY 4.0.
pub const CC_BY_4_URL: &str = "https://creativecommons.org/licenses/by/4.0/";
/// URL do GeoNames (geocodificação).
pub const GEONAMES_URL: &str = "https://www.geonames.org/";
/// URL do ipdata.
pub const IPDATA_URL: &str = "https://ipdata.co/";
/// URL do PawnIO.
pub const PAWNIO_URL: &str = "https://pawnio.eu/";
/// URL do PawnIO no GitHub.
pub const PAWNIO_GITHUB_URL: &str = "https://github.com/namazso/PawnIO";
/// URL dos módulos do PawnIO no GitHub.
pub const PAWNIO_MODULES_URL: &str = "https://github.com/namazso/PawnIO.Modules";
/// Allowlist exata de URLs que o coordenador pode abrir no navegador.
pub const ALLOWED_URLS: [&str; 7] = [
    OPEN_METEO_URL,
    CC_BY_4_URL,
    GEONAMES_URL,
    IPDATA_URL,
    PAWNIO_URL,
    PAWNIO_GITHUB_URL,
    PAWNIO_MODULES_URL,
];

/// Dados de entrada para montar um [`AppSnapshot`].
pub struct AppSnapshotInput<'a> {
    pub version: &'a str,
    pub save_status: &'a SaveStatus,
    pub config_load_status: &'a ConfigLoadStatus,
    pub config: &'a Config,
    pub monitors: &'a [MonitorInfo],
    pub readings: &'a ReadingsView,
    pub weather: &'a WeatherView,
    pub helper: &'a HelperStatus,
    pub placement_mode: PlacementMode,
    pub startup_effective: bool,
}

/// Resultado da validação de um comando: uma configuração candidata ou uma ação
/// que não altera a configuração.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigChange {
    /// Nova configuração candidata, a ser gravada e só então aplicada.
    Config(Config),
    /// Busca de cidades (já com a consulta validada e aparada).
    SearchPlaces { query: String },
    /// Pedido de atualização imediata com o resultado pronto para a UI.
    RefreshNow { result: UiValue },
    /// Link externo da allowlist.
    OpenExternal { url: String },
    /// Abrir a pasta de logs.
    OpenLogs,
    /// Ativar ou remover o auxiliar de CPU (o coordenador decide pelo estado atual).
    Helper(HelperAction),
}

/// Operação pedida para o auxiliar de CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperAction {
    Activate,
    Remove,
}

/// Decisão pura para um pedido de ativar/remover o auxiliar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperRequestOutcome {
    /// Já existe uma instalação/remoção em andamento.
    Busy,
    /// O auxiliar já está no estado pedido; nada a fazer.
    NoOp,
    /// Disparar o processo elevado.
    Start(HelperAction),
}

/// Decide o que fazer com `ActivateCpuHelper`/`RemoveCpuHelper` conforme o estado atual.
///
/// `Installing`/`Removing` bloqueiam com `Busy`; `Active` + ativar e
/// `NotInstalled` + remover são `NoOp`; o resto inicia a operação.
pub fn plan_helper_request(current: &HelperStatus, action: HelperAction) -> HelperRequestOutcome {
    if matches!(current, HelperStatus::Installing | HelperStatus::Removing) {
        return HelperRequestOutcome::Busy;
    }
    match (action, current) {
        (HelperAction::Activate, HelperStatus::Active { .. }) => HelperRequestOutcome::NoOp,
        (HelperAction::Remove, HelperStatus::NotInstalled) => HelperRequestOutcome::NoOp,
        _ => HelperRequestOutcome::Start(action),
    }
}

/// Converte a leitura única do IPC (feita após `--cpu-setup` sair com 0) em status.
pub fn helper_status_from_reading(
    result: Result<CpuReading, CpuIpcError>,
    language: Language,
) -> HelperStatus {
    match result {
        Ok(reading) => HelperStatus::Active {
            temp_c: reading.temp_c,
            at_unix_ms: reading.at_unix_ms,
        },
        Err(CpuIpcError::UnsupportedCpu) => HelperStatus::UnsupportedCpu,
        Err(CpuIpcError::DriverMissing) => HelperStatus::DriverMissing,
        Err(_) => HelperStatus::Error {
            code: EXIT_NO_READING,
            message: helper_exit_message(language, EXIT_NO_READING),
        },
    }
}

/// Diz se uma URL está na allowlist exata de links externos.
pub fn is_url_allowed(url: &str) -> bool {
    ALLOWED_URLS.contains(&url)
}

/// Monta o snapshot tipado enviado ao painel e à bandeja.
pub fn build_snapshot(input: &AppSnapshotInput<'_>) -> AppSnapshot {
    let language = input.config.language;
    let mut indicators = Vec::new();
    for kind in input.config.indicators.visible_in_order() {
        let indicator = match kind {
            IndicatorKind::Gpu => sensor_indicator(
                IndicatorKind::Gpu,
                &input.readings.gpu,
                input.config.icons,
                language,
            ),
            IndicatorKind::Cpu => sensor_indicator(
                IndicatorKind::Cpu,
                &input.readings.cpu,
                input.config.icons,
                language,
            ),
            IndicatorKind::Weather => {
                weather_indicator(input.weather, input.config.icons, language)
            }
        };
        indicators.push(indicator);
    }
    AppSnapshot {
        version: input.version.to_string(),
        save_status: input.save_status.clone(),
        config_load_status: input.config_load_status.clone(),
        config: input.config.clone(),
        indicators,
        monitors: input.monitors.to_vec(),
        readings: input.readings.clone(),
        weather: input.weather.clone(),
        helper: input.helper.clone(),
        placement_mode: input.placement_mode,
        first_run: matches!(input.config.weather.location, LocationSetting::Unset),
        attribution_links: attribution_links(input.weather.place.as_ref(), input.helper, language),
        startup_effective: input.startup_effective,
    }
}

fn sensor_indicator(
    kind: IndicatorKind,
    state: &ReadingState,
    icons: IconConfig,
    language: Language,
) -> IndicatorView {
    let t = strings(language);
    let label = match kind {
        IndicatorKind::Gpu => "GPU",
        IndicatorKind::Cpu => "CPU",
        IndicatorKind::Weather => unreachable!("indicador de sensor"),
    };
    let icon = icons.indicator_icon(kind, WeatherIcon::Unknown);
    let (text, indicator_state, detail) = match state {
        ReadingState::Ok { value_c, .. } => (
            format_temp_strip(*value_c),
            IndicatorState::Ok,
            format!("{label} {}", format_temp_full(*value_c)),
        ),
        ReadingState::Stale { value_c, .. } => (
            format_temp_strip(*value_c),
            IndicatorState::Stale,
            format!(
                "{label} {} · {}",
                format_temp_full(*value_c),
                t.sensor_stale_read
            ),
        ),
        ReadingState::Loading => (
            UNAVAILABLE_TEXT.to_string(),
            IndicatorState::Loading,
            t.sensor_waiting.to_string(),
        ),
        ReadingState::Unavailable(reason) => (
            UNAVAILABLE_TEXT.to_string(),
            IndicatorState::Unavailable,
            reason.label(language).to_string(),
        ),
        ReadingState::Error => (
            UNAVAILABLE_TEXT.to_string(),
            IndicatorState::Error,
            t.sensor_read_failed.to_string(),
        ),
    };
    IndicatorView {
        kind,
        icon,
        text,
        detail,
        state: indicator_state,
    }
}

/// Horário local (`HH:mm`) de uma leitura, deslocado pelo fuso do clima.
pub fn format_updated_hhmm(fetched_at_unix: i64, utc_offset_seconds: i32) -> String {
    let local = fetched_at_unix
        .saturating_add(i64::from(utc_offset_seconds))
        .rem_euclid(86_400);
    format!("{:02}:{:02}", local / 3_600, (local % 3_600) / 60)
}

/// Sufixo de atualização/frescor para a descrição do clima.
///
/// `None` quando não há horário (`Freshness::Missing`). Para dados velhos o
/// marcador (`Desatualizado` / `Muito desatualizado`) vem antes do horário.
pub fn weather_freshness_note(
    language: Language,
    fetched_at_unix: i64,
    utc_offset_seconds: i32,
    freshness: Freshness,
) -> Option<String> {
    let time = format_updated_hhmm(fetched_at_unix, utc_offset_seconds);
    freshness_note(language, &time, freshness)
}

pub(crate) fn weather_indicator(
    view: &WeatherView,
    icons: IconConfig,
    language: Language,
) -> IndicatorView {
    let base = if !view.description.trim().is_empty() {
        view.description.trim().to_string()
    } else if !view.label.trim().is_empty() {
        view.label.trim().to_string()
    } else {
        strings(language).weather_unavailable.to_string()
    };
    let detail = ensure_freshness_note(language, base, view.freshness);
    let (text, state) = match view.state {
        IndicatorState::Ok | IndicatorState::Stale => match view.temp_c {
            Some(temp) if temp.is_finite() => (format_temp_strip(temp), view.state),
            _ => (UNAVAILABLE_TEXT.to_string(), IndicatorState::Unavailable),
        },
        other => (UNAVAILABLE_TEXT.to_string(), other),
    };
    IndicatorView {
        kind: IndicatorKind::Weather,
        icon: icons.indicator_icon(IndicatorKind::Weather, view.icon),
        text,
        detail,
        state,
    }
}

/// Valida um comando contra a configuração, o relógio e o último refresh manual.
pub fn validate_command(
    config: &Config,
    command: &UiCommand,
    now_unix: i64,
    last_manual_refresh: Option<i64>,
) -> Result<ConfigChange, UiError> {
    let language = config.language;
    let t = strings(language);
    match command {
        UiCommand::SetIndicatorVisible { kind, visible } => Ok(ConfigChange::Config(
            validate_candidate(config, |candidate| {
                candidate.indicators.set_visible(*kind, *visible);
            })?,
        )),
        UiCommand::MoveIndicator { kind, delta } => {
            if !matches!(*delta, -1 | 1) {
                return Err(UiError::new(
                    UiErrorCode::InvalidInput,
                    t.error_move_direction,
                ));
            }
            Ok(ConfigChange::Config(validate_candidate(
                config,
                |candidate| {
                    if let Some(position) = candidate
                        .indicators
                        .order
                        .iter()
                        .position(|item| item == kind)
                    {
                        let target = position as i32 + i32::from(*delta);
                        if target >= 0 && (target as usize) < candidate.indicators.order.len() {
                            candidate.indicators.order.swap(position, target as usize);
                        }
                    }
                },
            )?))
        }
        UiCommand::SetRefresh { kind, value } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| match kind {
                RefreshKind::Sensors => candidate.refresh.sensors_secs = *value,
                RefreshKind::Weather => candidate.refresh.weather_mins = *value,
            },
        )?)),
        UiCommand::SetTheme { theme } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.theme = *theme,
        )?)),
        UiCommand::SetLanguage { language } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.language = *language,
        )?)),
        UiCommand::SetGpuIcon { icon } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.icons.gpu = *icon,
        )?)),
        UiCommand::SetCpuIcon { icon } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.icons.cpu = *icon,
        )?)),
        UiCommand::SetWeatherIcon { mode } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.icons.weather = *mode,
        )?)),
        UiCommand::SetTrayMode { mode } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.tray.mode = *mode,
        )?)),
        UiCommand::SetMonitor { monitor } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.tray.monitor = monitor.clone(),
        )?)),
        UiCommand::SetFallbackIconMode { mode } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.tray.fallback_icon_mode = *mode,
        )?)),
        // O efeito no registro (autostart::set) acontece no coordenador antes do save;
        // aqui só montamos a configuração candidata, sem tocar no Windows.
        UiCommand::SetStartup { enabled } => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.startup.with_windows = *enabled,
        )?)),
        UiCommand::UseIpLocation => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.weather.location = LocationSetting::Ip,
        )?)),
        UiCommand::SetManualLocation { place } => {
            validate_place(place, language)?;
            let mut normalized = place.clone();
            normalized.source = PlaceSource::Manual;
            Ok(ConfigChange::Config(validate_candidate(
                config,
                |candidate| {
                    candidate.weather.location = LocationSetting::Manual { place: normalized };
                },
            )?))
        }
        UiCommand::ClearLocation => Ok(ConfigChange::Config(validate_candidate(
            config,
            |candidate| candidate.weather.location = LocationSetting::Unset,
        )?)),
        UiCommand::SearchPlaces { query } => {
            let trimmed = query.trim();
            if trimmed.chars().count() < 3 {
                return Err(UiError::new(
                    UiErrorCode::InvalidInput,
                    t.error_search_min_chars,
                ));
            }
            Ok(ConfigChange::SearchPlaces {
                query: trimmed.to_string(),
            })
        }
        UiCommand::RefreshNow { kind } => {
            let result = match kind {
                Some(IndicatorKind::Gpu) | Some(IndicatorKind::Cpu) => UiValue::Refreshed {
                    sensors_updated: true,
                    weather_updated: false,
                    weather_retry_after_secs: None,
                },
                Some(IndicatorKind::Weather) => {
                    if !has_location(config) {
                        return Err(UiError::new(
                            UiErrorCode::NoLocation,
                            t.error_location_not_set,
                        ));
                    }
                    let (weather_updated, weather_retry_after_secs) =
                        manual_weather_window(last_manual_refresh, now_unix);
                    UiValue::Refreshed {
                        sensors_updated: false,
                        weather_updated,
                        weather_retry_after_secs,
                    }
                }
                None => {
                    let (weather_updated, weather_retry_after_secs) = if has_location(config) {
                        manual_weather_window(last_manual_refresh, now_unix)
                    } else {
                        (false, None)
                    };
                    UiValue::Refreshed {
                        sensors_updated: true,
                        weather_updated,
                        weather_retry_after_secs,
                    }
                }
            };
            Ok(ConfigChange::RefreshNow { result })
        }
        UiCommand::OpenExternal { url } => {
            if is_url_allowed(url) {
                Ok(ConfigChange::OpenExternal { url: url.clone() })
            } else {
                Err(UiError::new(
                    UiErrorCode::UnsupportedUrl,
                    t.error_link_not_allowed,
                ))
            }
        }
        UiCommand::OpenLogs => Ok(ConfigChange::OpenLogs),
        UiCommand::ActivateCpuHelper => Ok(ConfigChange::Helper(HelperAction::Activate)),
        UiCommand::RemoveCpuHelper => Ok(ConfigChange::Helper(HelperAction::Remove)),
    }
}

fn validate_candidate(
    config: &Config,
    mutate: impl FnOnce(&mut Config),
) -> Result<Config, UiError> {
    let mut candidate = config.clone();
    mutate(&mut candidate);
    candidate
        .validate()
        .map_err(|error| config_error_to_ui_error(error, config.language))?;
    Ok(candidate)
}

fn config_error_to_ui_error(error: ConfigError, language: Language) -> UiError {
    match error {
        ConfigError::FutureVersion { .. } => {
            UiError::new(UiErrorCode::SaveFailed, error.localized(language))
        }
        _ => UiError::new(UiErrorCode::InvalidInput, error.localized(language)),
    }
}

fn validate_place(place: &Place, language: Language) -> Result<(), UiError> {
    let t = strings(language);
    if place.name.trim().is_empty() {
        return Err(UiError::new(
            UiErrorCode::InvalidInput,
            t.error_city_name_empty,
        ));
    }
    if !place.latitude.is_finite() || !(-90.0..=90.0).contains(&place.latitude) {
        return Err(UiError::new(
            UiErrorCode::InvalidInput,
            t.error_latitude_range,
        ));
    }
    if !place.longitude.is_finite() || !(-180.0..=180.0).contains(&place.longitude) {
        return Err(UiError::new(
            UiErrorCode::InvalidInput,
            t.error_longitude_range,
        ));
    }
    Ok(())
}

fn has_location(config: &Config) -> bool {
    !matches!(config.weather.location, LocationSetting::Unset)
}

fn manual_weather_window(last_manual_refresh: Option<i64>, now_unix: i64) -> (bool, Option<u64>) {
    match refresh_allowed(last_manual_refresh, now_unix) {
        Ok(()) => (true, None),
        Err(remaining) => (false, Some(remaining)),
    }
}

/// Aplica a mudança à configuração; ações que não são de configuração não alteram nada.
pub fn apply_change(config: Config, change: ConfigChange) -> Config {
    match change {
        ConfigChange::Config(candidate) => candidate,
        _ => config,
    }
}

/// Diz se o "Atualizar agora" do clima está liberado; em descanso devolve os segundos restantes.
pub fn refresh_allowed(last: Option<i64>, now: i64) -> Result<(), u64> {
    let Some(last) = last else {
        return Ok(());
    };
    let elapsed = now.saturating_sub(last);
    if elapsed >= MANUAL_REFRESH_COOLDOWN_SECS {
        return Ok(());
    }
    let remaining = (MANUAL_REFRESH_COOLDOWN_SECS - elapsed).clamp(1, MANUAL_REFRESH_COOLDOWN_SECS);
    Err(remaining as u64)
}

/// Deriva o estado do auxiliar de CPU a partir da leitura da CPU.
pub fn derive_helper_status(cpu: &ReadingState, language: Language) -> HelperStatus {
    let t = strings(language);
    match cpu {
        ReadingState::Ok {
            value_c,
            at_unix_ms,
        }
        | ReadingState::Stale {
            value_c,
            at_unix_ms,
        } => HelperStatus::Active {
            temp_c: *value_c,
            at_unix_ms: *at_unix_ms,
        },
        ReadingState::Unavailable(UnavailableReason::NeedsSetup) => HelperStatus::NotInstalled,
        ReadingState::Unavailable(UnavailableReason::DriverMissing) => HelperStatus::DriverMissing,
        ReadingState::Unavailable(UnavailableReason::UnsupportedHardware) => {
            HelperStatus::UnsupportedCpu
        }
        ReadingState::Unavailable(_) => HelperStatus::Error {
            code: 0,
            message: t.helper_no_cpu_reading.to_string(),
        },
        ReadingState::Error => HelperStatus::Error {
            code: 0,
            message: t.helper_read_failed.to_string(),
        },
        ReadingState::Loading => HelperStatus::NotInstalled,
    }
}

/// Clima ainda carregando (estado inicial do coordenador).
pub fn weather_loading(language: Language) -> WeatherView {
    let t = strings(language);
    WeatherView {
        state: IndicatorState::Loading,
        temp_c: None,
        label: t.weather_loading_label.to_string(),
        icon: WeatherIcon::Unknown,
        place: None,
        updated_at_unix: None,
        freshness: Freshness::Missing,
        description: t.weather_loading_description.to_string(),
    }
}

/// Clima sem localização definida (consentimento ainda não dado).
pub fn weather_needs_location(language: Language) -> WeatherView {
    let label = strings(language).weather_location_missing.to_string();
    WeatherView {
        state: IndicatorState::Unavailable,
        temp_c: None,
        description: label.clone(),
        label,
        icon: WeatherIcon::Unknown,
        place: None,
        updated_at_unix: None,
        freshness: Freshness::Missing,
    }
}

/// Clima indisponível sem cache e sem rede.
pub fn weather_offline(language: Language) -> WeatherView {
    let label = strings(language).weather_offline.to_string();
    WeatherView {
        state: IndicatorState::Unavailable,
        temp_c: None,
        description: label.clone(),
        label,
        icon: WeatherIcon::Unknown,
        place: None,
        updated_at_unix: None,
        freshness: Freshness::Missing,
    }
}

/// Clima pronto a partir do cache ou de uma resposta válida.
pub fn weather_ready(
    language: Language,
    place: Option<&Place>,
    weather: &WeatherNow,
    fetched_at_unix: i64,
    freshness: Freshness,
) -> WeatherView {
    let condition = weather.condition();
    let label = condition.label(language).to_string();
    let icon = condition.icon();
    let state = if freshness == Freshness::Fresh {
        IndicatorState::Ok
    } else {
        IndicatorState::Stale
    };
    let description = match weather_freshness_note(
        language,
        fetched_at_unix,
        weather.utc_offset_seconds,
        freshness,
    ) {
        Some(note) => format!("{label} · {} · {note}", format_temp_full(weather.temp_c)),
        None => format!("{label} · {}", format_temp_full(weather.temp_c)),
    };
    WeatherView {
        state,
        temp_c: Some(weather.temp_c),
        label,
        icon,
        place: place.cloned(),
        updated_at_unix: Some(fetched_at_unix),
        freshness,
        description,
    }
}

/// O auxiliar de CPU precisa do link do PawnIO quando o driver falta ou a
/// instalação/leitura falhou; nos demais estados o link não é aplicável.
pub fn helper_needs_pawnio_link(helper: &HelperStatus) -> bool {
    matches!(
        helper,
        HelperStatus::DriverMissing | HelperStatus::Error { .. } | HelperStatus::Cancelled
    )
}

/// Links de atribuição (e ajuda do PawnIO, quando aplicável) exibidos no painel.
pub fn attribution_links(
    place: Option<&Place>,
    helper: &HelperStatus,
    language: Language,
) -> Vec<AttributionLink> {
    let t = strings(language);
    let mut links = vec![
        AttributionLink {
            label: t.attribution_weather.to_string(),
            url: OPEN_METEO_URL.to_string(),
        },
        AttributionLink {
            label: t.attribution_cc_by.to_string(),
            url: CC_BY_4_URL.to_string(),
        },
        AttributionLink {
            label: t.attribution_geocoding.to_string(),
            url: GEONAMES_URL.to_string(),
        },
    ];
    if place.is_some_and(|place| place.source == PlaceSource::IpData) {
        links.push(AttributionLink {
            label: t.attribution_ipdata.to_string(),
            url: IPDATA_URL.to_string(),
        });
    }
    if helper_needs_pawnio_link(helper) {
        links.push(AttributionLink {
            label: t.attribution_pawnio.to_string(),
            url: PAWNIO_URL.to_string(),
        });
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::config::{
        CpuIconChoice, FallbackIconMode, GpuIconChoice, MonitorChoice, RefreshKind, Theme,
        TrayMode, WeatherIconChoice,
    };
    use monitor_core::domain::{IconKind, MonitorInfo};
    use monitor_core::weather::{WEATHER_ATTRIBUTION, WEATHER_CACHE_SCHEMA, WeatherProviderId};

    fn manual_place() -> Place {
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

    fn manual_config() -> Config {
        let mut config = Config::default();
        config.weather.location = LocationSetting::Manual {
            place: manual_place(),
        };
        config
    }

    fn reading_ok(value_c: f32) -> ReadingState {
        ReadingState::Ok {
            value_c,
            at_unix_ms: 1_700_000_000_000,
        }
    }

    fn weather_now(temp_c: f32) -> WeatherNow {
        WeatherNow {
            temp_c,
            code: 0,
            is_day: true,
            observed_at_unix: 1_700_000_000,
            utc_offset_seconds: -3 * 3600,
            timezone: "America/Sao_Paulo".to_string(),
            provider: WeatherProviderId::OpenMeteo,
            attribution: WEATHER_ATTRIBUTION,
        }
    }

    fn test_weather_view() -> WeatherView {
        weather_ready(
            Language::English,
            Some(&manual_place()),
            &weather_now(28.0),
            1_700_000_000,
            Freshness::Fresh,
        )
    }

    fn snapshot_for(
        config: &Config,
        readings: &ReadingsView,
        weather: &WeatherView,
    ) -> AppSnapshot {
        let save_status = SaveStatus::Idle;
        let load_status = ConfigLoadStatus::Normal;
        let helper = derive_helper_status(&readings.cpu, Language::English);
        build_snapshot(&AppSnapshotInput {
            version: "0.1.0",
            save_status: &save_status,
            config_load_status: &load_status,
            config,
            readings,
            weather,
            helper: &helper,
            placement_mode: PlacementMode::Full,
            startup_effective: false,
            monitors: &[],
        })
    }

    #[test]
    fn build_snapshot_orders_visible_indicators_and_explains_unavailable() {
        let mut config = Config::default();
        config.indicators.order = vec![
            IndicatorKind::Weather,
            IndicatorKind::Gpu,
            IndicatorKind::Cpu,
        ];
        config.indicators.set_visible(IndicatorKind::Cpu, false);
        let readings = ReadingsView {
            gpu: reading_ok(45.0),
            cpu: ReadingState::Unavailable(UnavailableReason::NeedsSetup),
        };
        let weather = weather_needs_location(Language::English);
        let snapshot = snapshot_for(&config, &readings, &weather);

        assert_eq!(snapshot.version, "0.1.0");
        assert!(snapshot.first_run, "Unset ⇒ first_run");
        let kinds: Vec<IndicatorKind> = snapshot.indicators.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, vec![IndicatorKind::Weather, IndicatorKind::Gpu]);
        assert_eq!(snapshot.indicators[0].text, UNAVAILABLE_TEXT);
        assert_eq!(snapshot.indicators[0].state, IndicatorState::Unavailable);
        assert!(
            snapshot.indicators[0].detail.contains("Location not set"),
            "{}",
            snapshot.indicators[0].detail
        );
        assert_eq!(snapshot.indicators[1].text, "45°");
        assert_eq!(snapshot.indicators[1].state, IndicatorState::Ok);
        assert_eq!(snapshot.readings.gpu, reading_ok(45.0));

        // CPU visível e indisponível mostra — e motivo.
        config.indicators.set_visible(IndicatorKind::Cpu, true);
        let snapshot = snapshot_for(&config, &readings, &weather);
        let cpu = snapshot
            .indicators
            .iter()
            .find(|i| i.kind == IndicatorKind::Cpu)
            .expect("CPU visível");
        assert_eq!(cpu.text, UNAVAILABLE_TEXT);
        assert_eq!(cpu.state, IndicatorState::Unavailable);
        assert_eq!(cpu.detail, "Helper not installed");
        assert_eq!(cpu.icon, IconKind::Cpu);
    }

    #[test]
    fn build_snapshot_fills_weather_place_attribution_and_first_run() {
        let config = manual_config();
        let readings = ReadingsView {
            gpu: reading_ok(45.0),
            cpu: reading_ok(52.0),
        };
        let weather = test_weather_view();
        let snapshot = snapshot_for(&config, &readings, &weather);
        assert!(!snapshot.first_run);
        let weather_view = snapshot
            .indicators
            .iter()
            .find(|i| i.kind == IndicatorKind::Weather)
            .expect("clima visível");
        assert_eq!(weather_view.text, "28°");
        assert_eq!(weather_view.icon, IconKind::Weather(WeatherIcon::ClearDay));
        assert_eq!(
            snapshot.helper,
            HelperStatus::Active {
                temp_c: 52.0,
                at_unix_ms: 1_700_000_000_000
            }
        );
        let urls: Vec<&str> = snapshot
            .attribution_links
            .iter()
            .map(|link| link.url.as_str())
            .collect();
        assert!(urls.contains(&OPEN_METEO_URL));
        assert!(urls.contains(&CC_BY_4_URL));
        assert!(urls.contains(&GEONAMES_URL));
        assert!(!urls.contains(&IPDATA_URL), "Manual não usa ipdata");
        assert!(
            snapshot
                .attribution_links
                .iter()
                .any(|link| link.label == WEATHER_ATTRIBUTION)
        );

        let mut ip_weather = weather.clone();
        ip_weather.place.as_mut().unwrap().source = PlaceSource::IpData;
        let snapshot = snapshot_for(&config, &readings, &ip_weather);
        assert!(snapshot.attribution_links.iter().any(|link| {
            link.url == IPDATA_URL && link.label == strings(Language::English).attribution_ipdata
        }));
    }

    #[test]
    fn attribution_links_include_pawnio_only_for_applicable_helper_states() {
        let cases: [(HelperStatus, bool); 8] = [
            (HelperStatus::NotInstalled, false),
            (HelperStatus::Installing, false),
            (
                HelperStatus::Active {
                    temp_c: 52.0,
                    at_unix_ms: 1,
                },
                false,
            ),
            (HelperStatus::Removing, false),
            (HelperStatus::DriverMissing, true),
            (HelperStatus::UnsupportedCpu, false),
            (
                HelperStatus::Error {
                    code: 5,
                    message: "falhou".to_string(),
                },
                true,
            ),
            (HelperStatus::Cancelled, true),
        ];
        let language = Language::English;
        for (helper, expected) in cases {
            let links = attribution_links(None, &helper, language);
            let pawnio: Vec<&AttributionLink> =
                links.iter().filter(|link| link.url == PAWNIO_URL).collect();
            if expected {
                assert_eq!(pawnio.len(), 1, "{helper:?}");
                assert_eq!(
                    pawnio[0].label,
                    strings(language).attribution_pawnio,
                    "{helper:?}"
                );
                assert!(is_url_allowed(&pawnio[0].url), "{helper:?}");
            } else {
                assert!(pawnio.is_empty(), "{helper:?}");
            }
            assert!(links.iter().any(|link| link.url == OPEN_METEO_URL));
        }
        assert!(!helper_needs_pawnio_link(&HelperStatus::NotInstalled));
        assert!(helper_needs_pawnio_link(&HelperStatus::DriverMissing));
    }

    #[test]
    fn snapshot_carries_pawnio_link_when_helper_is_driver_missing() {
        let config = Config::default();
        let readings = ReadingsView {
            gpu: reading_ok(45.0),
            cpu: ReadingState::Unavailable(UnavailableReason::DriverMissing),
        };
        let weather = weather_needs_location(Language::English);
        let save_status = SaveStatus::Idle;
        let load_status = ConfigLoadStatus::Normal;
        let helper = HelperStatus::DriverMissing;
        let snapshot = build_snapshot(&AppSnapshotInput {
            version: "0.1.0",
            save_status: &save_status,
            config_load_status: &load_status,
            config: &config,
            readings: &readings,
            weather: &weather,
            helper: &helper,
            placement_mode: PlacementMode::Full,
            startup_effective: false,
            monitors: &[],
        });
        assert!(snapshot.attribution_links.iter().any(|link| {
            link.url == PAWNIO_URL && link.label == strings(Language::English).attribution_pawnio
        }));

        let helper = HelperStatus::NotInstalled;
        let snapshot = build_snapshot(&AppSnapshotInput {
            version: "0.1.0",
            save_status: &save_status,
            config_load_status: &load_status,
            config: &config,
            readings: &readings,
            weather: &weather,
            helper: &helper,
            placement_mode: PlacementMode::Full,
            startup_effective: false,
            monitors: &[],
        });
        assert!(
            snapshot
                .attribution_links
                .iter()
                .all(|link| link.url != PAWNIO_URL)
        );
    }

    #[test]
    fn apply_change_updates_config_only_for_config_changes() {
        let config = Config::default();
        let same = apply_change(
            config.clone(),
            ConfigChange::SearchPlaces {
                query: "São".to_string(),
            },
        );
        assert_eq!(same, config);

        let candidate = apply_change(
            config.clone(),
            ConfigChange::Config(Config {
                theme: Theme::Dark,
                ..Config::default()
            }),
        );
        assert_eq!(candidate.theme, Theme::Dark);
    }

    #[test]
    fn set_monitor_command_updates_tray_and_snapshot_monitors() {
        let monitors = vec![
            MonitorInfo {
                device: "\\\\.\\DISPLAY1".to_string(),
                label: "Monitor 1 · 1920×1080 (principal)".to_string(),
                primary: true,
                has_taskbar: true,
            },
            MonitorInfo {
                device: "\\\\.\\DISPLAY2".to_string(),
                label: "Monitor 2 · 2560×1440".to_string(),
                primary: false,
                has_taskbar: true,
            },
        ];
        let config = Config::default();
        let command = UiCommand::SetMonitor {
            monitor: MonitorChoice::Specific {
                device: "\\\\.\\DISPLAY2".to_string(),
            },
        };
        let change = validate_command(&config, &command, 0, None).unwrap();
        let ConfigChange::Config(candidate) = change else {
            panic!("esperado ConfigChange::Config");
        };
        assert_eq!(
            candidate.tray.monitor,
            MonitorChoice::Specific {
                device: "\\\\.\\DISPLAY2".to_string()
            }
        );
        assert_eq!(
            config.tray.monitor,
            MonitorChoice::Primary,
            "original intacto"
        );

        let readings = ReadingsView {
            gpu: reading_ok(45.0),
            cpu: reading_ok(52.0),
        };
        let weather = test_weather_view();
        let save_status = SaveStatus::Idle;
        let load_status = ConfigLoadStatus::Normal;
        let helper = derive_helper_status(&readings.cpu, Language::English);
        let snapshot = build_snapshot(&AppSnapshotInput {
            version: "0.1.0",
            save_status: &save_status,
            config_load_status: &load_status,
            config: &candidate,
            readings: &readings,
            weather: &weather,
            helper: &helper,
            placement_mode: PlacementMode::Full,
            startup_effective: false,
            monitors: &monitors,
        });
        assert_eq!(snapshot.monitors, monitors);
    }

    #[test]
    fn set_indicator_visible_and_theme_tray_mode_and_fallback_commands_apply() {
        let config = Config::default();
        let change = validate_command(
            &config,
            &UiCommand::SetIndicatorVisible {
                kind: IndicatorKind::Gpu,
                visible: false,
            },
            0,
            None,
        )
        .unwrap();
        let next = apply_change(config.clone(), change);
        assert!(!next.indicators.is_visible(IndicatorKind::Gpu));
        assert!(config.indicators.is_visible(IndicatorKind::Gpu));

        let dark = apply_change(
            config.clone(),
            validate_command(
                &config,
                &UiCommand::SetTheme { theme: Theme::Dark },
                0,
                None,
            )
            .unwrap(),
        );
        assert_eq!(dark.theme, Theme::Dark);

        let tray_only = apply_change(
            config.clone(),
            validate_command(
                &config,
                &UiCommand::SetTrayMode {
                    mode: TrayMode::TrayOnly,
                },
                0,
                None,
            )
            .unwrap(),
        );
        assert_eq!(tray_only.tray.mode, TrayMode::TrayOnly);

        let single = apply_change(
            config.clone(),
            validate_command(
                &config,
                &UiCommand::SetFallbackIconMode {
                    mode: FallbackIconMode::Single,
                },
                0,
                None,
            )
            .unwrap(),
        );
        assert_eq!(single.tray.fallback_icon_mode, FallbackIconMode::Single);
    }

    #[test]
    fn icon_commands_change_snapshot_icons_and_keep_defaults() {
        let readings = ReadingsView {
            gpu: reading_ok(45.0),
            cpu: reading_ok(52.0),
        };
        let weather = test_weather_view();
        let base = Config::default();
        let default_snapshot = snapshot_for(&base, &readings, &weather);
        let icons: Vec<IconKind> = default_snapshot
            .indicators
            .iter()
            .map(|indicator| indicator.icon)
            .collect();
        assert_eq!(
            icons,
            vec![
                IconKind::Gpu,
                IconKind::Cpu,
                IconKind::Weather(WeatherIcon::ClearDay),
            ]
        );

        let mut config = base.clone();
        for command in [
            UiCommand::SetGpuIcon {
                icon: GpuIconChoice::Fan,
            },
            UiCommand::SetCpuIcon {
                icon: CpuIconChoice::Circuit,
            },
            UiCommand::SetWeatherIcon {
                mode: WeatherIconChoice::None,
            },
        ] {
            let change = validate_command(&config, &command, 0, None).unwrap();
            config = apply_change(config, change);
        }
        assert_eq!(config.icons.gpu, GpuIconChoice::Fan);
        assert_eq!(config.icons.cpu, CpuIconChoice::Circuit);
        assert_eq!(config.icons.weather, WeatherIconChoice::None);
        assert_eq!(base.icons.gpu, GpuIconChoice::Card, "original intacto");

        let snapshot = snapshot_for(&config, &readings, &weather);
        let icons: Vec<IconKind> = snapshot
            .indicators
            .iter()
            .map(|indicator| indicator.icon)
            .collect();
        assert_eq!(
            icons,
            vec![IconKind::GpuFan, IconKind::CpuCircuit, IconKind::None]
        );

        let mut thermal = base;
        thermal.icons.gpu = GpuIconChoice::Thermometer;
        thermal.icons.cpu = CpuIconChoice::Thermometer;
        let snapshot = snapshot_for(&thermal, &readings, &weather);
        assert_eq!(snapshot.indicators[0].icon, IconKind::Thermometer);
        assert_eq!(snapshot.indicators[1].icon, IconKind::Thermometer);
        assert_eq!(
            snapshot.indicators[2].icon,
            IconKind::Weather(WeatherIcon::ClearDay),
            "clima padrão não muda"
        );
    }

    #[test]
    fn set_refresh_accepts_only_documented_values() {
        let config = Config::default();
        for value in [2, 5, 10] {
            let change = validate_command(
                &config,
                &UiCommand::SetRefresh {
                    kind: RefreshKind::Sensors,
                    value,
                },
                0,
                None,
            )
            .unwrap();
            assert_eq!(
                apply_change(config.clone(), change).refresh.sensors_secs,
                value
            );
        }
        for value in [0, 1, 3, 4, 6, 9, 11, 60] {
            let error = validate_command(
                &config,
                &UiCommand::SetRefresh {
                    kind: RefreshKind::Sensors,
                    value,
                },
                0,
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, UiErrorCode::InvalidInput, "valor {value}");
        }
        for value in [15, 30, 60] {
            let change = validate_command(
                &config,
                &UiCommand::SetRefresh {
                    kind: RefreshKind::Weather,
                    value,
                },
                0,
                None,
            )
            .unwrap();
            assert_eq!(
                apply_change(config.clone(), change).refresh.weather_mins,
                value
            );
        }
        for value in [0, 5, 14, 16, 29, 31, 61, 120] {
            let error = validate_command(
                &config,
                &UiCommand::SetRefresh {
                    kind: RefreshKind::Weather,
                    value,
                },
                0,
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, UiErrorCode::InvalidInput, "valor {value}");
        }
    }

    #[test]
    fn move_indicator_reorders_and_edges_keep_order() {
        let config = Config::default();
        let change = validate_command(
            &config,
            &UiCommand::MoveIndicator {
                kind: IndicatorKind::Cpu,
                delta: -1,
            },
            0,
            None,
        )
        .unwrap();
        let moved = apply_change(config.clone(), change);
        assert_eq!(
            moved.indicators.order,
            vec![
                IndicatorKind::Cpu,
                IndicatorKind::Gpu,
                IndicatorKind::Weather
            ]
        );

        // Nas bordas nada muda.
        let edge_top = apply_change(
            config.clone(),
            validate_command(
                &config,
                &UiCommand::MoveIndicator {
                    kind: IndicatorKind::Gpu,
                    delta: -1,
                },
                0,
                None,
            )
            .unwrap(),
        );
        assert_eq!(edge_top.indicators.order, config.indicators.order);
        let edge_bottom = apply_change(
            config.clone(),
            validate_command(
                &config,
                &UiCommand::MoveIndicator {
                    kind: IndicatorKind::Weather,
                    delta: 1,
                },
                0,
                None,
            )
            .unwrap(),
        );
        assert_eq!(edge_bottom.indicators.order, config.indicators.order);
    }

    #[test]
    fn move_indicator_rejects_invalid_delta_and_duplicate_order() {
        let config = Config::default();
        for delta in [0, 2, -2, i8::MAX, i8::MIN] {
            let error = validate_command(
                &config,
                &UiCommand::MoveIndicator {
                    kind: IndicatorKind::Cpu,
                    delta,
                },
                0,
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, UiErrorCode::InvalidInput, "delta {delta}");
        }

        let mut duplicate = Config::default();
        duplicate.indicators.order = vec![
            IndicatorKind::Gpu,
            IndicatorKind::Gpu,
            IndicatorKind::Weather,
        ];
        for command in [
            UiCommand::MoveIndicator {
                kind: IndicatorKind::Gpu,
                delta: 1,
            },
            UiCommand::SetIndicatorVisible {
                kind: IndicatorKind::Cpu,
                visible: true,
            },
            UiCommand::SetTheme { theme: Theme::Dark },
        ] {
            let error = validate_command(&duplicate, &command, 0, None).unwrap_err();
            assert_eq!(error.code, UiErrorCode::InvalidInput, "{command:?}");
        }
    }

    #[test]
    fn use_ip_location_only_changes_location_when_called_explicitly() {
        let config = Config::default();
        assert_eq!(config.weather.location, LocationSetting::Unset);

        let after_other = apply_change(
            config.clone(),
            validate_command(
                &config,
                &UiCommand::SetTheme { theme: Theme::Dark },
                0,
                None,
            )
            .unwrap(),
        );
        assert_eq!(after_other.weather.location, LocationSetting::Unset);

        let after_ip = apply_change(
            config.clone(),
            validate_command(&config, &UiCommand::UseIpLocation, 0, None).unwrap(),
        );
        assert_eq!(after_ip.weather.location, LocationSetting::Ip);
    }

    #[test]
    fn set_manual_location_rejects_invalid_place_and_forces_manual_source() {
        let config = Config::default();
        let invalid = [
            Place {
                name: "".to_string(),
                ..manual_place()
            },
            Place {
                name: "   ".to_string(),
                ..manual_place()
            },
            Place {
                latitude: 90.1,
                ..manual_place()
            },
            Place {
                latitude: -90.1,
                ..manual_place()
            },
            Place {
                longitude: 180.1,
                ..manual_place()
            },
            Place {
                longitude: -180.1,
                ..manual_place()
            },
            Place {
                latitude: f64::NAN,
                ..manual_place()
            },
            Place {
                longitude: f64::NAN,
                ..manual_place()
            },
            Place {
                latitude: f64::INFINITY,
                ..manual_place()
            },
        ];
        for place in invalid {
            let error = validate_command(
                &config,
                &UiCommand::SetManualLocation {
                    place: place.clone(),
                },
                0,
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, UiErrorCode::InvalidInput, "{place:?}");
        }

        let mut spoofed = manual_place();
        spoofed.source = PlaceSource::IpWhoIs;
        let next = apply_change(
            config.clone(),
            validate_command(
                &config,
                &UiCommand::SetManualLocation { place: spoofed },
                0,
                None,
            )
            .unwrap(),
        );
        match &next.weather.location {
            LocationSetting::Manual { place } => {
                assert_eq!(*place, manual_place());
                assert_eq!(place.source, PlaceSource::Manual);
            }
            other => panic!("esperado Manual, veio {other:?}"),
        }
        assert_eq!(config.weather.location, LocationSetting::Unset);

        let cleared = apply_change(
            next.clone(),
            validate_command(&next, &UiCommand::ClearLocation, 0, None).unwrap(),
        );
        assert_eq!(cleared.weather.location, LocationSetting::Unset);
    }

    #[test]
    fn cpu_helper_commands_validate_to_helper_actions() {
        let config = Config::default();
        assert_eq!(
            validate_command(&config, &UiCommand::ActivateCpuHelper, 0, None).unwrap(),
            ConfigChange::Helper(HelperAction::Activate)
        );
        assert_eq!(
            validate_command(&config, &UiCommand::RemoveCpuHelper, 0, None).unwrap(),
            ConfigChange::Helper(HelperAction::Remove)
        );
    }

    #[test]
    fn plan_helper_request_handles_busy_noop_and_start() {
        let active = HelperStatus::Active {
            temp_c: 52.0,
            at_unix_ms: 1,
        };
        for busy in [HelperStatus::Installing, HelperStatus::Removing] {
            for action in [HelperAction::Activate, HelperAction::Remove] {
                assert_eq!(
                    plan_helper_request(&busy, action),
                    HelperRequestOutcome::Busy,
                    "{busy:?} + {action:?}"
                );
            }
        }
        assert_eq!(
            plan_helper_request(&active, HelperAction::Activate),
            HelperRequestOutcome::NoOp
        );
        assert_eq!(
            plan_helper_request(&HelperStatus::NotInstalled, HelperAction::Remove),
            HelperRequestOutcome::NoOp
        );
        assert_eq!(
            plan_helper_request(&HelperStatus::NotInstalled, HelperAction::Activate),
            HelperRequestOutcome::Start(HelperAction::Activate)
        );
        assert_eq!(
            plan_helper_request(&active, HelperAction::Remove),
            HelperRequestOutcome::Start(HelperAction::Remove)
        );
        for status in [
            HelperStatus::DriverMissing,
            HelperStatus::UnsupportedCpu,
            HelperStatus::Cancelled,
            HelperStatus::Error {
                code: 5,
                message: "x".to_string(),
            },
        ] {
            assert_eq!(
                plan_helper_request(&status, HelperAction::Activate),
                HelperRequestOutcome::Start(HelperAction::Activate),
                "{status:?}"
            );
            assert_eq!(
                plan_helper_request(&status, HelperAction::Remove),
                HelperRequestOutcome::Start(HelperAction::Remove),
                "{status:?}"
            );
        }
    }

    #[test]
    fn helper_status_from_reading_maps_ipc_results() {
        let reading = CpuReading {
            temp_c: 52.5,
            at_unix_ms: 1_234,
        };
        assert_eq!(
            helper_status_from_reading(Ok(reading), Language::English),
            HelperStatus::Active {
                temp_c: 52.5,
                at_unix_ms: 1_234
            }
        );
        assert_eq!(
            helper_status_from_reading(Err(CpuIpcError::UnsupportedCpu), Language::English),
            HelperStatus::UnsupportedCpu
        );
        assert_eq!(
            helper_status_from_reading(Err(CpuIpcError::DriverMissing), Language::English),
            HelperStatus::DriverMissing
        );
        for error in [
            CpuIpcError::ReadError,
            CpuIpcError::NotCreated,
            CpuIpcError::Stale,
            CpuIpcError::Torn,
            CpuIpcError::BadMagic,
            CpuIpcError::BadVersion,
        ] {
            match helper_status_from_reading(Err(error), Language::English) {
                HelperStatus::Error { code, message } => {
                    assert_eq!(code, 5, "{error:?}");
                    assert!(message.contains("Restart Windows"), "{error:?}: {message}");
                }
                other => panic!("{error:?}: esperado Error 5, veio {other:?}"),
            }
        }
    }

    #[test]
    fn set_language_command_changes_candidate_and_localizes_snapshot() {
        let config = Config::default();
        assert_eq!(config.language, Language::English);
        let change = validate_command(
            &config,
            &UiCommand::SetLanguage {
                language: Language::PortugueseBrazil,
            },
            0,
            None,
        )
        .unwrap();
        let ConfigChange::Config(candidate) = change else {
            panic!("esperado ConfigChange::Config");
        };
        assert_eq!(candidate.language, Language::PortugueseBrazil);
        assert_eq!(config.language, Language::English, "original intacto");

        let readings = ReadingsView {
            gpu: reading_ok(45.0),
            cpu: ReadingState::Unavailable(UnavailableReason::NeedsSetup),
        };
        let weather = weather_needs_location(Language::PortugueseBrazil);
        let snapshot = snapshot_for(&candidate, &readings, &weather);
        let cpu = snapshot
            .indicators
            .iter()
            .find(|view| view.kind == IndicatorKind::Cpu)
            .expect("CPU visível");
        assert_eq!(cpu.detail, "Auxiliar não instalado");
        assert!(
            snapshot
                .attribution_links
                .iter()
                .any(|link| link.label == "Dados meteorológicos: Open-Meteo.com (CC BY 4.0)")
        );

        let english_readings = ReadingsView {
            gpu: reading_ok(45.0),
            cpu: ReadingState::Unavailable(UnavailableReason::NeedsSetup),
        };
        let english_weather = weather_needs_location(Language::English);
        let english_snapshot = snapshot_for(&config, &english_readings, &english_weather);
        let cpu = english_snapshot
            .indicators
            .iter()
            .find(|view| view.kind == IndicatorKind::Cpu)
            .expect("CPU visível");
        assert_eq!(cpu.detail, "Helper not installed");
    }

    #[test]
    fn invalid_commands_use_the_configured_language() {
        let mut config = Config {
            language: Language::PortugueseBrazil,
            ..Config::default()
        };
        let error = validate_command(
            &config,
            &UiCommand::SearchPlaces {
                query: "ab".to_string(),
            },
            0,
            None,
        )
        .unwrap_err();
        assert_eq!(error.message, "A busca precisa de pelo menos 3 caracteres");
        config.language = Language::English;
        let error = validate_command(
            &config,
            &UiCommand::SearchPlaces {
                query: "ab".to_string(),
            },
            0,
            None,
        )
        .unwrap_err();
        assert_eq!(error.message, "Type at least 3 characters.");
    }

    #[test]
    fn set_startup_builds_candidate_config_without_touching_windows() {
        let config = Config::default();
        let enabled =
            validate_command(&config, &UiCommand::SetStartup { enabled: true }, 0, None).unwrap();
        let ConfigChange::Config(candidate) = enabled else {
            panic!("esperado ConfigChange::Config");
        };
        assert!(candidate.startup.with_windows);
        assert!(!config.startup.with_windows, "config original intacta");

        let mut enabled_config = Config::default();
        enabled_config.startup.with_windows = true;
        let disabled = apply_change(
            enabled_config.clone(),
            validate_command(
                &enabled_config,
                &UiCommand::SetStartup { enabled: false },
                0,
                None,
            )
            .unwrap(),
        );
        assert!(!disabled.startup.with_windows);
    }

    #[test]
    fn build_snapshot_carries_startup_effective() {
        let config = Config::default();
        let readings = ReadingsView {
            gpu: reading_ok(45.0),
            cpu: reading_ok(52.0),
        };
        let weather = weather_needs_location(Language::English);
        let save_status = SaveStatus::Idle;
        let load_status = ConfigLoadStatus::Normal;
        let helper = derive_helper_status(&readings.cpu, Language::English);
        for effective in [false, true] {
            let snapshot = build_snapshot(&AppSnapshotInput {
                version: "0.1.0",
                save_status: &save_status,
                config_load_status: &load_status,
                config: &config,
                readings: &readings,
                weather: &weather,
                helper: &helper,
                placement_mode: PlacementMode::Full,
                startup_effective: effective,
                monitors: &[],
            });
            assert_eq!(snapshot.startup_effective, effective);
        }
    }

    #[test]
    fn open_external_accepts_only_exact_allowlisted_urls() {
        let config = Config::default();
        for url in ALLOWED_URLS {
            let change = validate_command(
                &config,
                &UiCommand::OpenExternal {
                    url: url.to_string(),
                },
                0,
                None,
            )
            .unwrap();
            assert_eq!(
                change,
                ConfigChange::OpenExternal {
                    url: url.to_string()
                }
            );
        }
        let rejected = [
            "",
            "http://open-meteo.com/",
            "https://open-meteo.com",
            "https://open-meteo.com/?latitude=1",
            "https://open-meteo.com.evil.example/",
            "https://open-meteo.com/ ",
            "https://example.com/",
            "https://github.com/namazso/PawnIO.Modules/extra",
            "https://github.com/outro/PawnIO",
            "javascript:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
        ];
        for url in rejected {
            let error = validate_command(
                &config,
                &UiCommand::OpenExternal {
                    url: url.to_string(),
                },
                0,
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, UiErrorCode::UnsupportedUrl, "{url:?}");
        }
        assert_eq!(
            validate_command(&config, &UiCommand::OpenLogs, 0, None).unwrap(),
            ConfigChange::OpenLogs
        );
    }

    #[test]
    fn search_places_requires_three_trimmed_characters() {
        let config = Config::default();
        for query in ["", "  ", "ab", "  a  ", "áé"] {
            let error = validate_command(
                &config,
                &UiCommand::SearchPlaces {
                    query: query.to_string(),
                },
                0,
                None,
            )
            .unwrap_err();
            assert_eq!(error.code, UiErrorCode::InvalidInput, "{query:?}");
        }
        assert_eq!(
            validate_command(
                &config,
                &UiCommand::SearchPlaces {
                    query: "  São  ".to_string(),
                },
                0,
                None,
            )
            .unwrap(),
            ConfigChange::SearchPlaces {
                query: "São".to_string()
            }
        );
    }

    #[test]
    fn refresh_gpu_or_cpu_is_never_cooldown_limited() {
        let config = manual_config();
        let now = 1_000_000;
        for kind in [IndicatorKind::Gpu, IndicatorKind::Cpu] {
            let change = validate_command(
                &config,
                &UiCommand::RefreshNow { kind: Some(kind) },
                now,
                Some(now),
            )
            .unwrap();
            assert_eq!(
                change,
                ConfigChange::RefreshNow {
                    result: UiValue::Refreshed {
                        sensors_updated: true,
                        weather_updated: false,
                        weather_retry_after_secs: None,
                    }
                },
                "{kind:?}"
            );
        }
    }

    #[test]
    fn refresh_weather_is_limited_to_five_minutes() {
        let config = manual_config();
        let last = 1_000_000i64;
        let within = validate_command(
            &config,
            &UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
            last + 120,
            Some(last),
        )
        .unwrap();
        assert_eq!(
            within,
            ConfigChange::RefreshNow {
                result: UiValue::Refreshed {
                    sensors_updated: false,
                    weather_updated: false,
                    weather_retry_after_secs: Some(180),
                }
            }
        );

        let allowed = validate_command(
            &config,
            &UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
            last + 300,
            Some(last),
        )
        .unwrap();
        assert_eq!(
            allowed,
            ConfigChange::RefreshNow {
                result: UiValue::Refreshed {
                    sensors_updated: false,
                    weather_updated: true,
                    weather_retry_after_secs: None,
                }
            }
        );
    }

    #[test]
    fn refresh_all_within_cooldown_still_updates_sensors() {
        let config = manual_config();
        let last = 1_000_000i64;
        let change = validate_command(
            &config,
            &UiCommand::RefreshNow { kind: None },
            last + 100,
            Some(last),
        )
        .unwrap();
        assert_eq!(
            change,
            ConfigChange::RefreshNow {
                result: UiValue::Refreshed {
                    sensors_updated: true,
                    weather_updated: false,
                    weather_retry_after_secs: Some(200),
                }
            }
        );

        let allowed = validate_command(
            &config,
            &UiCommand::RefreshNow { kind: None },
            last + 300,
            Some(last),
        )
        .unwrap();
        assert_eq!(
            allowed,
            ConfigChange::RefreshNow {
                result: UiValue::Refreshed {
                    sensors_updated: true,
                    weather_updated: true,
                    weather_retry_after_secs: None,
                }
            }
        );
    }

    #[test]
    fn refresh_weather_without_location_returns_no_location() {
        let config = Config::default();
        let error = validate_command(
            &config,
            &UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
            1_000_000,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, UiErrorCode::NoLocation);
    }

    #[test]
    fn refresh_all_without_location_still_updates_sensors() {
        let config = Config::default();
        let change = validate_command(
            &config,
            &UiCommand::RefreshNow { kind: None },
            1_000_000,
            None,
        )
        .unwrap();
        assert_eq!(
            change,
            ConfigChange::RefreshNow {
                result: UiValue::Refreshed {
                    sensors_updated: true,
                    weather_updated: false,
                    weather_retry_after_secs: None,
                }
            }
        );
    }

    #[test]
    fn repeated_sensor_refresh_requests_are_coalesced() {
        let config = Config::default();
        let expected = ConfigChange::RefreshNow {
            result: UiValue::Refreshed {
                sensors_updated: true,
                weather_updated: false,
                weather_retry_after_secs: None,
            },
        };
        for _ in 0..3 {
            let change = validate_command(
                &config,
                &UiCommand::RefreshNow {
                    kind: Some(IndicatorKind::Gpu),
                },
                500,
                None,
            )
            .unwrap();
            assert_eq!(change, expected);
        }
    }

    #[test]
    fn refresh_allowed_handles_boundaries_and_clock_skew() {
        let last = 10_000i64;
        assert_eq!(refresh_allowed(None, last), Ok(()));
        assert_eq!(refresh_allowed(Some(last), last), Err(300));
        assert_eq!(refresh_allowed(Some(last), last + 1), Err(299));
        assert_eq!(refresh_allowed(Some(last), last + 299), Err(1));
        assert_eq!(refresh_allowed(Some(last), last + 300), Ok(()));
        assert_eq!(refresh_allowed(Some(last), last + 4000), Ok(()));
        // Relógio voltou: nunca libera e limita o restante ao descanso máximo.
        assert_eq!(refresh_allowed(Some(last), last - 50), Err(300));
    }

    #[test]
    fn weather_ready_marks_old_cache_as_stale_and_keeps_value() {
        let now = weather_now(28.0);
        let view = weather_ready(
            Language::English,
            Some(&manual_place()),
            &now,
            100,
            Freshness::VeryOld,
        );
        assert_eq!(view.state, IndicatorState::Stale);
        assert_eq!(view.freshness, Freshness::VeryOld);
        assert_eq!(view.temp_c, Some(28.0));
        assert_eq!(view.updated_at_unix, Some(100));
        assert_eq!(WEATHER_CACHE_SCHEMA, 1);
        assert!(
            view.description.contains("Very stale"),
            "{}",
            view.description
        );
        assert!(
            view.description.contains("Updated at"),
            "{}",
            view.description
        );
    }

    #[test]
    fn weather_description_and_indicator_detail_carry_freshness_and_update_time() {
        // 1_700_000_000 UTC = 2023-11-14 22:13:20; com -03:00 => 19:13.
        assert_eq!(format_updated_hhmm(1_700_000_000, -3 * 3600), "19:13");
        let now = weather_now(28.0);
        let fresh = weather_ready(
            Language::English,
            Some(&manual_place()),
            &now,
            1_700_000_000,
            Freshness::Fresh,
        );
        assert_eq!(fresh.description, "Clear sky · 28 °C · Updated at 19:13");
        let fresh_indicator = weather_indicator(&fresh, IconConfig::default(), Language::English);
        assert_eq!(fresh_indicator.state, IndicatorState::Ok);
        assert_eq!(fresh_indicator.detail, fresh.description);

        let stale = weather_ready(
            Language::English,
            Some(&manual_place()),
            &now,
            1_700_000_000,
            Freshness::Stale,
        );
        assert_eq!(
            stale.description,
            "Clear sky · 28 °C · Stale · Updated at 19:13"
        );
        let stale_indicator = weather_indicator(&stale, IconConfig::default(), Language::English);
        assert_eq!(stale_indicator.state, IndicatorState::Stale);
        assert!(stale_indicator.detail.contains("Stale"));
        assert!(stale_indicator.detail.contains("Updated at 19:13"));

        let very_old = weather_ready(
            Language::English,
            Some(&manual_place()),
            &now,
            1_700_000_000,
            Freshness::VeryOld,
        );
        assert_eq!(
            very_old.description,
            "Clear sky · 28 °C · Very stale · Updated at 19:13"
        );
        let old_indicator = weather_indicator(&very_old, IconConfig::default(), Language::English);
        assert_eq!(old_indicator.state, IndicatorState::Stale);
        assert!(old_indicator.detail.contains("Very stale"));
        assert!(old_indicator.detail.contains("Updated at 19:13"));

        let pt_br = weather_ready(
            Language::PortugueseBrazil,
            Some(&manual_place()),
            &now,
            1_700_000_000,
            Freshness::Stale,
        );
        assert_eq!(
            pt_br.description,
            "Céu limpo · 28 °C · Desatualizado · Atualizado às 19:13"
        );
    }

    #[test]
    fn weather_indicator_appends_stale_marker_when_description_lacks_it() {
        // Snapshots/descrições antigas ou construídas sem nota ainda recebem o marcador.
        let mut view = test_weather_view();
        view.description = "Clear sky · 28 °C".to_string();
        view.freshness = Freshness::Stale;
        view.state = IndicatorState::Stale;
        let stale = weather_indicator(&view, IconConfig::default(), Language::English);
        assert_eq!(stale.detail, "Clear sky · 28 °C · Stale");

        view.freshness = Freshness::VeryOld;
        let old = weather_indicator(&view, IconConfig::default(), Language::English);
        assert_eq!(old.detail, "Clear sky · 28 °C · Very stale");

        // Não duplica o marcador quando a descrição já o traz.
        view.description = "Clear sky · 28 °C · Very stale · Updated at 19:13".to_string();
        let old = weather_indicator(&view, IconConfig::default(), Language::English);
        assert_eq!(
            old.detail,
            "Clear sky · 28 °C · Very stale · Updated at 19:13"
        );
    }
}
