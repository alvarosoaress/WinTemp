//! Interruptor no estilo Windows 11 (`Role::Switch`).

use gpui::prelude::*;
use gpui::{CursorStyle, Div, FocusHandle, Role, SharedString, Stateful, Toggled, div, px};

use crate::theme::Palette;

/// Interruptor com alvo de 48×32 DIP e trilho de 40×22 DIP.
///
/// O chamador conecta clique e Espaço/Enter quando `!disabled`.
#[allow(clippy::too_many_arguments)]
pub fn switch(
    id: impl Into<SharedString>,
    aria_label: impl Into<SharedString>,
    checked: bool,
    palette: &Palette,
    focus: Option<&FocusHandle>,
    focused: bool,
    disabled: bool,
) -> Stateful<Div> {
    let id = id.into();
    let aria_label = aria_label.into();
    let ring = if focused && !disabled {
        palette.focus
    } else {
        palette.background.alpha(0.0)
    };
    let track_bg = if checked {
        palette.accent
    } else {
        palette.surface_secondary
    };
    let track_border = if checked {
        palette.accent
    } else {
        palette.border
    };
    let knob = if checked {
        palette.accent_text
    } else {
        palette.text_secondary
    };

    let track = div()
        .w(px(40.0))
        .h(px(22.0))
        .rounded_full()
        .border_1()
        .border_color(track_border)
        .bg(track_bg)
        .px(px(3.0))
        .flex()
        .items_center()
        .when(checked, |el| el.justify_end())
        .when(!checked, |el| el.justify_start())
        .child(div().w(px(14.0)).h(px(14.0)).rounded_full().bg(knob));

    let mut outer = div()
        .id(id.clone())
        .accessibility_id(id)
        .role(Role::Switch)
        .aria_label(aria_label)
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .w(px(48.0))
        .h(px(32.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_2()
        .border_color(ring)
        .child(track);

    if let Some(focus) = focus
        && !disabled
    {
        outer = outer.track_focus(focus).tab_stop(true);
    }
    if disabled {
        outer = outer.opacity(0.45);
    } else {
        outer = outer.cursor(CursorStyle::PointingHand);
    }
    outer
}
