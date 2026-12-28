//! Aba Painel: prévia, lista de indicadores e intervalos de atualização.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Rgba, Role, Window, div, px, svg};
use monitor_core::config::{
    IconConfig, Language, RefreshKind, SENSOR_INTERVALS_SECS, WEATHER_INTERVALS_MINS,
};
use monitor_core::domain::{IndicatorKind, IndicatorState, ReadingState, WeatherIcon};
use monitor_core::i18n::fill;
use monitor_core::ui_ipc::{AppSnapshot, UiCommand};

use crate::assets::icon_kind_path;
use crate::i18n::t;
use crate::panel_app::PanelApp;
use crate::theme::Palette;
use crate::view_model::{
    ControlKey, ViewModel, preview_empty_text, preview_items, reading_state_text, reading_value_c,
    reading_value_text, weather_row_state, weather_row_value,
};
use crate::views::{card, section_title, temperature_color};
use crate::widgets::FONT_FAMILY;
use crate::widgets::button::{ButtonSize, ButtonVariant, button, icon_button};
use crate::widgets::segmented::{segmented_group, segmented_option};
use crate::widgets::switch::switch;

fn kind_name(kind: IndicatorKind, language: Language) -> &'static str {
    match kind {
        IndicatorKind::Gpu => "GPU",
        IndicatorKind::Cpu => "CPU",
        IndicatorKind::Weather => t(language).weather,
    }
}

fn icon_path_for(
    icons: IconConfig,
    kind: IndicatorKind,
    weather: WeatherIcon,
) -> Option<&'static str> {
    icon_kind_path(icons.indicator_icon(kind, weather))
}

fn indicator_icon_path(snapshot: &AppSnapshot, kind: IndicatorKind) -> Option<&'static str> {
    icon_path_for(snapshot.config.icons, kind, snapshot.weather.icon)
}

fn indicator_value(
    snapshot: &AppSnapshot,
    kind: IndicatorKind,
) -> (String, String, Option<f32>, bool) {
    let language = snapshot.config.language;
    let s = t(language);
    // (valor, estado/descrição, temperatura para cor, disponível)
    match kind {
        IndicatorKind::Gpu => {
            let state = &snapshot.readings.gpu;
            let value = reading_value_text(language, state);
            let detail = match state {
                ReadingState::Ok { .. } => s.gpu_temperature.to_string(),
                other => reading_state_text(language, other),
            };
            let available = matches!(state, ReadingState::Ok { .. } | ReadingState::Stale { .. });
            (value, detail, reading_value_c(state), available)
        }
        IndicatorKind::Cpu => {
            let state = &snapshot.readings.cpu;
            let value = reading_value_text(language, state);
            let detail = match state {
                ReadingState::Ok { .. } => s.cpu_temperature.to_string(),
                other => reading_state_text(language, other),
            };
            let available = matches!(state, ReadingState::Ok { .. } | ReadingState::Stale { .. });
            (value, detail, reading_value_c(state), available)
        }
        IndicatorKind::Weather => {
            let value = weather_row_value(language, &snapshot.weather);
            let detail = weather_row_state(language, &snapshot.weather);
            let available = matches!(
                snapshot.weather.state,
                IndicatorState::Ok | IndicatorState::Stale
            );
            (value, detail, snapshot.weather.temp_c, available)
        }
    }
}

fn preview_color(
    snapshot: &AppSnapshot,
    view: &monitor_core::domain::IndicatorView,
    palette: &Palette,
) -> Rgba {
    if view.state != IndicatorState::Ok {
        return palette.text_secondary;
    }
    let temp = match view.kind {
        IndicatorKind::Gpu => reading_value_c(&snapshot.readings.gpu),
        IndicatorKind::Cpu => reading_value_c(&snapshot.readings.cpu),
        IndicatorKind::Weather => snapshot.weather.temp_c,
    };
    temperature_color(temp, palette)
}

