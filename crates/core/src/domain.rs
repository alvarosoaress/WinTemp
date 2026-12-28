//! Tipos e regras de domínio: indicadores, leituras, clima e formatação.
//!
//! Este módulo não acessa Windows, rede nem disco.

use serde::{Deserialize, Serialize};

use crate::i18n::Language;

/// Texto exibido quando não há leitura válida (traço em dash, U+2014).
pub const UNAVAILABLE_TEXT: &str = "—";

/// Indicador exibido na faixa, no painel ou nos ícones da bandeja.
///
/// A ordem de declaração também é a ordem canônica (`Gpu < Cpu < Weather`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorKind {
    Gpu,
    Cpu,
    Weather,
}

/// Estado de uma leitura de sensor ou de clima.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadingState {
    Loading,
    Ok { value_c: f32, at_unix_ms: i64 },
    Stale { value_c: f32, at_unix_ms: i64 },
    Unavailable(UnavailableReason),
    Error,
}

/// Motivo de um indicador indisponível.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    NeedsSetup,
    DriverMissing,
    UnsupportedHardware,
    NoReading,
    NeedsLocation,
    Offline,
}

impl UnavailableReason {
    /// Rótulo curto para exibir ao lado de `—`.
    pub fn label(self, language: Language) -> &'static str {
        match language {
            Language::English => match self {
                Self::NeedsSetup => "Helper not installed",
                Self::DriverMissing => "Driver missing",
                Self::UnsupportedHardware => "Unsupported hardware",
                Self::NoReading => "No reading",
                Self::NeedsLocation => "Location not set",
                Self::Offline => "No connection",
            },
            Language::PortugueseBrazil => match self {
                Self::NeedsSetup => "Auxiliar não instalado",
                Self::DriverMissing => "Driver ausente",
                Self::UnsupportedHardware => "Hardware não suportado",
                Self::NoReading => "Sem leitura",
                Self::NeedsLocation => "Localização não definida",
                Self::Offline => "Sem conexão",
            },
        }
    }

    /// Rótulo curto em pt-BR (compatibilidade e testes).
    pub fn label_pt_br(self) -> &'static str {
        self.label(Language::PortugueseBrazil)
    }
}

/// Ícone de um indicador na faixa ou na bandeja.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconKind {
    /// Placa de vídeo com ventoinha (GPU, padrão).
    Gpu,
    /// Ventoinha isolada (GPU).
    GpuFan,
    /// Processador com pinos (CPU, padrão).
    Cpu,
    /// Circuito com contatos (CPU).
    CpuCircuit,
    /// Termômetro (GPU ou CPU).
    Thermometer,
    Weather(WeatherIcon),
    /// Sem ícone.
    None,
}

/// Estado resumido de um indicador, usado para cor e opacidade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndicatorState {
    Loading,
    Ok,
    Stale,
    Unavailable,
    Error,
}

/// Segmento pronto para desenho: ordem, ícone, texto e estado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndicatorView {
    pub kind: IndicatorKind,
    pub icon: IconKind,
    pub text: String,
    pub detail: String,
    pub state: IndicatorState,
}

/// Monitor detectado no sistema, exibido no painel e usado para resolver a escolha.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub device: String,
    pub label: String,
    pub primary: bool,
    /// `true` quando existe uma janela de barra de tarefas neste monitor.
    #[serde(default)]
    pub has_taskbar: bool,
}

/// Modo de colocação da faixa na barra de tarefas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementMode {
    Full,
    Compact,
    Hidden,
}

/// Faixa de alerta para temperaturas altas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeatLevel {
    Normal,
    Warm,
    Hot,
}

/// Ícone de condição do tempo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherIcon {
    ClearDay,
    ClearNight,
    PartlyCloudyDay,
    PartlyCloudyNight,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    FreezingRain,
    Snow,
    Thunderstorm,
    ThunderstormHail,
    Unknown,
}

