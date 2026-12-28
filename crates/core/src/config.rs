//! Configuração versionada do Monitor de Barra: estrutura, padrões e validação.
//!
//! O JSON é legível e os campos são validados antes de qualquer gravação.
//! Este módulo não acessa disco; quem persiste é [`crate::config_store`].

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::domain::{IconKind, IndicatorKind, MonitorInfo, WeatherIcon};
pub use crate::i18n::Language;
use crate::i18n::{fill, strings};

/// Versão de schema gravada por esta build.
pub const CURRENT_SCHEMA: u32 = 1;

/// Tamanho máximo, em caracteres, de um nome de dispositivo de monitor.
pub const MAX_MONITOR_DEVICE_LEN: usize = 128;

/// Distância máxima, em DIP, entre a faixa e a bandeja.
pub const MAX_POSITION_DIP: i32 = 10_000;

/// Intervalos aceitos para a leitura dos sensores, em segundos.
pub const SENSOR_INTERVALS_SECS: [u32; 3] = [2, 5, 10];

/// Intervalos aceitos para a atualização do clima, em minutos.
pub const WEATHER_INTERVALS_MINS: [u32; 3] = [15, 30, 60];

/// Configuração completa do aplicativo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub schema_version: u32,
    pub indicators: IndicatorConfig,
    pub refresh: RefreshConfig,
    pub weather: WeatherConfig,
    pub tray: TrayConfig,
    pub startup: StartupConfig,
    pub theme: Theme,
    pub language: Language,
    pub icons: IconConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA,
            indicators: IndicatorConfig::default(),
            refresh: RefreshConfig::default(),
            weather: WeatherConfig::default(),
            tray: TrayConfig::default(),
            startup: StartupConfig::default(),
            theme: Theme::default(),
            language: Language::default(),
            icons: IconConfig::default(),
        }
    }
}

impl Config {
    /// Valida os valores e retorna o primeiro problema encontrado.
    ///
    /// Não corrige campos: um config inválido é rejeitado pelo save e tratado
    /// como corrupção na carga, preservando o arquivo original.
    pub fn validate(&mut self) -> Result<(), ConfigError> {
        if self.schema_version > CURRENT_SCHEMA {
            return Err(ConfigError::FutureVersion {
                found: self.schema_version,
                supported: CURRENT_SCHEMA,
            });
        }
        if !SENSOR_INTERVALS_SECS.contains(&self.refresh.sensors_secs) {
            return Err(ConfigError::InvalidSensorsInterval(
                self.refresh.sensors_secs,
            ));
        }
        if !WEATHER_INTERVALS_MINS.contains(&self.refresh.weather_mins) {
            return Err(ConfigError::InvalidWeatherInterval(
                self.refresh.weather_mins,
            ));
        }
        // Sem deduplicar: duplicata, ausência ou item extra quebram a igualdade.
        let mut sorted = self.indicators.order.clone();
        sorted.sort();
        if sorted
            != [
                IndicatorKind::Gpu,
                IndicatorKind::Cpu,
                IndicatorKind::Weather,
            ]
        {
            return Err(ConfigError::InvalidIndicatorOrder);
        }
        if let LocationSetting::Manual { place } = &self.weather.location {
            place.validate()?;
        }
        if let MonitorChoice::Specific { device } = &self.tray.monitor
            && !valid_monitor_device(device)
        {
            return Err(ConfigError::InvalidMonitor);
        }
        for (device, gap) in &self.tray.positions {
            if !valid_position_key(device) || !(0..=MAX_POSITION_DIP).contains(gap) {
                return Err(ConfigError::InvalidTrayPosition);
            }
        }
        Ok(())
    }
}

fn valid_monitor_device(device: &str) -> bool {
    !device.trim().is_empty()
        && device.trim() == device
        && !device.chars().any(char::is_control)
        && device.chars().count() <= MAX_MONITOR_DEVICE_LEN
}

fn valid_position_key(key: &str) -> bool {
    !key.trim().is_empty()
        && !key.chars().any(char::is_control)
        && key.chars().count() <= MAX_MONITOR_DEVICE_LEN
}

/// Ícone alternativo da GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuIconChoice {
    #[default]
    Card,
    Fan,
    Thermometer,
    None,
}

/// Ícone alternativo da CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuIconChoice {
    #[default]
    Processor,
    Circuit,
    Thermometer,
    None,
}

