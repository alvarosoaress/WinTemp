//! Barra de título própria de 40 DIP: arrasto, marca, título e só o botão Fechar.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, CursorStyle, Div, FontWeight, MouseButton, Role, Stateful, Window, WindowControlArea, div,
    px, svg,
};

use monitor_core::config::Language;

use crate::i18n::t;
use crate::theme::Palette;
use crate::widgets::{FONT_FAMILY, FONT_SIZE_TITLEBAR};

pub const TITLEBAR_HEIGHT: f32 = 40.0;

/// Barra de título desenhada pelo painel. O lado esquerdo é a região de arrasto
/// nativa (`WindowControlArea::Drag`); o botão Fechar fica fora dela com hitbox próprio.
pub fn titlebar(
    palette: &Palette,
    language: Language,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let on_close = Rc::new(on_close);
    let close_callback = Rc::clone(&on_close);
    let close_icon = palette.text;
    let close_hover_bg = palette.background.blend(palette.danger_soft());

    div()
        .id("titlebar")
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(TITLEBAR_HEIGHT))
        .flex_none()
        .bg(palette.background)
        .child(
            div()
                .id("titlebar-drag")
                .flex()
                .flex_row()
                .items_center()
                .flex_1()
                .h_full()
                .pl(px(14.0))
                .gap(px(8.0))
                .window_control_area(WindowControlArea::Drag)
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    if event.click_count > 1 {
                        // Duplo clique no título não maximiza: consome o evento.
                        cx.stop_propagation();
                    } else {
                        // No Windows o arrasto nativo vem de WindowControlArea::Drag;
                        // start_window_move cobre plataformas que implementam a chamada.
                        window.start_window_move();
                    }
                })
                .child(app_mark(palette))
                .child(
                    div()
                        .font_family(FONT_FAMILY)
                        .text_size(px(FONT_SIZE_TITLEBAR))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(18.0))
                        .text_color(palette.text)
                        .child("Monitor de Barra"),
                ),
        )
        .child(
            div()
                .id("titlebar-close")
                .accessibility_id("titlebar-close")
                .role(Role::Button)
                .aria_label(t(language).close_aria)
                .window_control_area(WindowControlArea::Close)
                .mr(px(6.0))
                .w(px(44.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .cursor(CursorStyle::PointingHand)
                .hover(move |style| style.bg(close_hover_bg))
                .on_click(move |_, window, cx| {
                    (close_callback)(window, cx);
                })
                .child(
                    svg()
                        .path("icons/close.svg")
                        .size(px(12.0))
                        .text_color(close_icon),
                ),
        )
}

fn app_mark(palette: &Palette) -> Div {
    div()
        .w(px(18.0))
        .h(px(18.0))
        .rounded(px(4.0))
        .bg(palette.accent)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .child(
            div()
                .w(px(10.0))
                .h(px(2.0))
                .rounded_full()
                .bg(palette.accent_text),
        )
        .child(
            div()
                .w(px(7.0))
                .h(px(2.0))
                .rounded_full()
                .bg(palette.accent_text),
        )
        .child(
            div()
                .w(px(4.0))
                .h(px(2.0))
                .rounded_full()
                .bg(palette.accent_text),
        )
}
