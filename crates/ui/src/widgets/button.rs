//! Botões com foco visível: primário, secundário, fantasma e perigo.

use gpui::prelude::*;
use gpui::{
    CursorStyle, Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful, div, px, svg,
};

use crate::theme::Palette;
use crate::widgets::{FONT_FAMILY, FONT_SIZE_BODY};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
    GhostDanger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonSize {
    Small,
    Normal,
    Large,
}

impl ButtonSize {
    pub fn height(self) -> f32 {
        match self {
            Self::Small => 32.0,
            Self::Normal => 36.0,
            Self::Large => 44.0,
        }
    }

    fn font_size(self) -> f32 {
        match self {
            Self::Small => 13.0,
            Self::Normal | Self::Large => FONT_SIZE_BODY,
        }
    }
}

struct ButtonColors {
    bg: Rgba,
    hover_bg: Rgba,
    pressed_bg: Rgba,
    text: Rgba,
    border: Rgba,
}

fn colors(variant: ButtonVariant, focused: bool, palette: &Palette) -> ButtonColors {
    let transparent = palette.background.alpha(0.0);
    let hover_neutral = palette.background.blend(palette.hover_soft());
    match variant {
        ButtonVariant::Primary => {
            if focused {
                ButtonColors {
                    bg: palette.surface,
                    hover_bg: palette.surface.blend(palette.accent.alpha(0.12)),
                    pressed_bg: palette.surface_secondary,
                    text: palette.focus,
                    border: palette.focus,
                }
            } else {
                ButtonColors {
                    bg: palette.accent,
                    hover_bg: palette.accent_hover,
                    pressed_bg: palette.accent_pressed,
                    text: palette.accent_text,
                    border: palette.accent,
                }
            }
        }
        ButtonVariant::Secondary => ButtonColors {
            bg: palette.surface,
            hover_bg: palette.surface.blend(palette.hover_soft()),
            pressed_bg: palette.surface_secondary,
            text: palette.text,
            border: if focused {
                palette.focus
            } else {
                palette.border
            },
        },
        ButtonVariant::Ghost => ButtonColors {
            bg: transparent,
            hover_bg: hover_neutral,
            pressed_bg: palette.surface_secondary,
            text: palette.text,
            border: if focused { palette.focus } else { transparent },
        },
        ButtonVariant::Danger => {
            if focused {
                ButtonColors {
                    bg: palette.surface,
                    hover_bg: palette.surface.blend(palette.danger.alpha(0.10)),
                    pressed_bg: palette.surface_secondary,
                    text: palette.danger,
                    border: palette.focus,
                }
            } else {
                ButtonColors {
                    bg: palette.danger,
                    hover_bg: palette.danger.opacity(0.88),
                    pressed_bg: palette.danger.opacity(0.78),
                    text: palette.danger_text,
                    border: palette.danger,
                }
            }
        }
        ButtonVariant::GhostDanger => ButtonColors {
            bg: transparent,
            hover_bg: palette.background.blend(palette.danger.alpha(0.10)),
            pressed_bg: palette.surface_secondary,
            text: palette.danger,
            border: if focused { palette.focus } else { transparent },
        },
    }
}

/// Botão de texto. O chamador conecta clique/teclado quando `!disabled`.
#[allow(clippy::too_many_arguments)]
pub fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    aria_label: impl Into<SharedString>,
    variant: ButtonVariant,
    size: ButtonSize,
    palette: &Palette,
    focus: Option<&FocusHandle>,
    focused: bool,
    disabled: bool,
) -> Stateful<Div> {
    let colors = colors(variant, focused && !disabled, palette);
    let id = id.into();
    let label = label.into();
    let aria_label = aria_label.into();
    let mut element = div()
        .id(id.clone())
        .accessibility_id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .h(px(size.height()))
        .px(px(if size == ButtonSize::Small {
            10.0
        } else {
            14.0
        }))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .border_2()
        .border_color(colors.border)
        .bg(colors.bg)
        .text_color(colors.text)
        .font_family(FONT_FAMILY)
        .text_size(px(size.font_size()))
        .font_weight(FontWeight::MEDIUM)
        .line_height(px(20.0))
        .whitespace_nowrap()
        .child(label);

    if let Some(focus) = focus
        && !disabled
    {
        element = element.track_focus(focus).tab_stop(true);
    }
    if disabled {
        element = element.opacity(0.45);
    } else {
        let hover_bg = colors.hover_bg;
        let pressed_bg = colors.pressed_bg;
        element = element
            .cursor(CursorStyle::PointingHand)
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg));
    }
    element
}

/// Botão só de ícone (32×32 DIP), usado para setas e ações compactas.
#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    id: impl Into<SharedString>,
    aria_label: impl Into<SharedString>,
    icon_path: &'static str,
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
    let hover_bg = palette.background.blend(palette.hover_soft());
    let pressed_bg = palette.surface_secondary;
    let icon_color = if disabled {
        palette.text_secondary
    } else {
        palette.text
    };
    let mut element = div()
        .id(id.clone())
        .accessibility_id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .w(px(32.0))
        .h(px(32.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .border_2()
        .border_color(ring)
        .bg(palette.background.alpha(0.0))
        .text_color(icon_color)
        .child(svg().path(icon_path).size(px(14.0)).text_color(icon_color));

    if let Some(focus) = focus
        && !disabled
    {
        element = element.track_focus(focus).tab_stop(true);
    }
    if disabled {
        element = element.opacity(0.4);
    } else {
        element = element
            .cursor(CursorStyle::PointingHand)
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg));
    }
    element
}

/// Link de atribuição/ajuda: papel `Link`, foco visível e rótulo acessível.
#[allow(clippy::too_many_arguments)]
pub fn link_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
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
    let hover_bg = palette.background.blend(palette.accent.alpha(0.12));
    let text_color = if disabled {
        palette.text_secondary
    } else {
        palette.focus
    };
    let mut element = div()
        .id(id.clone())
        .accessibility_id(id)
        .role(Role::Link)
        .aria_label(aria_label)
        .min_h(px(32.0))
        .px(px(6.0))
        .py(px(4.0))
        .flex()
        .items_center()
        .rounded(px(6.0))
        .border_2()
        .border_color(ring)
        .text_color(text_color)
        .font_family(FONT_FAMILY)
        .text_size(px(12.5))
        .line_height(px(18.0))
        .child(label);

    if let Some(focus) = focus
        && !disabled
    {
        element = element.track_focus(focus).tab_stop(true);
    }
    if disabled {
        element = element.opacity(0.55);
    } else {
        element = element
            .cursor(CursorStyle::PointingHand)
            .hover(move |style| style.bg(hover_bg));
    }
    element
}