/// Modo dos ícones do clima.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherIconChoice {
    /// Ícone automático da condição atual.
    #[default]
    Standard,
    None,
}

/// Preferências visuais dos ícones dos indicadores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IconConfig {
    pub gpu: GpuIconChoice,
    pub cpu: CpuIconChoice,
    pub weather: WeatherIconChoice,
}

impl IconConfig {
    /// Glifo efetivo do indicador conforme as escolhas e a condição do clima.
    pub fn indicator_icon(self, kind: IndicatorKind, weather: WeatherIcon) -> IconKind {
        match kind {
            IndicatorKind::Gpu => match self.gpu {
                GpuIconChoice::Card => IconKind::Gpu,
                GpuIconChoice::Fan => IconKind::GpuFan,
                GpuIconChoice::Thermometer => IconKind::Thermometer,
                GpuIconChoice::None => IconKind::None,
            },
            IndicatorKind::Cpu => match self.cpu {
                CpuIconChoice::Processor => IconKind::Cpu,
                CpuIconChoice::Circuit => IconKind::CpuCircuit,
                CpuIconChoice::Thermometer => IconKind::Thermometer,
                CpuIconChoice::None => IconKind::None,
            },
            IndicatorKind::Weather => match self.weather {
                WeatherIconChoice::Standard => IconKind::Weather(weather),
                WeatherIconChoice::None => IconKind::None,
            },
        }
    }
}

/// Quais indicadores aparecem e em que ordem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndicatorConfig {
    /// Permutação de `[Gpu, Cpu, Weather]`.
    pub order: Vec<IndicatorKind>,
    pub visible: VisibleIndicators,
}

impl Default for IndicatorConfig {
    fn default() -> Self {
        Self {
            order: vec![
                IndicatorKind::Gpu,
                IndicatorKind::Cpu,
                IndicatorKind::Weather,
            ],
            visible: VisibleIndicators::default(),
        }
    }
}

impl IndicatorConfig {
    /// Diz se o indicador está visível na faixa e na bandeja.
    pub fn is_visible(&self, kind: IndicatorKind) -> bool {
        self.visible.get(kind)
    }

    /// Liga ou desliga a visibilidade do indicador.
    pub fn set_visible(&mut self, kind: IndicatorKind, visible: bool) {
        self.visible.set(kind, visible);
    }

    /// Indicadores visíveis, na ordem configurada.
    pub fn visible_in_order(&self) -> Vec<IndicatorKind> {
        self.order
            .iter()
            .copied()
            .filter(|kind| self.is_visible(*kind))
            .collect()
    }
}

/// Visibilidade individual de cada indicador. Todos começam visíveis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VisibleIndicators {
    pub gpu: bool,
    pub cpu: bool,
    pub weather: bool,
}

impl Default for VisibleIndicators {
    fn default() -> Self {
        Self {
            gpu: true,
            cpu: true,
            weather: true,
        }
    }
}

impl VisibleIndicators {
    pub fn get(&self, kind: IndicatorKind) -> bool {
        match kind {
            IndicatorKind::Gpu => self.gpu,
            IndicatorKind::Cpu => self.cpu,
            IndicatorKind::Weather => self.weather,
        }
    }

    pub fn set(&mut self, kind: IndicatorKind, visible: bool) {
        match kind {
            IndicatorKind::Gpu => self.gpu = visible,
            IndicatorKind::Cpu => self.cpu = visible,
            IndicatorKind::Weather => self.weather = visible,
        }
    }
}

/// Intervalos de atualização.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RefreshConfig {
    /// Segundos entre leituras dos sensores: 2, 5 ou 10.
    pub sensors_secs: u32,
    /// Minutos entre atualizações do clima: 15, 30 ou 60.
    pub weather_mins: u32,
}

impl Default for RefreshConfig {
    fn default() -> Self {
        Self {
            sensors_secs: 5,
            weather_mins: 30,
        }
    }
}

/// Preferências de clima.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherConfig {
    pub location: LocationSetting,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            location: LocationSetting::Unset,
        }
    }
}

/// Escolha de localização do clima. `Unset` nunca dispara rede.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LocationSetting {
    #[default]
    Unset,
    Ip,
    Manual {
        place: Place,
    },
}