fn preview_a11y(snapshot: &AppSnapshot) -> String {
    let s = t(snapshot.config.language);
    let items = preview_items(snapshot);
    if items.is_empty() {
        return s.panel_preview_a11y_empty.to_string();
    }
    let parts: Vec<String> = items.iter().map(|view| view.detail.clone()).collect();
    fill(s.panel_preview_a11y, &[("items", &parts.join("; "))])
}

fn preview_strip(snapshot: &AppSnapshot, palette: &Palette) -> AnyElement {
    let items = preview_items(snapshot);
    let strip = div()
        .id("preview-strip")
        .role(Role::Group)
        .aria_label(preview_a11y(snapshot))
        .w_full()
        .min_h(px(52.0))
        .px(px(16.0))
        .py(px(10.0))
        .flex()
        .items_center()
        .rounded(px(8.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface);

    if items.is_empty() {
        return strip
            .justify_center()
            .font_family(FONT_FAMILY)
            .text_size(px(13.0))
            .text_color(palette.text_secondary)
            .child(preview_empty_text(snapshot.config.language))
            .into_any_element();
    }

    strip
        .justify_end()
        .gap(px(12.0))
        .children(items.into_iter().map(|view| {
            let color = preview_color(snapshot, view, palette);
            let mut item = div().flex().items_center().gap(px(5.0));
            if let Some(path) = icon_kind_path(view.icon) {
                item = item.child(svg().path(path).size(px(14.0)).text_color(color));
            }
            item.child(
                div()
                    .font_family(FONT_FAMILY)
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(18.0))
                    .text_color(color)
                    .child(view.text.clone()),
            )
        }))
        .into_any_element()
}

fn indicator_rows(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> Vec<AnyElement> {
    let language = snapshot.config.language;
    let s = t(language);
    let order = snapshot.config.indicators.order.clone();
    let last_index = order.len().saturating_sub(1);
    let mut rows = Vec::with_capacity(order.len());

    for (index, kind) in order.iter().copied().enumerate() {
        let visible = snapshot.config.indicators.is_visible(kind);
        let pending_visible = app.view.is_pending(&ControlKey::IndicatorVisible(kind));
        let up_command = UiCommand::MoveIndicator { kind, delta: -1 };
        let down_command = UiCommand::MoveIndicator { kind, delta: 1 };
        let disabled_up = index == 0 || app.view.is_pending(&ControlKey::MoveIndicator(kind, -1));
        let disabled_down =
            index == last_index || app.view.is_pending(&ControlKey::MoveIndicator(kind, 1));

        let (up_id, down_id, switch_id) = match kind {
            IndicatorKind::Gpu => ("move-gpu-up", "move-gpu-down", "switch-gpu"),
            IndicatorKind::Cpu => ("move-cpu-up", "move-cpu-down", "switch-cpu"),
            IndicatorKind::Weather => ("move-weather-up", "move-weather-down", "switch-weather"),
        };
        let up_focus = app.handle(up_id, cx);
        let down_focus = app.handle(down_id, cx);
        let switch_focus = app.handle(switch_id, cx);
        let name = kind_name(kind, language);

        let up_button = icon_button(
            up_id,
            fill(s.move_up, &[("name", name)]),
            "icons/chevron-up.svg",
            palette,
            Some(&up_focus),
            up_focus.is_focused(window),
            disabled_up,
        );
        let up_button = app.wire_command(up_button, disabled_up, up_command, cx);

        let down_button = icon_button(
            down_id,
            fill(s.move_down, &[("name", name)]),
            "icons/chevron-down.svg",
            palette,
            Some(&down_focus),
            down_focus.is_focused(window),
            disabled_down,
        );
        let down_button = app.wire_command(down_button, disabled_down, down_command, cx);

        let toggle_command = UiCommand::SetIndicatorVisible {
            kind,
            visible: !visible,
        };
        let switch_el = switch(
            switch_id,
            fill(s.show_indicator, &[("name", name)]),
            visible,
            palette,
            Some(&switch_focus),
            switch_focus.is_focused(window),
            pending_visible,
        );
        let switch_el = app.wire_command(switch_el, pending_visible, toggle_command, cx);

        let (value, detail, temp, available) = indicator_value(snapshot, kind);
        let value_color = if available {
            temperature_color(temp, palette)
        } else {
            palette.text_secondary
        };
        let row_a11y = fill(
            s.indicator_row_a11y,
            &[
                ("name", name),
                ("value", &value),
                ("detail", &detail),
                (
                    "visibility",
                    if visible {
                        s.visibility_visible
                    } else {
                        s.visibility_hidden
                    },
                ),
            ],
        );

        let mut row = div()
            .id(format!("indicator-row-{name}"))
            .role(Role::Group)
            .aria_label(row_a11y)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .py(px(10.0))
            .when(index < last_index, |el| {
                el.border_b_1().border_color(palette.border)
            });
        if let Some(path) = indicator_icon_path(snapshot, kind) {
            row = row.child(svg().path(path).size(px(18.0)).text_color(if visible {
                palette.text
            } else {
                palette.text_secondary
            }));
        }
        let row = row
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        div()
                            .font_family(FONT_FAMILY)
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(20.0))
                            .text_color(if visible {
                                palette.text
                            } else {
                                palette.text_secondary
                            })
                            .child(kind_name(kind, language)),
                    )
                    .child(
                        div()
                            .font_family(FONT_FAMILY)
                            .text_size(px(12.5))
                            .line_height(px(17.0))
                            .text_color(palette.text_secondary)
                            .truncate()
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .w(px(84.0))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .font_family(FONT_FAMILY)
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(20.0))
                    .text_color(value_color)
                    .whitespace_nowrap()
                    .child(value),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .child(up_button)
                    .child(down_button),
            )
            .child(switch_el);

        rows.push(row.into_any_element());
    }
    rows
}

