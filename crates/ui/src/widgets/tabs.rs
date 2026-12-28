//! Abas Painel / Clima / Sistema com IDs estáveis (`Role::Tab`).

use gpui::prelude::*;
use gpui::{CursorStyle, Div, FocusHandle, FontWeight, Role, Stateful, div, px};
use monitor_core::config::Language;
use monitor_core::ui_ipc::PanelTab;

use crate::i18n::t;
use crate::theme::Palette;
use crate::widgets::{FONT_FAMILY, FONT_SIZE_BODY};

/// ID estável (elemento e AccessKit) das abas.
pub fn tab_dom_id(tab: PanelTab) -> &'static str {
    match tab {
        PanelTab::Panel => "tab-panel",
        PanelTab::Climate => "tab-climate",
        PanelTab::System => "tab-system",
    }
}

pub fn tab_label(tab: PanelTab, language: Language) -> &'static str {
    let s = t(language);
    match tab {
        PanelTab::Panel => s.tab_panel,
        PanelTab::Climate => s.tab_climate,
        PanelTab::System => s.tab_system,
    }
}

pub fn tab_button(
    tab: PanelTab,
    language: Language,
    selected: bool,
    palette: &Palette,
    focus: &FocusHandle,
    focused: bool,
) -> Stateful<Div> {
    let id = tab_dom_id(tab);
    let label = tab_label(tab, language);
    let ring = if focused {
        palette.focus
    } else {
        palette.background.alpha(0.0)
    };
    let hover_bg = palette.background.blend(palette.hover_soft());
    let text = if selected {
        palette.text
    } else {
        palette.text_secondary
    };

    div()
        .id(id)
        .accessibility_id(id)
        .role(Role::Tab)
        .aria_label(label)
        .aria_selected(selected)
        .track_focus(focus)
        .tab_stop(true)
        .relative()
        .h(px(40.0))
        .px(px(14.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .border_2()
        .border_color(ring)
        .text_color(text)
        .font_family(FONT_FAMILY)
        .text_size(px(FONT_SIZE_BODY))
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .line_height(px(20.0))
        .cursor(CursorStyle::PointingHand)
        .hover(move |style| style.bg(hover_bg))
        .child(label)
        .child(
            div()
                .absolute()
                .left(px(8.0))
                .right(px(8.0))
                .bottom(px(0.0))
                .h(px(2.0))
                .rounded_full()
                .bg(if selected {
                    palette.focus
                } else {
                    palette.background.alpha(0.0)
                }),
        )
}