/// Lugar usado para consultar o clima.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    #[serde(default)]
    pub admin1: Option<String>,
    #[serde(default)]
    pub country_code: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub timezone: Option<String>,
    pub source: PlaceSource,
}

impl Place {
    /// Exige nome não vazio e coordenadas finitas dentro das faixas válidas.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.name.trim().is_empty() {
            return Err(ConfigError::InvalidPlaceName);
        }
        let latitude_ok = self.latitude.is_finite() && (-90.0..=90.0).contains(&self.latitude);
        let longitude_ok = self.longitude.is_finite() && (-180.0..=180.0).contains(&self.longitude);
        if !latitude_ok || !longitude_ok {
            return Err(ConfigError::InvalidPlaceCoordinates);
        }
        Ok(())
    }
}

/// Origem de um [`Place`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceSource {
    IpWhoIs,
    IpData,
    FreeIpApi,
    Manual,
}

/// Posição dos indicadores: faixa preferida com fallback, ou só bandeja.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayMode {
    #[default]
    TaskbarPreferred,
    TrayOnly,
}

/// Aparência dos ícones no modo de fallback da bandeja.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackIconMode {
    #[default]
    Numeric,
    Single,
}

/// Escolha do monitor em que a faixa aparece.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum MonitorChoice {
    #[default]
    Primary,
    Specific {
        device: String,
    },
}

impl Serialize for MonitorChoice {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;
        match self {
            Self::Primary => serializer.serialize_str("primary"),
            Self::Specific { device } => {
                let mut state = serializer.serialize_struct("MonitorChoice", 2)?;
                state.serialize_field("type", "specific")?;
                state.serialize_field("device", device)?;
                state.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for MonitorChoice {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Named(String),
            Tagged {
                #[serde(rename = "type")]
                kind: String,
                #[serde(default)]
                device: Option<String>,
            },
        }

        use serde::de::Error;
        match Repr::deserialize(deserializer)? {
            Repr::Named(kind) if kind == "primary" => Ok(Self::Primary),
            Repr::Tagged { kind, .. } if kind == "primary" => Ok(Self::Primary),
            Repr::Tagged {
                kind,
                device: Some(device),
            } if kind == "specific" => Ok(Self::Specific { device }),
            Repr::Named(kind) | Repr::Tagged { kind, .. } => Err(D::Error::custom(format!(
                "escolha de monitor inválida: {kind}"
            ))),
        }
    }
}

/// Resolve o dispositivo de exibição efetivo para a escolha.
///
/// `Specific` usa o dispositivo escolhido quando detectado; se sumiu, cai no
/// monitor principal. Lista vazia resulta em `None`.
pub fn resolve_monitor_device(choice: &MonitorChoice, monitors: &[MonitorInfo]) -> Option<String> {
    let selected = match choice {
        MonitorChoice::Primary => monitors.iter().find(|monitor| monitor.primary),
        MonitorChoice::Specific { device } => {
            let exact = monitors.iter().find(|monitor| monitor.device == *device);
            exact.or_else(|| monitors.iter().find(|monitor| monitor.primary))
        }
    };
    selected.map(|monitor| monitor.device.clone())
}

/// Preferências da bandeja e do fallback.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrayConfig {
    pub mode: TrayMode,
    pub fallback_icon_mode: FallbackIconMode,
    #[serde(default)]
    pub monitor: MonitorChoice,
    #[serde(default)]
    pub positions: BTreeMap<String, i32>,
}

/// Início com o Windows. O estado efetivo é conferido no registro.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StartupConfig {
    pub with_windows: bool,
}

/// Tema do painel de configurações. A faixa sempre segue o tema da barra.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
    #[default]
    System,
}

/// Tipo de intervalo alterado por um comando de configuração.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshKind {
    Sensors,
    Weather,
}