/// Condição do tempo classificada a partir de um código WMO da Open-Meteo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherCondition {
    ClearDay,
    ClearNight,
    MainlyClearDay,
    MainlyClearNight,
    PartlyCloudyDay,
    PartlyCloudyNight,
    Overcast,
    Fog,
    RimeFog,
    LightDrizzle,
    ModerateDrizzle,
    DenseDrizzle,
    LightFreezingDrizzle,
    DenseFreezingDrizzle,
    SlightRain,
    ModerateRain,
    HeavyRain,
    LightFreezingRain,
    HeavyFreezingRain,
    SlightSnow,
    ModerateSnow,
    HeavySnow,
    SnowGrains,
    SlightRainShowers,
    ModerateRainShowers,
    ViolentRainShowers,
    SlightSnowShowers,
    HeavySnowShowers,
    Thunderstorm,
    ThunderstormWithHail,
    HeavyThunderstorm,
    HeavyThunderstormWithHail,
    Unknown,
}

impl WeatherCondition {
    /// Rótulo exibido no painel e na dica da faixa.
    pub fn label(self, language: Language) -> &'static str {
        match language {
            Language::English => match self {
                Self::ClearDay | Self::ClearNight => "Clear sky",
                Self::MainlyClearDay | Self::MainlyClearNight => "Mainly clear",
                Self::PartlyCloudyDay | Self::PartlyCloudyNight => "Partly cloudy",
                Self::Overcast => "Overcast",
                Self::Fog => "Fog",
                Self::RimeFog => "Freezing fog",
                Self::LightDrizzle => "Light drizzle",
                Self::ModerateDrizzle => "Moderate drizzle",
                Self::DenseDrizzle => "Heavy drizzle",
                Self::LightFreezingDrizzle => "Light freezing drizzle",
                Self::DenseFreezingDrizzle => "Heavy freezing drizzle",
                Self::SlightRain => "Light rain",
                Self::ModerateRain => "Moderate rain",
                Self::HeavyRain => "Heavy rain",
                Self::LightFreezingRain => "Light freezing rain",
                Self::HeavyFreezingRain => "Heavy freezing rain",
                Self::SlightSnow => "Light snow",
                Self::ModerateSnow => "Moderate snow",
                Self::HeavySnow => "Heavy snow",
                Self::SnowGrains => "Snow grains",
                Self::SlightRainShowers => "Light rain showers",
                Self::ModerateRainShowers => "Moderate rain showers",
                Self::ViolentRainShowers => "Violent rain showers",
                Self::SlightSnowShowers => "Light snow showers",
                Self::HeavySnowShowers => "Heavy snow showers",
                Self::Thunderstorm => "Thunderstorm",
                Self::ThunderstormWithHail => "Thunderstorm with hail",
                Self::HeavyThunderstorm => "Severe thunderstorm",
                Self::HeavyThunderstormWithHail => "Severe thunderstorm with hail",
                Self::Unknown => "Unknown condition",
            },
            Language::PortugueseBrazil => match self {
                Self::ClearDay | Self::ClearNight => "Céu limpo",
                Self::MainlyClearDay | Self::MainlyClearNight => "Predominantemente limpo",
                Self::PartlyCloudyDay | Self::PartlyCloudyNight => "Parcialmente nublado",
                Self::Overcast => "Encoberto",
                Self::Fog => "Neblina",
                Self::RimeFog => "Neblina com geada",
                Self::LightDrizzle => "Garoa fraca",
                Self::ModerateDrizzle => "Garoa moderada",
                Self::DenseDrizzle => "Garoa intensa",
                Self::LightFreezingDrizzle => "Garoa congelante fraca",
                Self::DenseFreezingDrizzle => "Garoa congelante intensa",
                Self::SlightRain => "Chuva fraca",
                Self::ModerateRain => "Chuva moderada",
                Self::HeavyRain => "Chuva forte",
                Self::LightFreezingRain => "Chuva congelante fraca",
                Self::HeavyFreezingRain => "Chuva congelante forte",
                Self::SlightSnow => "Neve fraca",
                Self::ModerateSnow => "Neve moderada",
                Self::HeavySnow => "Neve forte",
                Self::SnowGrains => "Grãos de neve",
                Self::SlightRainShowers => "Pancadas de chuva fracas",
                Self::ModerateRainShowers => "Pancadas de chuva moderadas",
                Self::ViolentRainShowers => "Pancadas de chuva fortes",
                Self::SlightSnowShowers => "Pancadas de neve fracas",
                Self::HeavySnowShowers => "Pancadas de neve fortes",
                Self::Thunderstorm => "Tempestade",
                Self::ThunderstormWithHail => "Tempestade com granizo",
                Self::HeavyThunderstorm => "Tempestade forte",
                Self::HeavyThunderstormWithHail => "Tempestade forte com granizo",
                Self::Unknown => "Condição não identificada",
            },
        }
    }

    /// Rótulo em pt-BR (compatibilidade e testes).
    pub fn label_pt_br(self) -> &'static str {
        self.label(Language::PortugueseBrazil)
    }

    /// Ícone correspondente à condição, já considerando dia ou noite.
    pub fn icon(self) -> WeatherIcon {
        match self {
            Self::ClearDay | Self::MainlyClearDay => WeatherIcon::ClearDay,
            Self::ClearNight | Self::MainlyClearNight => WeatherIcon::ClearNight,
            Self::PartlyCloudyDay => WeatherIcon::PartlyCloudyDay,
            Self::PartlyCloudyNight => WeatherIcon::PartlyCloudyNight,
            Self::Overcast => WeatherIcon::Cloudy,
            Self::Fog | Self::RimeFog => WeatherIcon::Fog,
            Self::LightDrizzle | Self::ModerateDrizzle | Self::DenseDrizzle => WeatherIcon::Drizzle,
            Self::SlightRain
            | Self::ModerateRain
            | Self::HeavyRain
            | Self::SlightRainShowers
            | Self::ModerateRainShowers
            | Self::ViolentRainShowers => WeatherIcon::Rain,
            Self::LightFreezingDrizzle
            | Self::DenseFreezingDrizzle
            | Self::LightFreezingRain
            | Self::HeavyFreezingRain => WeatherIcon::FreezingRain,
            Self::SlightSnow
            | Self::ModerateSnow
            | Self::HeavySnow
            | Self::SnowGrains
            | Self::SlightSnowShowers
            | Self::HeavySnowShowers => WeatherIcon::Snow,
            Self::Thunderstorm | Self::HeavyThunderstorm => WeatherIcon::Thunderstorm,
            Self::ThunderstormWithHail | Self::HeavyThunderstormWithHail => {
                WeatherIcon::ThunderstormHail
            }
            Self::Unknown => WeatherIcon::Unknown,
        }
    }
}

