//! Renderização da faixa da barra de tarefas: visão pura, ícones vetoriais e Direct2D.

pub mod d2d;
pub mod icons;
pub mod strip_view;
pub mod tray_icon;

pub use d2d::StripRender;
pub use strip_view::{BarTheme, SegmentLayout, StripLayout, StripModel};