/// Problema encontrado ao validar a configuração.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    FutureVersion { found: u32, supported: u32 },
    InvalidSensorsInterval(u32),
    InvalidWeatherInterval(u32),
    InvalidIndicatorOrder,
    InvalidPlaceName,
    InvalidPlaceCoordinates,
    InvalidMonitor,
    InvalidTrayPosition,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FutureVersion { found, supported } => write!(
                f,
                "a configuração é da versão {found}, mais nova que a suportada ({supported})"
            ),
            Self::InvalidSensorsInterval(value) => write!(
                f,
                "intervalo dos sensores inválido: {value} s (use 2, 5 ou 10)"
            ),
            Self::InvalidWeatherInterval(value) => write!(
                f,
                "intervalo do clima inválido: {value} min (use 15, 30 ou 60)"
            ),
            Self::InvalidIndicatorOrder => {
                write!(
                    f,
                    "a ordem dos indicadores deve conter GPU, CPU e clima uma vez cada"
                )
            }
            Self::InvalidPlaceName => write!(f, "o nome da cidade não pode ficar vazio"),
            Self::InvalidPlaceCoordinates => {
                write!(f, "as coordenadas da cidade estão fora da faixa válida")
            }
            Self::InvalidMonitor => {
                write!(f, "o monitor escolhido é inválido")
            }
            Self::InvalidTrayPosition => {
                write!(
                    f,
                    "a posição da faixa é inválida (monitor desconhecido ou distância fora de 0 a {MAX_POSITION_DIP} DIP)"
                )
            }
        }
    }
}

