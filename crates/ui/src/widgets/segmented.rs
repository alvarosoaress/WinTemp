//! Grupo de opções segmentadas (`Role::RadioGroup` + `Role::RadioButton`).

use gpui::prelude::*;
use gpui::{CursorStyle, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, div, px, svg};

use crate::theme::Palette;
use crate::widgets::{FONT_FAMILY, FONT_SIZE_BODY};

/// Container visual do grupo segmentado.
pub fn segmented_group(
    id: impl Into<SharedString>,
    palette: &Palette,
    aria_label: impl Into<SharedString>,
    options: impl IntoIterator<Item = Stateful<Div>>,
) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .accessibility_id(id)
        .role(Role::RadioGroup)
        .aria_label(aria_label.into())
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(2.0))
        .p(px(3.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface_secondary)
        .children(options)
}

/// Uma opção do grupo segmentado. O chamador conecta clique/setas quando `!disabled`.
#[allow(clippy::too_many_arguments)]
pub fn segmented_option(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    palette: &Palette,
    focus: Option<&FocusHandle>,
    focused: bool,
    disabled: bool,
) -> Stateful<Div> {
    segmented_option_with_icon(id, label, None, selected, palette, focus, focused, disabled)
}

/// Opção segmentada com um glifo de prévia opcional antes do rótulo.
#[allow(clippy::too_many_arguments)]
pub fn segmented_icon_option(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    icon_path: Option<&'static str>,
    selected: bool,
    palette: &Palette,
    focus: Option<&FocusHandle>,
    focused: bool,
    disabled: bool,
) -> Stateful<Div> {
    segmented_option_with_icon(
        id, label, icon_path, selected, palette, focus, focused, disabled,
    )
}

#[allow(clippy::too_many_arguments)]
fn segmented_option_with_icon(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    icon_path: Option<&'static str>,
    selected: bool,
    palette: &Palette,
    focus: Option<&FocusHandle>,
    focused: bool,
    disabled: bool,
) -> Stateful<Div> {
    let id = id.into();
    let label = label.into();
    let aria_label = label.clone();
    let ring = if focused && !disabled {
        palette.focus
    } else {
        palette.background.alpha(0.0)
    };
    let bg = if selected {
        palette.surface
    } else {
        palette.background.alpha(0.0)
    };
    let hover_bg = if selected {
        palette.surface
    } else {
        palette.surface_secondary.blend(palette.hover_soft())
    };
    let text = if selected {
        palette.text
    } else {
        palette.text_secondary
    };

    let mut option = div()
        .id(id.clone())
        .accessibility_id(id)
        .role(Role::RadioButton)
        .aria_label(aria_label)
        .aria_selected(selected)
        // No AccessKit/Windows, RadioButton expõe SelectionItem.IsSelected a partir de toggled.
        .aria_toggled(if selected {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .h(px(32.0))
        .px(px(8.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(6.0))
        .border_2()
        .border_color(ring)
        .bg(bg)
        .text_color(text)
        .font_family(FONT_FAMILY)
        .text_size(px(FONT_SIZE_BODY))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .line_height(px(20.0))
        .whitespace_nowrap()
        .child(
            svg()
                .path("icons/check.svg")
                .size(px(12.0))
                .text_color(palette.focus)
                .opacity(if selected { 1.0 } else { 0.0 }),
        )
        .when_some(icon_path, |option, path| {
            option.child(svg().path(path).size(px(14.0)).text_color(text))
        })
        .child(label);

    if let Some(focus) = focus
        && !disabled
    {
        option = option.track_focus(focus).tab_stop(true);
    }
    if disabled {
        option = option.opacity(0.45);
    } else {
        option = option
            .cursor(CursorStyle::PointingHand)
            .hover(move |style| style.bg(hover_bg));
    }
    option
}
