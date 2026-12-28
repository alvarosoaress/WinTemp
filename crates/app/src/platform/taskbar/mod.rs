//! Integração com a barra de tarefas: geometria pura da faixa, probe UIA, janela da
//! faixa (Direct2D em camada) e thread da barra.

pub mod host;
pub mod placement;
pub mod probe;
pub mod strip;

pub use crate::render::strip_view::StripModel;
pub use host::TaskbarHandle;

use std::collections::BTreeMap;

use monitor_core::config::{MonitorChoice, TrayConfig};
use monitor_core::domain::{IndicatorKind, PlacementMode};

/// Monitor escolhido e distâncias salvas por dispositivo (em DIP).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskbarPlacement {
    pub monitor: MonitorChoice,
    pub positions: BTreeMap<String, i32>,
}

impl From<&TrayConfig> for TaskbarPlacement {
    fn from(tray: &TrayConfig) -> Self {
        Self {
            monitor: tray.monitor.clone(),
            positions: tray.positions.clone(),
        }
    }
}

/// Eventos da faixa para o coordenador (backend).
///
/// `PlacementChanged` só é emitido quando o modo estabilizado muda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskbarEvent {
    PlacementChanged(PlacementMode),
    SegmentClicked(IndicatorKind),
    OpenSettingsRequested,
    RefreshRequested,
    QuitRequested,
    HoverChanged(Option<IndicatorKind>),
    /// A faixa foi solta após arrasto no monitor indicado; distância em DIP até a bandeja.
    PositionChanged {
        monitor: String,
        gap_dip: i32,
    },
    /// O usuário pediu "Redefinir posição" no menu de contexto.
    ResetPositionRequested,
    /// O sistema retomou de suspensão; o coordenador agenda a atualização coordenada.
    Resumed,
    /// O conjunto de monitores/área de trabalho mudou; o coordenador republica o snapshot.
    DisplayChanged,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taskbar_placement_from_tray_config_copies_monitor_and_positions() {
        let tray = TrayConfig {
            monitor: MonitorChoice::Specific {
                device: "\\\\.\\DISPLAY2".to_owned(),
            },
            positions: BTreeMap::from([("\\\\.\\DISPLAY2".to_owned(), 120)]),
            ..TrayConfig::default()
        };
        let placement = TaskbarPlacement::from(&tray);
        assert_eq!(placement.monitor, tray.monitor);
        assert_eq!(placement.positions, tray.positions);
    }

    #[test]
    fn taskbar_placement_default_is_primary_with_empty_positions() {
        let placement = TaskbarPlacement::default();
        assert_eq!(placement.monitor, MonitorChoice::Primary);
        assert!(placement.positions.is_empty());
    }
}
