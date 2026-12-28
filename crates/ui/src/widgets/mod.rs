//! Widgets próprios do painel (sem biblioteca de componentes externa).

pub mod button;
pub mod segmented;
pub mod switch;
pub mod tabs;
pub mod text_input;
pub mod titlebar;
pub mod toast;

use gpui::{FontWeight, KeyDownEvent};

pub const FONT_FAMILY: &str = "Segoe UI";
pub const FONT_SIZE_BODY: f32 = 14.0;
pub const FONT_SIZE_SECONDARY: f32 = 12.5;
pub const FONT_SIZE_SECTION: f32 = 16.0;
pub const FONT_SIZE_PAGE: f32 = 20.0;
pub const FONT_SIZE_TITLEBAR: f32 = 12.5;
pub const FOCUS_RING_WIDTH: f32 = 2.0;
pub const MIN_TARGET: f32 = 32.0;
pub const PRIMARY_TARGET: f32 = 44.0;

pub const SECTION_WEIGHT: FontWeight = FontWeight::SEMIBOLD;
pub const STRONG_WEIGHT: FontWeight = FontWeight::SEMIBOLD;

/// Teclas que acionam botões, interruptores, abas e opções quando focados.
pub fn is_activate_key(event: &KeyDownEvent) -> bool {
    if event.is_held {
        return false;
    }
    let modifiers = &event.keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform {
        return false;
    }
    matches!(event.keystroke.key.as_str(), "enter" | "space" | " ")
}

fn plain_key(event: &KeyDownEvent, key: &str) -> bool {
    if event.is_held {
        return false;
    }
    let modifiers = &event.keystroke.modifiers;
    !modifiers.control
        && !modifiers.alt
        && !modifiers.platform
        && !modifiers.shift
        && event.keystroke.key == key
}

pub fn is_left_key(event: &KeyDownEvent) -> bool {
    plain_key(event, "left")
}

pub fn is_right_key(event: &KeyDownEvent) -> bool {
    plain_key(event, "right")
}