impl ConfigError {
    /// Mensagem no idioma da interface.
    pub fn localized(&self, language: Language) -> String {
        let t = strings(language);
        match self {
            Self::FutureVersion { found, supported } => fill(
                t.config_future_version,
                &[
                    ("found", &found.to_string()),
                    ("supported", &supported.to_string()),
                ],
            ),
            Self::InvalidSensorsInterval(value) => fill(
                t.config_invalid_sensors_interval,
                &[("value", &value.to_string())],
            ),
            Self::InvalidWeatherInterval(value) => fill(
                t.config_invalid_weather_interval,
                &[("value", &value.to_string())],
            ),
            Self::InvalidIndicatorOrder => t.config_invalid_indicator_order.to_string(),
            Self::InvalidPlaceName => t.config_invalid_place_name.to_string(),
            Self::InvalidPlaceCoordinates => t.config_invalid_place_coords.to_string(),
            Self::InvalidMonitor => t.config_invalid_monitor.to_string(),
            Self::InvalidTrayPosition => fill(
                t.config_invalid_tray_position,
                &[("max", &MAX_POSITION_DIP.to_string())],
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{IconKind, IndicatorKind, MonitorInfo, WeatherIcon};

    fn monitor_info(device: &str, primary: bool) -> MonitorInfo {
        MonitorInfo {
            device: device.to_string(),
            label: format!("Monitor para {device}"),
            primary,
            has_taskbar: true,
        }
    }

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

    #[test]
    fn defaults_match_documented_values() {
        let cfg = Config::default();
        assert_eq!(cfg.schema_version, CURRENT_SCHEMA);
        assert_eq!(
            cfg.indicators.order,
            vec![
                IndicatorKind::Gpu,
                IndicatorKind::Cpu,
                IndicatorKind::Weather
            ]
        );
        assert!(cfg.indicators.is_visible(IndicatorKind::Gpu));
        assert!(cfg.indicators.is_visible(IndicatorKind::Cpu));
        assert!(cfg.indicators.is_visible(IndicatorKind::Weather));
        assert_eq!(cfg.refresh.sensors_secs, 5);
        assert_eq!(cfg.refresh.weather_mins, 30);
        assert_eq!(cfg.weather.location, LocationSetting::Unset);
        assert_eq!(cfg.tray.mode, TrayMode::TaskbarPreferred);
        assert_eq!(cfg.tray.fallback_icon_mode, FallbackIconMode::Numeric);
        assert_eq!(cfg.theme, Theme::System);
        assert_eq!(cfg.language, Language::English);
        assert!(!cfg.startup.with_windows);
        assert_eq!(cfg.clone().validate(), Ok(()));
    }

    #[test]
    fn validate_rejects_intervals_outside_allowed_sets() {
        let mut cfg = Config::default();
        for valid in [2, 5, 10] {
            cfg.refresh.sensors_secs = valid;
            assert_eq!(
                cfg.clone().validate(),
                Ok(()),
                "sensores {valid} s deveria ser válido"
            );
        }
        for invalid in [0, 1, 3, 4, 6, 9, 11, 60] {
            cfg.refresh.sensors_secs = invalid;
            assert_eq!(
                cfg.clone().validate(),
                Err(ConfigError::InvalidSensorsInterval(invalid))
            );
        }

        let mut cfg = Config::default();
        for valid in [15, 30, 60] {
            cfg.refresh.weather_mins = valid;
            assert_eq!(
                cfg.clone().validate(),
                Ok(()),
                "clima {valid} min deveria ser válido"
            );
        }
        for invalid in [0, 5, 14, 16, 29, 31, 59, 61, 120] {
            cfg.refresh.weather_mins = invalid;
            assert_eq!(
                cfg.clone().validate(),
                Err(ConfigError::InvalidWeatherInterval(invalid))
            );
        }
    }

    #[test]
    fn validate_rejects_duplicate_or_missing_indicators_in_order() {
        let mut cfg = Config::default();
        cfg.indicators.order = vec![
            IndicatorKind::Gpu,
            IndicatorKind::Gpu,
            IndicatorKind::Weather,
        ];
        assert_eq!(
            cfg.clone().validate(),
            Err(ConfigError::InvalidIndicatorOrder)
        );

        cfg.indicators.order = vec![IndicatorKind::Gpu, IndicatorKind::Cpu];
        assert_eq!(
            cfg.clone().validate(),
            Err(ConfigError::InvalidIndicatorOrder)
        );

        cfg.indicators.order = vec![
            IndicatorKind::Weather,
            IndicatorKind::Cpu,
            IndicatorKind::Gpu,
        ];
        assert_eq!(
            cfg.clone().validate(),
            Ok(()),
            "qualquer permutação completa é válida"
        );

        cfg.indicators.order = vec![
            IndicatorKind::Gpu,
            IndicatorKind::Cpu,
            IndicatorKind::Weather,
            IndicatorKind::Cpu,
        ];
        assert_eq!(
            cfg.clone().validate(),
            Err(ConfigError::InvalidIndicatorOrder)
        );

        cfg.indicators.order = vec![];
        assert_eq!(cfg.validate(), Err(ConfigError::InvalidIndicatorOrder));
    }

    #[test]
    fn validate_accepts_ip_and_unset_locations_and_checks_manual_place() {
        let mut cfg = Config::default();
        cfg.weather.location = LocationSetting::Unset;
        assert_eq!(cfg.clone().validate(), Ok(()));
        cfg.weather.location = LocationSetting::Ip;
        assert_eq!(cfg.clone().validate(), Ok(()));

        cfg.weather.location = LocationSetting::Manual {
            place: manual_place(),
        };
        assert_eq!(cfg.clone().validate(), Ok(()));

        let mut empty_name = manual_place();
        empty_name.name = "   ".to_string();
        cfg.weather.location = LocationSetting::Manual { place: empty_name };
        assert_eq!(cfg.clone().validate(), Err(ConfigError::InvalidPlaceName));

        for (lat, lon) in [
            (90.1, 0.0),
            (-90.1, 0.0),
            (0.0, 180.1),
            (0.0, -180.1),
            (f64::NAN, 0.0),
            (0.0, f64::INFINITY),
        ] {
            let mut place = manual_place();
            place.latitude = lat;
            place.longitude = lon;
            cfg.weather.location = LocationSetting::Manual { place };
            assert_eq!(
                cfg.clone().validate(),
                Err(ConfigError::InvalidPlaceCoordinates),
                "lat={lat} lon={lon} deveria ser rejeitado"
            );
        }

        // Limites exatos são aceitos.
        for (lat, lon) in [(90.0, 180.0), (-90.0, -180.0), (0.0, 0.0)] {
            let mut place = manual_place();
            place.latitude = lat;
            place.longitude = lon;
            cfg.weather.location = LocationSetting::Manual { place };
            assert_eq!(
                cfg.clone().validate(),
                Ok(()),
                "lat={lat} lon={lon} deveria ser aceito"
            );
        }
    }

    #[test]
    fn validate_rejects_future_schema_version() {
        let mut cfg = Config {
            schema_version: 99,
            ..Config::default()
        };
        assert_eq!(
            cfg.validate(),
            Err(ConfigError::FutureVersion {
                found: 99,
                supported: CURRENT_SCHEMA
            })
        );
    }

    #[test]
    fn config_enums_serialize_as_snake_case() {
        assert_eq!(serde_json::to_string(&Theme::Light).unwrap(), "\"light\"");
        assert_eq!(serde_json::to_string(&Theme::Dark).unwrap(), "\"dark\"");
        assert_eq!(serde_json::to_string(&Theme::System).unwrap(), "\"system\"");
        assert_eq!(
            serde_json::to_string(&TrayMode::TaskbarPreferred).unwrap(),
            "\"taskbar_preferred\""
        );
        assert_eq!(
            serde_json::to_string(&TrayMode::TrayOnly).unwrap(),
            "\"tray_only\""
        );
        assert_eq!(
            serde_json::to_string(&FallbackIconMode::Numeric).unwrap(),
            "\"numeric\""
        );
        assert_eq!(
            serde_json::to_string(&FallbackIconMode::Single).unwrap(),
            "\"single\""
        );
        assert_eq!(
            serde_json::to_string(&RefreshKind::Sensors).unwrap(),
            "\"sensors\""
        );
        assert_eq!(
            serde_json::to_string(&RefreshKind::Weather).unwrap(),
            "\"weather\""
        );
        assert_eq!(
            serde_json::to_string(&PlaceSource::IpWhoIs).unwrap(),
            "\"ip_who_is\""
        );
        assert_eq!(
            serde_json::to_string(&PlaceSource::IpData).unwrap(),
            "\"ip_data\""
        );
        assert_eq!(
            serde_json::to_string(&PlaceSource::FreeIpApi).unwrap(),
            "\"free_ip_api\""
        );
        assert_eq!(
            serde_json::to_string(&PlaceSource::Manual).unwrap(),
            "\"manual\""
        );
    }

    #[test]
    fn config_roundtrips_through_json() {
        let mut cfg = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        cfg.refresh.sensors_secs = 10;
        cfg.refresh.weather_mins = 60;
        cfg.indicators.order = vec![
            IndicatorKind::Weather,
            IndicatorKind::Cpu,
            IndicatorKind::Gpu,
        ];
        cfg.indicators.set_visible(IndicatorKind::Cpu, false);
        cfg.weather.location = LocationSetting::Manual {
            place: manual_place(),
        };
        cfg.tray.mode = TrayMode::TrayOnly;
        cfg.tray.fallback_icon_mode = FallbackIconMode::Single;
        cfg.startup.with_windows = true;

        let json = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cfg);

        let ip_json = serde_json::to_string(&LocationSetting::Ip).unwrap();
        assert_eq!(
            serde_json::from_str::<LocationSetting>(&ip_json).unwrap(),
            LocationSetting::Ip
        );
        let unset_json = serde_json::to_string(&LocationSetting::Unset).unwrap();
        assert_eq!(
            serde_json::from_str::<LocationSetting>(&unset_json).unwrap(),
            LocationSetting::Unset
        );
    }

    #[test]
    fn missing_fields_take_defaults_and_unknown_fields_are_ignored() {
        let json = r#"{"theme":"dark","campo_desconhecido":123,"refresh":{"sensors_secs":2}}"#;
        let cfg: Config = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.schema_version, CURRENT_SCHEMA);
        assert_eq!(cfg.theme, Theme::Dark);
        assert_eq!(cfg.refresh.sensors_secs, 2);
        assert_eq!(cfg.refresh.weather_mins, 30);
        assert_eq!(cfg.tray.mode, TrayMode::TaskbarPreferred);
        assert_eq!(cfg.weather.location, LocationSetting::Unset);
        assert_eq!(cfg.language, Language::English);
        assert_eq!(cfg.icons, IconConfig::default());
    }

    #[test]
    fn language_serializes_and_old_config_defaults_to_english() {
        assert_eq!(
            serde_json::to_string(&Language::PortugueseBrazil).unwrap(),
            "\"pt_br\""
        );
        let cfg = Config {
            language: Language::PortugueseBrazil,
            ..Config::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("\"language\":\"pt_br\""), "{json}");
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.language, Language::PortugueseBrazil);
        let old: Config = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(old.language, Language::English);
    }