fn refresh_focus_key(prefix: &'static str, value: u32) -> &'static str {
    match (prefix, value) {
        ("sensors", 2) => "refresh-sensors-2",
        ("sensors", 5) => "refresh-sensors-5",
        ("sensors", 10) => "refresh-sensors-10",
        ("weather", 15) => "refresh-weather-15",
        ("weather", 30) => "refresh-weather-30",
        ("weather", 60) => "refresh-weather-60",
        _ => "refresh-unknown",
    }
}

fn refresh_option_key(prefix: &'static str, value: u32) -> &'static str {
    match (prefix, value) {
        ("sensors", 2) => "sensors-2",
        ("sensors", 5) => "sensors-5",
        ("sensors", 10) => "sensors-10",
        ("weather", 15) => "weather-15",
        ("weather", 30) => "weather-30",
        ("weather", 60) => "weather-60",
        _ => "refresh-unknown",
    }
}

#[allow(clippy::too_many_arguments)]
fn segmented_row(
    app: &mut PanelApp,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
    label: &'static str,
    aria_label: &'static str,
    kind: RefreshKind,
    values: &[u32],
    current: u32,
    key_prefix: &'static str,
    option_labels: &[String],
) -> AnyElement {
    let disabled = app.view.is_pending(&ControlKey::RefreshInterval(kind));
    let handles: Vec<_> = values
        .iter()
        .map(|value| app.handle(refresh_focus_key(key_prefix, *value), cx))
        .collect();
    let commands: Vec<UiCommand> = values
        .iter()
        .map(|value| UiCommand::SetRefresh {
            kind,
            value: *value,
        })
        .collect();

    let mut options = Vec::with_capacity(values.len());
    for (index, value) in values.iter().copied().enumerate() {
        let command = commands[index].clone();
        let option = segmented_option(
            refresh_option_key(key_prefix, value),
            option_labels[index].clone(),
            value == current,
            palette,
            Some(&handles[index]),
            handles[index].is_focused(window),
            disabled,
        );
        let option = app.wire_command(option, disabled, command, cx);
        let option = app.wire_arrow_nav(
            option,
            disabled,
            handles.clone(),
            {
                let commands = commands.clone();
                move |this, target, cx| {
                    this.dispatch_command(commands[target].clone(), cx);
                }
            },
            cx,
        );
        options.push(option);
    }

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .flex_wrap()
        .child(
            div()
                .font_family(FONT_FAMILY)
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .line_height(px(20.0))
                .text_color(palette.text)
                .child(label),
        )
        .child(segmented_group(
            format!("seg-{key_prefix}"),
            palette,
            aria_label,
            options,
        ))
        .into_any_element()
}

pub(crate) fn format_countdown(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Estado do botão “Atualizar agora”.
///
/// O botão só fica desabilitado enquanto um pedido de atualização está pendente.
/// O descanso de 5 min vale apenas para a tentativa de clima: os sensores continuam
/// atualizando no clique, e o tempo restante aparece como texto secundário.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RefreshControl {
    pub label: &'static str,
    pub secondary: Option<String>,
    pub enabled: bool,
}

pub(crate) fn refresh_control(view: &ViewModel, now_ms: i64) -> RefreshControl {
    let s = t(view.language);
    let pending = view.is_pending(&ControlKey::RefreshNow);
    let secondary = view
        .refresh_remaining_secs(now_ms)
        .map(|secs| fill(s.weather_cooldown, &[("time", &format_countdown(secs))]));
    RefreshControl {
        label: s.update_now,
        secondary,
        enabled: !pending,
    }
}

pub(crate) fn render(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    let s = t(snapshot.config.language);
    let mut sections: Vec<AnyElement> = Vec::new();

    // Prévia
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title(s.panel_preview_title, palette))
            .child(preview_strip(snapshot, palette))
            .into_any_element(),
    );

    // Indicadores
    let rows = indicator_rows(app, snapshot, window, palette, cx);
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title(s.panel_indicators, palette))
            .child(card(palette).py(px(4.0)).children(rows))
            .into_any_element(),
    );

    // Atualização
    let sensors_row = segmented_row(
        app,
        window,
        palette,
        cx,
        s.sensors,
        s.sensors_interval_aria,
        RefreshKind::Sensors,
        &SENSOR_INTERVALS_SECS,
        snapshot.config.refresh.sensors_secs,
        "sensors",
        &SENSOR_INTERVALS_SECS
            .iter()
            .map(|value| format!("{value} s"))
            .collect::<Vec<_>>(),
    );
    let weather_row = segmented_row(
        app,
        window,
        palette,
        cx,
        s.weather,
        s.weather_interval_aria,
        RefreshKind::Weather,
        &WEATHER_INTERVALS_MINS,
        snapshot.config.refresh.weather_mins,
        "weather",
        &WEATHER_INTERVALS_MINS
            .iter()
            .map(|value| format!("{value} min"))
            .collect::<Vec<_>>(),
    );

    let now_ms = app.now_ms();
    let control = refresh_control(&app.view, now_ms);
    let refresh_disabled = !control.enabled;
    let refresh_focus = app.handle("refresh-now", cx);
    let refresh_button = button(
        "refresh-now",
        control.label,
        control.label,
        ButtonVariant::Primary,
        ButtonSize::Large,
        palette,
        Some(&refresh_focus),
        refresh_focus.is_focused(window),
        refresh_disabled,
    );
    let refresh_button = app.wire_command(
        refresh_button,
        refresh_disabled,
        UiCommand::RefreshNow { kind: None },
        cx,
    );
    let mut refresh_row = div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(12.0));
    if let Some(secondary) = control.secondary {
        refresh_row = refresh_row.child(
            div()
                .font_family(FONT_FAMILY)
                .text_size(px(12.5))
                .line_height(px(18.0))
                .text_color(palette.text_secondary)
                .child(secondary),
        );
    }
    refresh_row = refresh_row.child(refresh_button);

    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title(s.panel_refresh, palette))
            .child(
                card(palette)
                    .gap(px(12.0))
                    .child(sensors_row)
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(weather_row)
                    .child(refresh_row),
            )
            .into_any_element(),
    );

    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(20.0))
        .children(sections)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view_model::ToastTone;
    use monitor_core::config::{CpuIconChoice, GpuIconChoice, WeatherIconChoice};
    use monitor_core::ui_ipc::UiValue;

    #[test]
    fn panel_icon_path_follows_config_and_weather_condition() {
        let mut icons = IconConfig::default();
        assert_eq!(
            icon_path_for(icons, IndicatorKind::Gpu, WeatherIcon::ClearDay),
            Some("icons/gpu.svg")
        );
        assert_eq!(
            icon_path_for(icons, IndicatorKind::Cpu, WeatherIcon::ClearDay),
            Some("icons/cpu.svg")
        );
        assert_eq!(
            icon_path_for(icons, IndicatorKind::Weather, WeatherIcon::Rain),
            Some("icons/rain.svg")
        );

        icons.gpu = GpuIconChoice::Fan;
        icons.cpu = CpuIconChoice::Circuit;
        assert_eq!(
            icon_path_for(icons, IndicatorKind::Gpu, WeatherIcon::ClearDay),
            Some("icons/gpu-fan.svg")
        );
        assert_eq!(
            icon_path_for(icons, IndicatorKind::Cpu, WeatherIcon::ClearDay),
            Some("icons/cpu-circuit.svg")
        );

        icons.gpu = GpuIconChoice::None;
        icons.cpu = CpuIconChoice::None;
        icons.weather = WeatherIconChoice::None;
        assert_eq!(
            icon_path_for(icons, IndicatorKind::Gpu, WeatherIcon::ClearDay),
            None
        );
        assert_eq!(
            icon_path_for(icons, IndicatorKind::Cpu, WeatherIcon::ClearDay),
            None
        );
        assert_eq!(
            icon_path_for(icons, IndicatorKind::Weather, WeatherIcon::ClearDay),
            None
        );
    }

    #[test]
    fn refresh_control_during_weather_cooldown_stays_enabled_and_shows_secondary_text() {
        let t = 1_000_000;
        let mut view = ViewModel::new(None, t);
        view.note_command_sent(1, UiCommand::RefreshNow { kind: None }, t);
        view.note_command_result(
            1,
            Ok(UiValue::Refreshed {
                sensors_updated: true,
                weather_updated: true,
                weather_retry_after_secs: None,
            }),
            t,
        );
        // Descanso de 5 min ativo: botão continua habilitado com rótulo fixo e
        // contagem apenas como texto secundário.
        let control = refresh_control(&view, t);
        assert_eq!(control.label, "Refresh now");
        assert!(control.enabled);
        assert_eq!(
            control.secondary.as_deref(),
            Some("Weather cooling down · 5:00")
        );
        let later = refresh_control(&view, t + 4_000);
        assert_eq!(
            later.secondary.as_deref(),
            Some("Weather cooling down · 4:56")
        );
        assert!(later.enabled);

        // Clique durante o descanso: não há bloqueio por pendência; o comando é
        // aceito, os sensores atualizam e o clima continua em descanso.
        assert!(!view.is_pending(&ControlKey::RefreshNow));
        let click_time = t + 10_000;
        view.note_command_sent(2, UiCommand::RefreshNow { kind: None }, click_time);
        let pending = refresh_control(&view, click_time);
        assert!(!pending.enabled, "só fica desabilitado enquanto pendente");
        view.note_command_result(
            2,
            Ok(UiValue::Refreshed {
                sensors_updated: true,
                weather_updated: false,
                weather_retry_after_secs: Some(290),
            }),
            click_time,
        );
        assert_eq!(
            view.toast()
                .map(|toast| (toast.tone, toast.message.as_str())),
            Some((ToastTone::Info, "Sensors updated; weather cooling down"))
        );
        let after_click = refresh_control(&view, click_time);
        assert!(after_click.enabled);
        assert_eq!(
            after_click.secondary.as_deref(),
            Some("Weather cooling down · 4:50")
        );
        // O botão volta a "Refresh now" e some o texto secundário quando o
        // descanso termina.
        let ended = refresh_control(&view, click_time + 290_000);
        assert_eq!(ended.label, "Refresh now");
        assert_eq!(ended.secondary, None);
        assert!(ended.enabled);
    }
}
