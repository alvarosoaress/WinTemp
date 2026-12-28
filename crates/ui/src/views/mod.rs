//! As três abas do painel e helpers visuais compartilhados.

pub mod climate;
pub mod panel;
pub mod system;

use gpui::prelude::*;
use gpui::{AnyElement, Div, FontWeight, Rgba, Role, SharedString, Stateful, div, px};

use crate::theme::Palette;
use crate::widgets::{FONT_FAMILY, FONT_SIZE_SECONDARY, SECTION_WEIGHT};

/// Título de seção (16 DIP semibold).
pub fn section_title(text: impl Into<SharedString>, palette: &Palette) -> Div {
    div()
        .font_family(FONT_FAMILY)
        .text_size(px(16.0))
        .font_weight(SECTION_WEIGHT)
        .line_height(px(22.0))
        .text_color(palette.text)
        .child(text.into())
}

/// Cartão de superfície (sem cartão dentro de cartão).
pub fn card(palette: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .bg(palette.surface)
        .border_1()
        .border_color(palette.border)
        .rounded(px(8.0))
        .p(px(16.0))
}

/// Texto secundário de 12,5 DIP.
pub fn secondary(text: impl Into<SharedString>, palette: &Palette) -> Div {
    div()
        .font_family(FONT_FAMILY)
        .text_size(px(FONT_SIZE_SECONDARY))
        .font_weight(FontWeight::NORMAL)
        .line_height(px(18.0))
        .text_color(palette.text_secondary)
        .child(text.into())
}

/// Texto de corpo (14 DIP).
pub fn body_text(text: impl Into<SharedString>, palette: &Palette) -> Div {
    div()
        .font_family(FONT_FAMILY)
        .text_size(px(14.0))
        .font_weight(FontWeight::NORMAL)
        .line_height(px(20.0))
        .text_color(palette.text)
        .child(text.into())
}

/// Banner informativo (`Role::Status`).
pub fn info_banner(
    id: &'static str,
    text: impl Into<SharedString>,
    palette: &Palette,
) -> Stateful<Div> {
    let text = text.into();
    let bg = if palette.is_high_contrast {
        palette.background
    } else {
        palette.background.blend(palette.accent.alpha(0.12))
    };
    div()
        .id(id)
        .accessibility_id(id)
        .role(Role::Status)
        .aria_label(text.clone())
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(12.0))
        .py(px(9.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(palette.focus)
        .bg(bg)
        .font_family(FONT_FAMILY)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(palette.text)
        .child(text)
}

/// Banner de erro (`Role::Alert`).
pub fn error_banner(
    id: &'static str,
    text: impl Into<SharedString>,
    palette: &Palette,
) -> Stateful<Div> {
    let text = text.into();
    let bg = if palette.is_high_contrast {
        palette.background
    } else {
        palette.background.blend(palette.danger.alpha(0.10))
    };
    div()
        .id(id)
        .accessibility_id(id)
        .role(Role::Alert)
        .aria_label(text.clone())
        .w_full()
        .flex()
        .items_start()
        .gap(px(8.0))
        .px(px(12.0))
        .py(px(9.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(palette.danger)
        .bg(bg)
        .font_family(FONT_FAMILY)
        .text_size(px(13.0))
        .line_height(px(18.0))
        .text_color(palette.danger)
        .child(text)
}

/// Cor de temperatura conforme faixa (normal / atenção / perigo).
pub fn temperature_color(value_c: Option<f32>, palette: &Palette) -> Rgba {
    match value_c.map(monitor_core::domain::heat_level) {
        Some(monitor_core::domain::HeatLevel::Warm) => palette.attention,
        Some(monitor_core::domain::HeatLevel::Hot) => palette.danger,
        _ => palette.text,
    }
}

/// Empilha elementos heterogêneos em um `Div` vertical.
pub fn column(children: Vec<AnyElement>, palette: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .text_color(palette.text)
        .children(children)
}
