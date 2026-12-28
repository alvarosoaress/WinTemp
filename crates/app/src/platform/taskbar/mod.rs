//! Integração com a barra de tarefas: geometria pura da faixa, probe UIA, janela da
//! faixa (Direct2D em camada) e thread da barra.

pub mod host;
pub mod placement;
pub mod probe;
pub mod strip;

pub use crate::render::strip_view::StripModel;
pub use host::TaskbarHandle;

use monitor_core::domain::{IndicatorKind, PlacementMode};

/// Eventos da faixa para o coordenador (backend).
///
/// `PlacementChanged` só é emitido quando o modo estabilizado muda.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarEvent {
    PlacementChanged(PlacementMode),
    SegmentClicked(IndicatorKind),
    OpenSettingsRequested,
    RefreshRequested,
    QuitRequested,
    HoverChanged(Option<IndicatorKind>),
    /// O sistema retomou de suspensão; o coordenador agenda a atualização coordenada.
    Resumed,
}