/// Classificação dos códigos WMO usados pela Open-Meteo.
#[derive(Debug, Clone, Copy)]
pub struct WmoCode;

impl WmoCode {
    /// Converte o código `weather_code` em condição, ícone e rótulo pt-BR.
    ///
    /// Códigos desconhecidos caem em [`WeatherCondition::Unknown`] e nunca
    /// viram um valor inventado.
    pub fn classify(code: u16, is_day: bool) -> WeatherCondition {
        match code {
            0 => pick(
                is_day,
                WeatherCondition::ClearDay,
                WeatherCondition::ClearNight,
            ),
            1 => pick(
                is_day,
                WeatherCondition::MainlyClearDay,
                WeatherCondition::MainlyClearNight,
            ),
            2 => pick(
                is_day,
                WeatherCondition::PartlyCloudyDay,
                WeatherCondition::PartlyCloudyNight,
            ),
            3 => WeatherCondition::Overcast,
            45 => WeatherCondition::Fog,
            48 => WeatherCondition::RimeFog,
            51 => WeatherCondition::LightDrizzle,
            53 => WeatherCondition::ModerateDrizzle,
            55 => WeatherCondition::DenseDrizzle,
            56 => WeatherCondition::LightFreezingDrizzle,
            57 => WeatherCondition::DenseFreezingDrizzle,
            61 => WeatherCondition::SlightRain,
            63 => WeatherCondition::ModerateRain,
            65 => WeatherCondition::HeavyRain,
            66 => WeatherCondition::LightFreezingRain,
            67 => WeatherCondition::HeavyFreezingRain,
            71 => WeatherCondition::SlightSnow,
            73 => WeatherCondition::ModerateSnow,
            75 => WeatherCondition::HeavySnow,
            77 => WeatherCondition::SnowGrains,
            80 => WeatherCondition::SlightRainShowers,
            81 => WeatherCondition::ModerateRainShowers,
            82 => WeatherCondition::ViolentRainShowers,
            85 => WeatherCondition::SlightSnowShowers,
            86 => WeatherCondition::HeavySnowShowers,
            95 => WeatherCondition::Thunderstorm,
            96 => WeatherCondition::ThunderstormWithHail,
            97 => WeatherCondition::HeavyThunderstorm,
            99 => WeatherCondition::HeavyThunderstormWithHail,
            _ => WeatherCondition::Unknown,
        }
    }
}

