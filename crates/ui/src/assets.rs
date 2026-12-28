//! Ícones SVG próprios embutidos no executável (sem dependência nova).

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};
use monitor_core::domain::{IconKind, WeatherIcon};

/// Ícones próprios do painel (16×16, `currentColor`, licença MIT).
pub const ICON_NAMES: [&str; 23] = [
    "gpu",
    "gpu-fan",
    "cpu",
    "cpu-circuit",
    "thermometer",
    "clear-day",
    "clear-night",
    "partly-cloudy-day",
    "partly-cloudy-night",
    "cloudy",
    "fog",
    "drizzle",
    "rain",
    "freezing-rain",
    "snow",
    "thunderstorm",
    "thunderstorm-hail",
    "unknown",
    "close",
    "chevron-up",
    "chevron-down",
    "check",
    "search",
];

macro_rules! icon_table {
    ($($name:literal => $file:literal),+ $(,)?) => {
        pub fn icon_bytes(file: &str) -> Option<&'static [u8]> {
            match file {
                $($name => Some(include_bytes!(concat!("../assets/icons/", $file)).as_slice()),)+
                _ => None,
            }
        }
    };
}

icon_table! {
    "gpu.svg" => "gpu.svg",
    "gpu-fan.svg" => "gpu-fan.svg",
    "cpu.svg" => "cpu.svg",
    "cpu-circuit.svg" => "cpu-circuit.svg",
    "thermometer.svg" => "thermometer.svg",
    "clear-day.svg" => "clear-day.svg",
    "clear-night.svg" => "clear-night.svg",
    "partly-cloudy-day.svg" => "partly-cloudy-day.svg",
    "partly-cloudy-night.svg" => "partly-cloudy-night.svg",
    "cloudy.svg" => "cloudy.svg",
    "fog.svg" => "fog.svg",
    "drizzle.svg" => "drizzle.svg",
    "rain.svg" => "rain.svg",
    "freezing-rain.svg" => "freezing-rain.svg",
    "snow.svg" => "snow.svg",
    "thunderstorm.svg" => "thunderstorm.svg",
    "thunderstorm-hail.svg" => "thunderstorm-hail.svg",
    "unknown.svg" => "unknown.svg",
    "close.svg" => "close.svg",
    "chevron-up.svg" => "chevron-up.svg",
    "chevron-down.svg" => "chevron-down.svg",
    "check.svg" => "check.svg",
    "search.svg" => "search.svg",
}

/// Fonte de assets do GPUI para `svg().path(...)`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let file = path.strip_prefix("icons/").unwrap_or(path);
        Ok(icon_bytes(file).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        if path == "icons" || path == "icons/" {
            Ok(ICON_NAMES
                .iter()
                .map(|name| SharedString::from(format!("{name}.svg")))
                .collect())
        } else {
            Ok(Vec::new())
        }
    }
}

/// Caminho de asset de um ícone de clima.
pub fn weather_icon_path(icon: WeatherIcon) -> &'static str {
    match icon {
        WeatherIcon::ClearDay => "icons/clear-day.svg",
        WeatherIcon::ClearNight => "icons/clear-night.svg",
        WeatherIcon::PartlyCloudyDay => "icons/partly-cloudy-day.svg",
        WeatherIcon::PartlyCloudyNight => "icons/partly-cloudy-night.svg",
        WeatherIcon::Cloudy => "icons/cloudy.svg",
        WeatherIcon::Fog => "icons/fog.svg",
        WeatherIcon::Drizzle => "icons/drizzle.svg",
        WeatherIcon::Rain => "icons/rain.svg",
        WeatherIcon::FreezingRain => "icons/freezing-rain.svg",
        WeatherIcon::Snow => "icons/snow.svg",
        WeatherIcon::Thunderstorm => "icons/thunderstorm.svg",
        WeatherIcon::ThunderstormHail => "icons/thunderstorm-hail.svg",
        WeatherIcon::Unknown => "icons/unknown.svg",
    }
}

/// Caminho de asset de um ícone de indicador; `None` quando não há ícone.
pub fn icon_kind_path(icon: IconKind) -> Option<&'static str> {
    match icon {
        IconKind::Gpu => Some("icons/gpu.svg"),
        IconKind::GpuFan => Some("icons/gpu-fan.svg"),
        IconKind::Cpu => Some("icons/cpu.svg"),
        IconKind::CpuCircuit => Some("icons/cpu-circuit.svg"),
        IconKind::Thermometer => Some("icons/thermometer.svg"),
        IconKind::Weather(weather) => Some(weather_icon_path(weather)),
        IconKind::None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeds_every_icon_as_svg() {
        for name in ICON_NAMES {
            let path = format!("icons/{name}.svg");
            let bytes = Assets.load(&path).unwrap().expect("ícone embutido");
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.contains("viewBox=\"0 0 16 16\""), "{path}");
            assert!(text.contains("currentColor"), "{path}");
        }
        assert!(Assets.load("icons/missing.svg").unwrap().is_none());
        assert_eq!(Assets.list("icons").unwrap().len(), ICON_NAMES.len());
        assert_eq!(ICON_NAMES.len(), 23);
    }

    #[test]
    fn icon_paths_cover_alternate_glyphs_and_none() {
        assert_eq!(icon_kind_path(IconKind::None), None);
        assert_eq!(icon_kind_path(IconKind::Gpu), Some("icons/gpu.svg"));
        assert_eq!(icon_kind_path(IconKind::GpuFan), Some("icons/gpu-fan.svg"));
        assert_eq!(icon_kind_path(IconKind::Cpu), Some("icons/cpu.svg"));
        assert_eq!(
            icon_kind_path(IconKind::CpuCircuit),
            Some("icons/cpu-circuit.svg")
        );
        assert_eq!(
            icon_kind_path(IconKind::Thermometer),
            Some("icons/thermometer.svg")
        );
        assert_eq!(
            icon_kind_path(IconKind::Weather(
                monitor_core::domain::WeatherIcon::ClearDay
            )),
            Some("icons/clear-day.svg")
        );
    }
}