    #[test]
    fn icon_config_defaults_and_maps_every_choice() {
        let defaults = Config::default().icons;
        assert_eq!(defaults.gpu, GpuIconChoice::Card);
        assert_eq!(defaults.cpu, CpuIconChoice::Processor);
        assert_eq!(defaults.weather, WeatherIconChoice::Standard);

        let weather = WeatherIcon::Rain;
        let gpu_cases = [
            (GpuIconChoice::Card, IconKind::Gpu),
            (GpuIconChoice::Fan, IconKind::GpuFan),
            (GpuIconChoice::Thermometer, IconKind::Thermometer),
            (GpuIconChoice::None, IconKind::None),
        ];
        for (choice, expected) in gpu_cases {
            let icons = IconConfig {
                gpu: choice,
                ..defaults
            };
            assert_eq!(
                icons.indicator_icon(IndicatorKind::Gpu, weather),
                expected,
                "GPU {choice:?}"
            );
        }

        let cpu_cases = [
            (CpuIconChoice::Processor, IconKind::Cpu),
            (CpuIconChoice::Circuit, IconKind::CpuCircuit),
            (CpuIconChoice::Thermometer, IconKind::Thermometer),
            (CpuIconChoice::None, IconKind::None),
        ];
        for (choice, expected) in cpu_cases {
            let icons = IconConfig {
                cpu: choice,
                ..defaults
            };
            assert_eq!(
                icons.indicator_icon(IndicatorKind::Cpu, weather),
                expected,
                "CPU {choice:?}"
            );
        }

        let icons = IconConfig {
            weather: WeatherIconChoice::Standard,
            ..defaults
        };
        assert_eq!(
            icons.indicator_icon(IndicatorKind::Weather, weather),
            IconKind::Weather(weather)
        );
        let icons = IconConfig {
            weather: WeatherIconChoice::None,
            ..defaults
        };
        assert_eq!(
            icons.indicator_icon(IndicatorKind::Weather, weather),
            IconKind::None
        );
    }