fn pick(
    day: bool,
    day_condition: WeatherCondition,
    night_condition: WeatherCondition,
) -> WeatherCondition {
    if day { day_condition } else { night_condition }
}

/// Texto de valor indisponível: `—`.
pub fn format_unavailable() -> &'static str {
    UNAVAILABLE_TEXT
}

/// Formata a temperatura para a faixa, arredondando para graus inteiros.
///
/// `28.6` vira `"29°"`; `-0.4` vira `"0°"`; valores não finitos viram `"—"`.
pub fn format_temp_strip(value_c: f32) -> String {
    match rounded_temp(value_c) {
        Some(value) => format!("{value}°"),
        None => format_unavailable().to_string(),
    }
}

/// Formata a temperatura para o painel e a dica, com unidade em pt-BR.
///
/// `29.0` vira `"29 °C"`; valores não finitos viram `"—"`.
pub fn format_temp_full(value_c: f32) -> String {
    match rounded_temp(value_c) {
        Some(value) => format!("{value} °C"),
        None => format_unavailable().to_string(),
    }
}

/// Faixa de alerta: `Normal` abaixo de 80 °C, `Warm` a partir de 80 °C,
/// `Hot` a partir de 90 °C.
pub fn heat_level(value_c: f32) -> HeatLevel {
    if value_c >= 90.0 {
        HeatLevel::Hot
    } else if value_c >= 80.0 {
        HeatLevel::Warm
    } else {
        HeatLevel::Normal
    }
}

