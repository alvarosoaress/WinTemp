//! Toast para “Salvo” e resultados de atualização (`Role::Status`).

use gpui::prelude::*;
use gpui::{Div, FontWeight, Role, Stateful, div, px, svg};

use crate::theme::Palette;
use crate::view_model::{Toast, ToastTone};
use crate::widgets::{FONT_FAMILY, FONT_SIZE_BODY};

/// Toast flutuante; anunciado como `Status`, sem animação obrigatória.
pub fn toast(message: &Toast, palette: &Palette) -> Stateful<Div> {
    let (icon, text_color) = match message.tone {
        ToastTone::Success => ("icons/check.svg", palette.text),
        ToastTone::Info => ("icons/check.svg", palette.text),
    };
    div()
        .id("panel-toast")
        .accessibility_id("panel-toast")
        .role(Role::Status)
        .aria_label(message.message.clone())
        .flex()
        .items_center()
        .gap(px(8.0))
        .px(px(14.0))
        .py(px(9.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .shadow_sm()
        .font_family(FONT_FAMILY)
        .text_size(px(FONT_SIZE_BODY))
        .font_weight(FontWeight::MEDIUM)
        .line_height(px(20.0))
        .text_color(text_color)
        .child(svg().path(icon).size(px(14.0)).text_color(palette.focus))
        .child(message.message.clone())
}