    #[test]
    fn icon_choices_roundtrip_and_old_config_keeps_defaults() {
        let mut cfg = Config::default();
        cfg.icons.gpu = GpuIconChoice::Fan;
        cfg.icons.cpu = CpuIconChoice::Circuit;
        cfg.icons.weather = WeatherIconChoice::None;

        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("\"gpu\":\"fan\""), "{json}");
        assert!(json.contains("\"cpu\":\"circuit\""), "{json}");
        assert!(json.contains("\"weather\":\"none\""), "{json}");
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.icons, cfg.icons);

        assert_eq!(
            serde_json::to_string(&GpuIconChoice::None).unwrap(),
            "\"none\""
        );
        assert_eq!(
            serde_json::to_string(&WeatherIconChoice::Standard).unwrap(),
            "\"standard\""
        );

        let old: Config = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(
            old.icons,
            IconConfig {
                gpu: GpuIconChoice::Card,
                cpu: CpuIconChoice::Processor,
                weather: WeatherIconChoice::Standard,
            }
        );
    }

    #[test]
    fn monitor_and_positions_default_to_primary_and_empty() {
        let tray = Config::default().tray;
        assert_eq!(tray.monitor, MonitorChoice::Primary);
        assert!(tray.positions.is_empty());
    }

    #[test]
    fn monitor_choice_serializes_primary_and_specific() {
        use serde_json::json;

        assert_eq!(
            serde_json::to_value(MonitorChoice::Primary).unwrap(),
            json!("primary")
        );
        assert_eq!(
            serde_json::to_value(MonitorChoice::Specific {
                device: "\\\\.\\DISPLAY2".to_string(),
            })
            .unwrap(),
            json!({"type": "specific", "device": "\\\\.\\DISPLAY2"})
        );
        for choice in [
            MonitorChoice::Primary,
            MonitorChoice::Specific {
                device: "\\\\.\\DISPLAY2".to_string(),
            },
        ] {
            let json = serde_json::to_string(&choice).unwrap();
            assert_eq!(
                serde_json::from_str::<MonitorChoice>(&json).unwrap(),
                choice
            );
        }
    }

    #[test]
    fn tray_monitor_and_positions_roundtrip_and_old_config_keeps_defaults() {
        let json = r#"{"theme":"dark","tray":{"monitor":{"type":"specific","device":"\\\\.\\DISPLAY2"},"positions":{"\\\\.\\DISPLAY2":240}}}"#;
        let cfg: Config = serde_json::from_str(json).unwrap();
        assert_eq!(
            cfg.tray.monitor,
            MonitorChoice::Specific {
                device: "\\\\.\\DISPLAY2".to_string(),
            }
        );
        assert_eq!(cfg.tray.positions.get("\\\\.\\DISPLAY2"), Some(&240));
        let encoded = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&encoded).unwrap();
        assert_eq!(back, cfg);

        let old: Config = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(old.tray.monitor, MonitorChoice::Primary);
        assert!(old.tray.positions.is_empty());
    }

    #[test]
    fn validate_accepts_valid_monitor_and_positions() {
        let mut cfg = Config::default();
        cfg.tray.monitor = MonitorChoice::Specific {
            device: "\\\\.\\DISPLAY1".to_string(),
        };
        assert_eq!(cfg.clone().validate(), Ok(()));

        for gap in [0, 240, MAX_POSITION_DIP] {
            cfg.tray
                .positions
                .insert("\\\\.\\DISPLAY1".to_string(), gap);
            assert_eq!(cfg.clone().validate(), Ok(()), "gap {gap} deveria valer");
        }

        cfg.tray.monitor = MonitorChoice::Specific {
            device: "x".repeat(MAX_MONITOR_DEVICE_LEN),
        };
        cfg.tray.positions.clear();
        assert_eq!(cfg.clone().validate(), Ok(()));
    }

    #[test]
    fn validate_rejects_invalid_monitor_choices() {
        let invalid = [
            String::new(),
            "   ".to_string(),
            "\\\\.\\DISPLAY\u{0007}1".to_string(),
            "x".repeat(MAX_MONITOR_DEVICE_LEN + 1),
            "\\\\.\\DISPLAY1 ".to_string(),
            " \\\\.\\DISPLAY1".to_string(),
        ];
        for device in invalid {
            let mut cfg = Config::default();
            cfg.tray.monitor = MonitorChoice::Specific {
                device: device.clone(),
            };
            assert_eq!(
                cfg.validate(),
                Err(ConfigError::InvalidMonitor),
                "device {device:?}"
            );
        }
    }

    #[test]
    fn validate_rejects_invalid_tray_positions() {
        let mut cfg = Config::default();
        for gap in [-1, MAX_POSITION_DIP + 1, i32::MIN, i32::MAX] {
            cfg.tray
                .positions
                .insert("\\\\.\\DISPLAY1".to_string(), gap);
            assert_eq!(
                cfg.clone().validate(),
                Err(ConfigError::InvalidTrayPosition),
                "gap {gap}"
            );
        }

        for key in [
            String::new(),
            "   ".to_string(),
            "\\\\.\\DISPLAY\u{0007}1".to_string(),
            "x".repeat(MAX_MONITOR_DEVICE_LEN + 1),
        ] {
            let mut cfg = Config::default();
            cfg.tray.positions.insert(key.clone(), 0);
            assert_eq!(
                cfg.clone().validate(),
                Err(ConfigError::InvalidTrayPosition),
                "key {key:?}"
            );
        }
    }

    #[test]
    fn resolve_monitor_device_picks_choice_and_falls_back_to_primary() {
        let monitors = [
            monitor_info("\\\\.\\DISPLAY1", true),
            monitor_info("\\\\.\\DISPLAY2", false),
        ];
        assert_eq!(
            resolve_monitor_device(&MonitorChoice::Primary, &monitors),
            Some("\\\\.\\DISPLAY1".to_string())
        );
        assert_eq!(
            resolve_monitor_device(
                &MonitorChoice::Specific {
                    device: "\\\\.\\DISPLAY2".to_string(),
                },
                &monitors,
            ),
            Some("\\\\.\\DISPLAY2".to_string())
        );
        assert_eq!(
            resolve_monitor_device(
                &MonitorChoice::Specific {
                    device: "\\\\.\\DISPLAY9".to_string(),
                },
                &monitors,
            ),
            Some("\\\\.\\DISPLAY1".to_string())
        );
        assert_eq!(resolve_monitor_device(&MonitorChoice::Primary, &[]), None);
        assert_eq!(
            resolve_monitor_device(
                &MonitorChoice::Specific {
                    device: "\\\\.\\DISPLAY9".to_string(),
                },
                &[],
            ),
            None
        );
    }

    #[test]
    fn place_validate_reports_name_and_coordinates() {
        assert_eq!(manual_place().validate(), Ok(()));
        let mut place = manual_place();
        place.name = String::new();
        assert_eq!(place.validate(), Err(ConfigError::InvalidPlaceName));
        let mut place = manual_place();
        place.longitude = f64::NAN;
        assert_eq!(place.validate(), Err(ConfigError::InvalidPlaceCoordinates));
    }
}