fn rounded_temp(value_c: f32) -> Option<i32> {
    if !value_c.is_finite() {
        return None;
    }
    let rounded = value_c.round();
    // Normaliza -0.0 para 0.0 para nunca exibir "-0".
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    Some(rounded as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_follow_language_with_english_as_default() {
        assert_eq!(
            UnavailableReason::NeedsSetup.label(Language::English),
            "Helper not installed"
        );
        assert_eq!(
            UnavailableReason::NeedsSetup.label(Language::PortugueseBrazil),
            "Auxiliar não instalado"
        );
        assert_eq!(
            WmoCode::classify(0, true).label(Language::English),
            "Clear sky"
        );
        assert_eq!(
            WmoCode::classify(0, true).label(Language::PortugueseBrazil),
            "Céu limpo"
        );
        assert_eq!(
            WmoCode::classify(96, true).label(Language::English),
            "Thunderstorm with hail"
        );
        assert_eq!(
            WmoCode::classify(1234, true).label(Language::English),
            "Unknown condition"
        );
    }

    #[test]
    fn formats_temperatures_for_strip_and_for_panel() {
        assert_eq!(format_temp_strip(28.6), "29°");
        assert_eq!(format_temp_strip(-0.4), "0°");
        assert_eq!(format_temp_full(29.0), "29 °C");
        assert_eq!(heat_level(79.9), HeatLevel::Normal);
        assert_eq!(heat_level(80.0), HeatLevel::Warm);
        assert_eq!(heat_level(90.0), HeatLevel::Hot);
    }

    #[test]
    fn formats_negative_rounding_and_unavailable_values() {
        assert_eq!(format_temp_strip(-2.6), "-3°");
        assert_eq!(format_temp_strip(0.0), "0°");
        assert_eq!(format_temp_full(-0.4), "0 °C");
        assert_eq!(format_temp_full(28.6), "29 °C");
        assert_eq!(format_unavailable(), "—");
        assert_eq!(format_temp_strip(f32::NAN), "—");
        assert_eq!(format_temp_full(f32::INFINITY), "—");
        assert_eq!(heat_level(89.9), HeatLevel::Warm);
        assert_eq!(heat_level(90.1), HeatLevel::Hot);
        assert_eq!(heat_level(f32::NAN), HeatLevel::Normal);
    }

    #[test]
    fn maps_every_documented_wmo_code() {
        // Tabela: (código, ícone de dia, ícone de noite, rótulo pt-BR).
        let cases: [(u16, WeatherIcon, WeatherIcon, &str); 29] = [
            (
                0,
                WeatherIcon::ClearDay,
                WeatherIcon::ClearNight,
                "Céu limpo",
            ),
            (
                1,
                WeatherIcon::ClearDay,
                WeatherIcon::ClearNight,
                "Predominantemente limpo",
            ),
            (
                2,
                WeatherIcon::PartlyCloudyDay,
                WeatherIcon::PartlyCloudyNight,
                "Parcialmente nublado",
            ),
            (3, WeatherIcon::Cloudy, WeatherIcon::Cloudy, "Encoberto"),
            (45, WeatherIcon::Fog, WeatherIcon::Fog, "Neblina"),
            (48, WeatherIcon::Fog, WeatherIcon::Fog, "Neblina com geada"),
            (
                51,
                WeatherIcon::Drizzle,
                WeatherIcon::Drizzle,
                "Garoa fraca",
            ),
            (
                53,
                WeatherIcon::Drizzle,
                WeatherIcon::Drizzle,
                "Garoa moderada",
            ),
            (
                55,
                WeatherIcon::Drizzle,
                WeatherIcon::Drizzle,
                "Garoa intensa",
            ),
            (
                56,
                WeatherIcon::FreezingRain,
                WeatherIcon::FreezingRain,
                "Garoa congelante fraca",
            ),
            (
                57,
                WeatherIcon::FreezingRain,
                WeatherIcon::FreezingRain,
                "Garoa congelante intensa",
            ),
            (61, WeatherIcon::Rain, WeatherIcon::Rain, "Chuva fraca"),
            (63, WeatherIcon::Rain, WeatherIcon::Rain, "Chuva moderada"),
            (65, WeatherIcon::Rain, WeatherIcon::Rain, "Chuva forte"),
            (
                66,
                WeatherIcon::FreezingRain,
                WeatherIcon::FreezingRain,
                "Chuva congelante fraca",
            ),
            (
                67,
                WeatherIcon::FreezingRain,
                WeatherIcon::FreezingRain,
                "Chuva congelante forte",
            ),
            (71, WeatherIcon::Snow, WeatherIcon::Snow, "Neve fraca"),
            (73, WeatherIcon::Snow, WeatherIcon::Snow, "Neve moderada"),
            (75, WeatherIcon::Snow, WeatherIcon::Snow, "Neve forte"),
            (77, WeatherIcon::Snow, WeatherIcon::Snow, "Grãos de neve"),
            (
                80,
                WeatherIcon::Rain,
                WeatherIcon::Rain,
                "Pancadas de chuva fracas",
            ),
            (
                81,
                WeatherIcon::Rain,
                WeatherIcon::Rain,
                "Pancadas de chuva moderadas",
            ),
            (
                82,
                WeatherIcon::Rain,
                WeatherIcon::Rain,
                "Pancadas de chuva fortes",
            ),
            (
                85,
                WeatherIcon::Snow,
                WeatherIcon::Snow,
                "Pancadas de neve fracas",
            ),
            (
                86,
                WeatherIcon::Snow,
                WeatherIcon::Snow,
                "Pancadas de neve fortes",
            ),
            (
                95,
                WeatherIcon::Thunderstorm,
                WeatherIcon::Thunderstorm,
                "Tempestade",
            ),
            (
                96,
                WeatherIcon::ThunderstormHail,
                WeatherIcon::ThunderstormHail,
                "Tempestade com granizo",
            ),
            (
                97,
                WeatherIcon::Thunderstorm,
                WeatherIcon::Thunderstorm,
                "Tempestade forte",
            ),
            (
                99,
                WeatherIcon::ThunderstormHail,
                WeatherIcon::ThunderstormHail,
                "Tempestade forte com granizo",
            ),
        ];

        for (code, day_icon, night_icon, label) in cases {
            let day = WmoCode::classify(code, true);
            let night = WmoCode::classify(code, false);
            assert_eq!(day.icon(), day_icon, "ícone de dia do código {code}");
            assert_eq!(night.icon(), night_icon, "ícone de noite do código {code}");
            assert_eq!(day.label_pt_br(), label, "rótulo do código {code}");
            assert_eq!(
                night.label_pt_br(),
                label,
                "rótulo noturno do código {code}"
            );
        }

        // Casos citados no plano.
        assert_eq!(WmoCode::classify(0, true).icon(), WeatherIcon::ClearDay);
        assert_eq!(WmoCode::classify(0, false).icon(), WeatherIcon::ClearNight);
        assert_eq!(
            WmoCode::classify(2, false).icon(),
            WeatherIcon::PartlyCloudyNight
        );
        assert_eq!(
            WmoCode::classify(57, true).icon(),
            WeatherIcon::FreezingRain
        );
        assert_eq!(
            WmoCode::classify(97, true).icon(),
            WeatherIcon::Thunderstorm
        );
        assert_eq!(
            WmoCode::classify(96, true).icon(),
            WeatherIcon::ThunderstormHail
        );
        assert_eq!(
            WmoCode::classify(1234, true).label_pt_br(),
            "Condição não identificada"
        );
        assert_eq!(WmoCode::classify(1234, true).icon(), WeatherIcon::Unknown);
        assert_eq!(WmoCode::classify(1234, false).icon(), WeatherIcon::Unknown);
    }

    #[test]
    fn indicator_kind_serializes_as_snake_case_and_sorts_gpu_cpu_weather() {
        assert_eq!(
            serde_json::to_string(&IndicatorKind::Gpu).unwrap(),
            "\"gpu\""
        );
        assert_eq!(
            serde_json::to_string(&IndicatorKind::Cpu).unwrap(),
            "\"cpu\""
        );
        assert_eq!(
            serde_json::to_string(&IndicatorKind::Weather).unwrap(),
            "\"weather\""
        );
        let mut kinds = vec![
            IndicatorKind::Weather,
            IndicatorKind::Gpu,
            IndicatorKind::Cpu,
        ];
        kinds.sort();
        assert_eq!(
            kinds,
            vec![
                IndicatorKind::Gpu,
                IndicatorKind::Cpu,
                IndicatorKind::Weather
            ]
        );
    }

    #[test]
    fn reading_state_roundtrips_through_json() {
        let states = [
            ReadingState::Loading,
            ReadingState::Ok {
                value_c: 45.5,
                at_unix_ms: 1_700_000_000_000,
            },
            ReadingState::Stale {
                value_c: 52.0,
                at_unix_ms: 1_700_000_000_500,
            },
            ReadingState::Unavailable(UnavailableReason::NeedsSetup),
            ReadingState::Error,
        ];
        for state in states {
            let json = serde_json::to_string(&state).unwrap();
            let back: ReadingState = serde_json::from_str(&json).unwrap();
            assert_eq!(back, state);
        }
        assert_eq!(
            serde_json::to_string(&ReadingState::Unavailable(UnavailableReason::NeedsLocation))
                .unwrap(),
            "{\"unavailable\":\"needs_location\"}"
        );
    }

    #[test]
    fn indicator_view_roundtrips_through_json() {
        let view = IndicatorView {
            kind: IndicatorKind::Weather,
            icon: IconKind::Weather(WeatherIcon::ClearDay),
            text: "29°".to_string(),
            detail: "Céu limpo · 29 °C".to_string(),
            state: IndicatorState::Ok,
        };
        let json = serde_json::to_string(&view).unwrap();
        let back: IndicatorView = serde_json::from_str(&json).unwrap();
        assert_eq!(back, view);

        let gpu = IndicatorView {
            kind: IndicatorKind::Gpu,
            icon: IconKind::Gpu,
            text: "—".to_string(),
            detail: "Sem leitura".to_string(),
            state: IndicatorState::Unavailable,
        };
        let json = serde_json::to_string(&gpu).unwrap();
        assert!(json.contains("\"icon\":\"gpu\""), "{json}");
        assert!(json.contains("\"state\":\"unavailable\""), "{json}");
        assert_eq!(serde_json::from_str::<IndicatorView>(&json).unwrap(), gpu);
    }

    #[test]
    fn new_icon_kinds_serialize_as_snake_case_and_roundtrip() {
        for (icon, json) in [
            (IconKind::GpuFan, "\"gpu_fan\""),
            (IconKind::CpuCircuit, "\"cpu_circuit\""),
            (IconKind::Thermometer, "\"thermometer\""),
            (IconKind::None, "\"none\""),
        ] {
            let encoded = serde_json::to_string(&icon).unwrap();
            assert_eq!(encoded, json);
            assert_eq!(serde_json::from_str::<IconKind>(&encoded).unwrap(), icon);
        }
    }

    #[test]
    fn monitor_info_roundtrips_through_json_with_all_fields() {
        let info = MonitorInfo {
            device: "\\\\.\\DISPLAY1".to_string(),
            label: "Monitor 1 · 2560×1440 (principal)".to_string(),
            primary: true,
            has_taskbar: true,
        };
        let value = serde_json::to_value(&info).unwrap();
        assert_eq!(value["device"], "\\\\.\\DISPLAY1");
        assert_eq!(value["label"], "Monitor 1 · 2560×1440 (principal)");
        assert_eq!(value["primary"], true);
        assert_eq!(value["has_taskbar"], true);
        let json = serde_json::to_string(&info).unwrap();
        let back: MonitorInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(back, info);
        let legacy: MonitorInfo = serde_json::from_value(serde_json::json!({
            "device": "\\\\.\\DISPLAY2",
            "label": "Monitor 2 · 1920×1080",
            "primary": false,
        }))
        .unwrap();
        assert!(!legacy.has_taskbar);
    }

    #[test]
    fn placement_mode_and_enum_serialization_use_snake_case() {
        assert_eq!(
            serde_json::to_string(&PlacementMode::Full).unwrap(),
            "\"full\""
        );
        assert_eq!(
            serde_json::to_string(&PlacementMode::Compact).unwrap(),
            "\"compact\""
        );
        assert_eq!(
            serde_json::to_string(&PlacementMode::Hidden).unwrap(),
            "\"hidden\""
        );
        for mode in [
            PlacementMode::Full,
            PlacementMode::Compact,
            PlacementMode::Hidden,
        ] {
            let back: PlacementMode =
                serde_json::from_str(&serde_json::to_string(&mode).unwrap()).unwrap();
            assert_eq!(back, mode);
        }
    }
}
