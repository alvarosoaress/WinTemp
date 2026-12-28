//! Aba Sistema: aparência, início com o Windows, auxiliar de CPU, posição, rodapé.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Role, Window, div, px, relative};
use monitor_core::config::{
    CpuIconChoice, FallbackIconMode, GpuIconChoice, IconConfig, Language, MonitorChoice, Theme,
    TrayMode, WeatherIconChoice,
};
use monitor_core::domain::{MonitorInfo, WeatherIcon, format_temp_full};
use monitor_core::i18n::fill;
use monitor_core::ui_ipc::{AppSnapshot, UiCommand};

use crate::assets::weather_icon_path;
use crate::i18n::t;
use crate::panel_app::PanelApp;
use crate::theme::Palette;
use crate::view_model::{
    Confirmation, ControlKey, HelperAction, helper_copy, is_pawnio_link, pawnio_link,
};
use crate::views::{body_text, card, secondary, section_title, temperature_color};
use crate::widgets::button::{ButtonSize, ButtonVariant, button, link_button};
use crate::widgets::segmented::{segmented_group, segmented_icon_option, segmented_option};
use crate::widgets::switch::switch;
use crate::widgets::{FONT_FAMILY, FONT_SIZE_SECONDARY};

#[allow(clippy::too_many_arguments)]
fn segmented_card_row(
    app: &mut PanelApp,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
    label: &'static str,
    group_label: &'static str,
    options: Vec<(String, String, bool, UiCommand)>, // (id, label, selected, command)
    disabled: bool,
    focus_prefix: &'static str,
) -> AnyElement {
    // Cada opção recebe um FocusHandle estável por chave de dados.
    let handles: Vec<_> = options
        .iter()
        .map(|(id, _, _, _)| app.handle(format!("{focus_prefix}-{id}"), cx))
        .collect();
    let commands: Vec<UiCommand> = options.iter().map(|(_, _, _, cmd)| cmd.clone()).collect();
    let mut elements = Vec::with_capacity(options.len());
    for (index, (id, text, selected, _)) in options.iter().cloned().enumerate() {
        let handle = handles[index].clone();
        let option = segmented_option(
            id.clone(),
            text,
            selected,
            palette,
            Some(&handle),
            handle.is_focused(window),
            disabled,
        );
        let option = app.wire_command(option, disabled, commands[index].clone(), cx);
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
        elements.push(option);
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
            format!("seg-{focus_prefix}"),
            palette,
            group_label,
            elements,
        ))
        .into_any_element()
}

/// Grupo segmentado sem rótulo lateral (para opções longas).
#[allow(clippy::too_many_arguments)]
fn segmented_card(
    app: &mut PanelApp,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
    group_label: &'static str,
    options: Vec<(String, String, bool, UiCommand)>,
    disabled: bool,
    focus_prefix: &'static str,
) -> AnyElement {
    let handles: Vec<_> = options
        .iter()
        .map(|(id, _, _, _)| app.handle(format!("{focus_prefix}-{id}"), cx))
        .collect();
    let commands: Vec<UiCommand> = options.iter().map(|(_, _, _, cmd)| cmd.clone()).collect();
    let mut elements = Vec::with_capacity(options.len());
    for (index, (id, text, selected, _)) in options.iter().cloned().enumerate() {
        let handle = handles[index].clone();
        let option = segmented_option(
            id.clone(),
            text,
            selected,
            palette,
            Some(&handle),
            handle.is_focused(window),
            disabled,
        );
        let option = app.wire_command(option, disabled, commands[index].clone(), cx);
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
        elements.push(option);
    }
    segmented_group(
        format!("seg-{focus_prefix}"),
        palette,
        group_label,
        elements,
    )
    .into_any_element()
}

#[derive(Debug, Clone, PartialEq)]
struct MonitorOption {
    key: String,
    label: String,
    selected: bool,
    command: UiCommand,
}

fn monitor_problem(
    choice: &MonitorChoice,
    monitors: &[MonitorInfo],
    language: Language,
) -> Option<&'static str> {
    let s = t(language);
    let MonitorChoice::Specific { device } = choice else {
        return None;
    };
    match monitors.iter().find(|monitor| monitor.device == *device) {
        None => Some(s.monitor_absent),
        Some(monitor) if !monitor.has_taskbar => Some(s.monitor_no_taskbar),
        Some(_) => None,
    }
}

fn monitor_options(
    choice: &MonitorChoice,
    monitors: &[MonitorInfo],
    language: Language,
) -> Vec<MonitorOption> {
    let problem = monitor_problem(choice, monitors, language).is_some();
    let mut options = Vec::with_capacity(monitors.len() + 1);
    options.push(MonitorOption {
        key: "primary".to_string(),
        label: t(language).system_primary.to_string(),
        selected: *choice == MonitorChoice::Primary || problem,
        command: UiCommand::SetMonitor {
            monitor: MonitorChoice::Primary,
        },
    });
    for (index, monitor) in monitors.iter().enumerate() {
        let selected = !problem
            && matches!(
                choice,
                MonitorChoice::Specific { device } if *device == monitor.device
            );
        options.push(MonitorOption {
            key: format!("device-{index}"),
            label: monitor.label.clone(),
            selected,
            command: UiCommand::SetMonitor {
                monitor: MonitorChoice::Specific {
                    device: monitor.device.clone(),
                },
            },
        });
    }
    options
}

#[derive(Debug, Clone, PartialEq)]
struct IconOption {
    key: &'static str,
    label: &'static str,
    icon_path: Option<&'static str>,
    selected: bool,
    command: UiCommand,
}

fn gpu_icon_options(icons: IconConfig, language: Language) -> Vec<IconOption> {
    let s = t(language);
    [
        (
            "card",
            s.icon_card,
            Some("icons/gpu.svg"),
            GpuIconChoice::Card,
        ),
        (
            "fan",
            s.icon_fan,
            Some("icons/gpu-fan.svg"),
            GpuIconChoice::Fan,
        ),
        (
            "thermometer",
            s.icon_thermometer,
            Some("icons/thermometer.svg"),
            GpuIconChoice::Thermometer,
        ),
        ("none", s.icon_none, None, GpuIconChoice::None),
    ]
    .into_iter()
    .map(|(key, label, icon_path, choice)| IconOption {
        key,
        label,
        icon_path,
        selected: icons.gpu == choice,
        command: UiCommand::SetGpuIcon { icon: choice },
    })
    .collect()
}

fn cpu_icon_options(icons: IconConfig, language: Language) -> Vec<IconOption> {
    let s = t(language);
    [
        (
            "processor",
            s.icon_processor,
            Some("icons/cpu.svg"),
            CpuIconChoice::Processor,
        ),
        (
            "circuit",
            s.icon_circuit,
            Some("icons/cpu-circuit.svg"),
            CpuIconChoice::Circuit,
        ),
        (
            "thermometer",
            s.icon_thermometer,
            Some("icons/thermometer.svg"),
            CpuIconChoice::Thermometer,
        ),
        ("none", s.icon_none, None, CpuIconChoice::None),
    ]
    .into_iter()
    .map(|(key, label, icon_path, choice)| IconOption {
        key,
        label,
        icon_path,
        selected: icons.cpu == choice,
        command: UiCommand::SetCpuIcon { icon: choice },
    })
    .collect()
}

fn weather_icon_options(
    icons: IconConfig,
    weather: WeatherIcon,
    language: Language,
) -> Vec<IconOption> {
    let s = t(language);
    [
        (
            "standard",
            s.icon_standard,
            Some(weather_icon_path(weather)),
            WeatherIconChoice::Standard,
        ),
        ("none", s.icon_none, None, WeatherIconChoice::None),
    ]
    .into_iter()
    .map(|(key, label, icon_path, mode)| IconOption {
        key,
        label,
        icon_path,
        selected: icons.weather == mode,
        command: UiCommand::SetWeatherIcon { mode },
    })
    .collect()
}

#[allow(clippy::too_many_arguments)]
fn icon_segmented_card(
    app: &mut PanelApp,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
    label: &'static str,
    group_label: &'static str,
    options: Vec<IconOption>,
    disabled: bool,
    focus_prefix: &'static str,
) -> AnyElement {
    let handles: Vec<_> = options
        .iter()
        .map(|option| app.handle(format!("focus-{focus_prefix}-{}", option.key), cx))
        .collect();
    let commands: Vec<UiCommand> = options
        .iter()
        .map(|option| option.command.clone())
        .collect();
    let mut elements = Vec::with_capacity(options.len());
    for (index, option) in options.iter().enumerate() {
        let id = format!("{focus_prefix}-{}", option.key);
        let handle = handles[index].clone();
        let el = segmented_icon_option(
            id,
            option.label,
            option.icon_path,
            option.selected,
            palette,
            Some(&handle),
            handle.is_focused(window),
            disabled,
        );
        let el = app.wire_command(el, disabled, commands[index].clone(), cx);
        let el = app.wire_arrow_nav(
            el,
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
        elements.push(el);
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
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
            format!("seg-{focus_prefix}"),
            palette,
            group_label,
            elements,
        ))
        .into_any_element()
}

fn helper_section(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    let language = snapshot.config.language;
    let s = t(language);
    let copy = helper_copy(&snapshot.helper, language);
    let pending_helper = app.view.is_pending(&ControlKey::CpuHelper);
    let temperature_text = copy
        .temperature
        .map(format_temp_full)
        .unwrap_or_else(|| s.reading_none.to_string());
    let helper_label = fill(
        s.helper_cpu_temp_a11y,
        &[("temp", &temperature_text), ("message", &copy.message)],
    );
    let mut content = card(palette)
        .id("cpu-helper-card")
        .role(Role::Group)
        .aria_label(helper_label)
        .gap(px(10.0));

    if let Some(temp) = copy.temperature {
        content = content.child(
            div()
                .font_family(FONT_FAMILY)
                .text_size(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(26.0))
                .text_color(temperature_color(Some(temp), palette))
                .child(format_temp_full(temp)),
        );
    }
    content = content.child(body_text(copy.message.clone(), palette));

    if copy.busy {
        content = content.child(
            div()
                .w_full()
                .h(px(4.0))
                .rounded_full()
                .bg(palette.surface_secondary)
                .overflow_hidden()
                .child(
                    div()
                        .w(relative(0.38))
                        .h_full()
                        .rounded_full()
                        .bg(palette.accent),
                ),
        );
    }

    if let Some(error) = app.view.helper_error.clone() {
        content = content.child(
            div()
                .id("cpu-helper-error")
                .role(Role::Alert)
                .aria_label(error.clone())
                .font_family(FONT_FAMILY)
                .text_size(px(FONT_SIZE_SECONDARY))
                .line_height(px(18.0))
                .text_color(palette.danger)
                .child(error),
        );
    }

    match copy.action {
        HelperAction::Activate | HelperAction::Retry => {
            let label = copy.action_label(language).unwrap_or(s.helper_action_retry);
            let focus = app.handle("cpu-helper-activate", cx);
            let button = button(
                "cpu-helper-activate",
                label,
                label,
                ButtonVariant::Primary,
                ButtonSize::Large,
                palette,
                Some(&focus),
                focus.is_focused(window),
                pending_helper,
            );
            let button = app.wire_command(button, pending_helper, UiCommand::ActivateCpuHelper, cx);
            content = content.child(div().flex().child(button));
        }
        HelperAction::Remove => {
            let label = copy
                .action_label(language)
                .unwrap_or(s.helper_action_remove);
            let focus = app.handle("cpu-helper-remove", cx);
            let remove_trigger = button(
                "cpu-helper-remove",
                label,
                label,
                ButtonVariant::Secondary,
                ButtonSize::Normal,
                palette,
                Some(&focus),
                focus.is_focused(window),
                pending_helper,
            );
            let remove_trigger = app.wire_action(
                remove_trigger,
                pending_helper,
                |this, cx| this.request_remove_helper(cx),
                cx,
            );
            content = content.child(div().flex().child(remove_trigger));

            if app.view.confirmation == Some(Confirmation::RemoveCpuHelper) {
                let confirm_focus = app.handle("cpu-helper-confirm-remove", cx);
                let cancel_focus = app.handle("cpu-helper-cancel-remove", cx);
                let confirm = button(
                    "cpu-helper-confirm-remove",
                    s.helper_remove,
                    s.helper_confirm_remove_aria,
                    ButtonVariant::Danger,
                    ButtonSize::Large,
                    palette,
                    Some(&confirm_focus),
                    confirm_focus.is_focused(window),
                    pending_helper,
                );
                let confirm = app.wire_action(
                    confirm,
                    pending_helper,
                    |this, cx| this.confirm_pending(cx),
                    cx,
                );
                let cancel = button(
                    "cpu-helper-cancel-remove",
                    s.climate_cancel,
                    s.helper_cancel_remove_aria,
                    ButtonVariant::Secondary,
                    ButtonSize::Large,
                    palette,
                    Some(&cancel_focus),
                    cancel_focus.is_focused(window),
                    false,
                );
                let cancel =
                    app.wire_action(cancel, false, |this, cx| this.cancel_confirmation(cx), cx);
                let confirm_box = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(12.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.danger)
                    .bg(palette.surface.blend(palette.danger_soft()))
                    .child(
                        div()
                            .font_family(FONT_FAMILY)
                            .text_size(px(13.0))
                            .line_height(px(18.0))
                            .text_color(palette.text)
                            .child(s.helper_confirm_remove_message),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(confirm)
                            .child(cancel),
                    );
                content = content.child(confirm_box);
            }
        }
        HelperAction::None => {}
    }

    if let Some(link) = pawnio_link(&snapshot.attribution_links, &snapshot.helper) {
        let key = format!("pawnio-link-{}", link.url);
        let focus = app.handle(format!("focus-{key}"), cx);
        let pending = app
            .view
            .is_pending(&ControlKey::OpenExternal(link.url.clone()));
        let text = if link.label.to_lowercase().contains("pawnio") {
            link.label.clone()
        } else {
            s.helper_about_pawnio.to_string()
        };
        let link_el = link_button(
            key.clone(),
            text,
            palette,
            Some(&focus),
            focus.is_focused(window),
            pending,
        );
        let link_el = app.wire_command(
            link_el,
            pending,
            UiCommand::OpenExternal {
                url: link.url.clone(),
            },
            cx,
        );
        content = content.child(div().flex().child(link_el));
    }

    content.into_any_element()
}

pub(crate) fn render(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    let language = snapshot.config.language;
    let s = t(language);
    let mut sections: Vec<AnyElement> = Vec::new();

    // Aparência
    let theme_disabled = app.view.is_pending(&ControlKey::Theme);
    let theme_options = vec![
        (
            "theme-light".to_string(),
            s.theme_light.to_string(),
            snapshot.config.theme == Theme::Light,
            UiCommand::SetTheme {
                theme: Theme::Light,
            },
        ),
        (
            "theme-dark".to_string(),
            s.theme_dark.to_string(),
            snapshot.config.theme == Theme::Dark,
            UiCommand::SetTheme { theme: Theme::Dark },
        ),
        (
            "theme-system".to_string(),
            s.theme_system.to_string(),
            snapshot.config.theme == Theme::System,
            UiCommand::SetTheme {
                theme: Theme::System,
            },
        ),
    ];
    let theme_row = segmented_card_row(
        app,
        window,
        palette,
        cx,
        s.system_theme_label,
        s.system_appearance,
        theme_options,
        theme_disabled,
        "theme",
    );
    let language_disabled = app.view.is_pending(&ControlKey::Language);
    let language_options = Language::ALL
        .iter()
        .copied()
        .map(|option| {
            let label = match option {
                Language::English => s.language_english,
                Language::PortugueseBrazil => s.language_portuguese_brazil,
            };
            let key = match option {
                Language::English => "language-en",
                Language::PortugueseBrazil => "language-pt-br",
            };
            (
                key.to_string(),
                label.to_string(),
                snapshot.config.language == option,
                UiCommand::SetLanguage { language: option },
            )
        })
        .collect();
    let language_row = segmented_card_row(
        app,
        window,
        palette,
        cx,
        s.language_label,
        s.language_label,
        language_options,
        language_disabled,
        "language",
    );
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title(s.system_appearance, palette))
            .child(
                card(palette)
                    .gap(px(12.0))
                    .child(theme_row)
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(language_row),
            )
            .into_any_element(),
    );

    // Ícones
    let gpu_icon_disabled = app.view.is_pending(&ControlKey::GpuIcon);
    let gpu_icon_group = icon_segmented_card(
        app,
        window,
        palette,
        cx,
        s.system_gpu_icon,
        s.system_gpu_icon,
        gpu_icon_options(snapshot.config.icons, language),
        gpu_icon_disabled,
        "gpu-icon",
    );
    let cpu_icon_disabled = app.view.is_pending(&ControlKey::CpuIcon);
    let cpu_icon_group = icon_segmented_card(
        app,
        window,
        palette,
        cx,
        s.system_cpu_icon,
        s.system_cpu_icon,
        cpu_icon_options(snapshot.config.icons, language),
        cpu_icon_disabled,
        "cpu-icon",
    );
    let weather_icon_disabled = app.view.is_pending(&ControlKey::WeatherIcon);
    let weather_icon_group = icon_segmented_card(
        app,
        window,
        palette,
        cx,
        s.system_weather_icons,
        s.system_weather_icons,
        weather_icon_options(snapshot.config.icons, snapshot.weather.icon, language),
        weather_icon_disabled,
        "weather-icon",
    );
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title(s.system_icons, palette))
            .child(
                card(palette)
                    .gap(px(14.0))
                    .child(gpu_icon_group)
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(cpu_icon_group)
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(weather_icon_group)
                    .child(secondary(s.system_icons_note, palette)),
            )
            .into_any_element(),
    );

    // Inicialização
    let startup_disabled = app.view.is_pending(&ControlKey::Startup);
    let startup_focus = app.handle("startup-switch", cx);
    let startup = switch(
        "startup-switch",
        s.startup_label,
        snapshot.startup_effective,
        palette,
        Some(&startup_focus),
        startup_focus.is_focused(window),
        startup_disabled,
    );
    let startup = app
        .wire_command(
            startup,
            startup_disabled,
            UiCommand::SetStartup {
                enabled: !snapshot.startup_effective,
            },
            cx,
        )
        .aria_description(s.startup_desc);
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title(s.system_startup, palette))
            .child(
                card(palette).child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .font_family(FONT_FAMILY)
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .line_height(px(20.0))
                                        .text_color(palette.text)
                                        .child(s.startup_label),
                                )
                                .child(secondary(s.startup_desc, palette)),
                        )
                        .child(startup),
                ),
            )
            .into_any_element(),
    );

    // Temperatura da CPU
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title(s.cpu_temperature, palette))
            .child(helper_section(app, snapshot, window, palette, cx))
            .into_any_element(),
    );

    // Posição dos indicadores
    let monitor_disabled = app.view.is_pending(&ControlKey::Monitor);
    let monitor_entries: Vec<(String, String, bool, UiCommand)> =
        monitor_options(&snapshot.config.tray.monitor, &snapshot.monitors, language)
            .into_iter()
            .map(|option| (option.key, option.label, option.selected, option.command))
            .collect();
    let monitor_group = segmented_card(
        app,
        window,
        palette,
        cx,
        s.system_monitor,
        monitor_entries,
        monitor_disabled,
        "monitor",
    );
    let monitor_problem =
        monitor_problem(&snapshot.config.tray.monitor, &snapshot.monitors, language);
    let mut monitor_section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .font_family(FONT_FAMILY)
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .line_height(px(20.0))
                .text_color(palette.text)
                .child(s.system_monitor),
        )
        .child(monitor_group);
    if let Some(problem) = monitor_problem {
        monitor_section = monitor_section.child(secondary(problem, palette));
    }

    let tray_disabled = app.view.is_pending(&ControlKey::TrayMode);
    let tray_options = vec![
        (
            "tray-taskbar".to_string(),
            s.system_tray_on_taskbar.to_string(),
            snapshot.config.tray.mode == TrayMode::TaskbarPreferred,
            UiCommand::SetTrayMode {
                mode: TrayMode::TaskbarPreferred,
            },
        ),
        (
            "tray-only".to_string(),
            s.system_tray_tray_icons.to_string(),
            snapshot.config.tray.mode == TrayMode::TrayOnly,
            UiCommand::SetTrayMode {
                mode: TrayMode::TrayOnly,
            },
        ),
    ];
    let tray_group = segmented_card(
        app,
        window,
        palette,
        cx,
        s.system_position,
        tray_options,
        tray_disabled,
        "tray",
    );

    let fallback_disabled = app.view.is_pending(&ControlKey::FallbackIconMode);
    let fallback_options = vec![
        (
            "fallback-numeric".to_string(),
            s.system_fallback_numeric.to_string(),
            snapshot.config.tray.fallback_icon_mode == FallbackIconMode::Numeric,
            UiCommand::SetFallbackIconMode {
                mode: FallbackIconMode::Numeric,
            },
        ),
        (
            "fallback-single".to_string(),
            s.system_fallback_single.to_string(),
            snapshot.config.tray.fallback_icon_mode == FallbackIconMode::Single,
            UiCommand::SetFallbackIconMode {
                mode: FallbackIconMode::Single,
            },
        ),
    ];
    let fallback_group = segmented_card(
        app,
        window,
        palette,
        cx,
        s.system_fallback_icons,
        fallback_options,
        fallback_disabled,
        "fallback",
    );

    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title(s.system_position, palette))
            .child(
                card(palette)
                    .gap(px(12.0))
                    .child(monitor_section)
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(tray_group)
                    .child(secondary(s.system_position_note, palette))
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(secondary(s.system_no_space, palette))
                            .child(fallback_group),
                    )
                    .child(secondary(s.system_tray_note, palette)),
            )
            .into_any_element(),
    );

    // Rodapé
    let logs_disabled = app.view.is_pending(&ControlKey::OpenLogs);
    let logs_focus = app.handle("open-logs", cx);
    let privacy_focus = app.handle("privacy-toggle", cx);
    let logs_button = button(
        "open-logs",
        s.system_open_logs,
        s.system_open_logs,
        ButtonVariant::Ghost,
        ButtonSize::Small,
        palette,
        Some(&logs_focus),
        logs_focus.is_focused(window),
        logs_disabled,
    );
    let logs_button = app.wire_command(logs_button, logs_disabled, UiCommand::OpenLogs, cx);

    let privacy_button = button(
        "privacy-toggle",
        s.system_privacy,
        s.system_privacy,
        ButtonVariant::Ghost,
        ButtonSize::Small,
        palette,
        Some(&privacy_focus),
        privacy_focus.is_focused(window),
        false,
    );
    let privacy_button = app.wire_action(
        privacy_button,
        false,
        |this, cx| {
            this.show_privacy = !this.show_privacy;
            cx.notify();
        },
        cx,
    );

    let mut footer = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .pt(px(6.0))
        .border_t_1()
        .border_color(palette.border)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .flex_wrap()
                .child(secondary(
                    format!("Monitor de Barra {}", snapshot.version),
                    palette,
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(privacy_button)
                        .child(logs_button),
                ),
        );

    if app.show_privacy {
        let privacy_text = s.system_privacy_text;
        footer = footer.child(
            div()
                .id("privacy-text")
                .role(Role::Label)
                .aria_label(privacy_text)
                .w_full()
                .p(px(12.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(palette.border)
                .bg(palette.surface)
                .font_family(FONT_FAMILY)
                .text_size(px(FONT_SIZE_SECONDARY))
                .line_height(px(18.0))
                .text_color(palette.text_secondary)
                .child(privacy_text),
        );
    }

    // O link do PawnIO, quando presente no snapshot, pertence ao cartão da CPU.
    let attribution_links: Vec<AnyElement> = snapshot
        .attribution_links
        .iter()
        .filter(|link| !is_pawnio_link(link))
        .map(|link| {
            let id = format!("system-link-{}", link.url);
            let focus = app.handle(format!("focus-{id}"), cx);
            let pending = app
                .view
                .is_pending(&ControlKey::OpenExternal(link.url.clone()));
            let el = link_button(
                id,
                link.label.clone(),
                palette,
                Some(&focus),
                focus.is_focused(window),
                pending,
            );
            app.wire_command(
                el,
                pending,
                UiCommand::OpenExternal {
                    url: link.url.clone(),
                },
                cx,
            )
            .into_any_element()
        })
        .collect();

    footer = footer.child(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(2.0))
            .children(attribution_links),
    );

    sections.push(footer.into_any_element());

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

    #[test]
    fn gpu_icon_options_cover_approved_choices_and_selection() {
        let mut icons = IconConfig::default();
        let options = gpu_icon_options(icons, Language::English);
        let summary: Vec<(&str, &str, Option<&str>)> = options
            .iter()
            .map(|option| (option.key, option.label, option.icon_path))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("card", "Card", Some("icons/gpu.svg")),
                ("fan", "Fan", Some("icons/gpu-fan.svg")),
                ("thermometer", "Thermometer", Some("icons/thermometer.svg")),
                ("none", "None", None),
            ]
        );
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![true, false, false, false]
        );
        assert_eq!(
            options[1].command,
            UiCommand::SetGpuIcon {
                icon: GpuIconChoice::Fan
            }
        );
        assert_eq!(
            options[3].command,
            UiCommand::SetGpuIcon {
                icon: GpuIconChoice::None
            }
        );

        icons.gpu = GpuIconChoice::Fan;
        let options = gpu_icon_options(icons, Language::English);
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![false, true, false, false]
        );
    }

    #[test]
    fn cpu_icon_options_cover_approved_choices_and_selection() {
        let mut icons = IconConfig::default();
        let options = cpu_icon_options(icons, Language::English);
        let summary: Vec<(&str, &str, Option<&str>)> = options
            .iter()
            .map(|option| (option.key, option.label, option.icon_path))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("processor", "Processor", Some("icons/cpu.svg")),
                ("circuit", "Circuit", Some("icons/cpu-circuit.svg")),
                ("thermometer", "Thermometer", Some("icons/thermometer.svg")),
                ("none", "None", None),
            ]
        );
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![true, false, false, false]
        );
        assert_eq!(
            options[1].command,
            UiCommand::SetCpuIcon {
                icon: CpuIconChoice::Circuit
            }
        );

        icons.cpu = CpuIconChoice::Circuit;
        let options = cpu_icon_options(icons, Language::English);
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![false, true, false, false]
        );
    }

    #[test]
    fn weather_icon_options_preview_current_condition_and_allow_none() {
        let mut icons = IconConfig::default();
        let options = weather_icon_options(icons, WeatherIcon::Rain, Language::English);
        let summary: Vec<(&str, &str, Option<&str>)> = options
            .iter()
            .map(|option| (option.key, option.label, option.icon_path))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("standard", "Standard", Some("icons/rain.svg")),
                ("none", "None", None),
            ]
        );
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![true, false]
        );
        assert_eq!(
            options[1].command,
            UiCommand::SetWeatherIcon {
                mode: WeatherIconChoice::None
            }
        );

        icons.weather = WeatherIconChoice::None;
        let options = weather_icon_options(icons, WeatherIcon::Rain, Language::English);
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![false, true]
        );
    }

    fn test_monitors() -> Vec<MonitorInfo> {
        vec![
            MonitorInfo {
                device: r"\\.\DISPLAY1".to_string(),
                label: "Monitor 1 · 2560×1440 (principal)".to_string(),
                primary: true,
                has_taskbar: true,
            },
            MonitorInfo {
                device: r"\\.\DISPLAY2".to_string(),
                label: "Monitor 2 · 1920×1080".to_string(),
                primary: false,
                has_taskbar: true,
            },
        ]
    }

    #[test]
    fn monitor_options_lists_primary_and_detected_monitors() {
        let monitors = test_monitors();
        let options = monitor_options(&MonitorChoice::Primary, &monitors, Language::English);
        assert_eq!(
            options,
            vec![
                MonitorOption {
                    key: "primary".to_string(),
                    label: "Primary".to_string(),
                    selected: true,
                    command: UiCommand::SetMonitor {
                        monitor: MonitorChoice::Primary,
                    },
                },
                MonitorOption {
                    key: "device-0".to_string(),
                    label: "Monitor 1 · 2560×1440 (principal)".to_string(),
                    selected: false,
                    command: UiCommand::SetMonitor {
                        monitor: MonitorChoice::Specific {
                            device: r"\\.\DISPLAY1".to_string(),
                        },
                    },
                },
                MonitorOption {
                    key: "device-1".to_string(),
                    label: "Monitor 2 · 1920×1080".to_string(),
                    selected: false,
                    command: UiCommand::SetMonitor {
                        monitor: MonitorChoice::Specific {
                            device: r"\\.\DISPLAY2".to_string(),
                        },
                    },
                },
            ]
        );

        let options = monitor_options(
            &MonitorChoice::Specific {
                device: r"\\.\DISPLAY2".to_string(),
            },
            &monitors,
            Language::English,
        );
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![false, false, true]
        );

        let options = monitor_options(
            &MonitorChoice::Specific {
                device: r"\\.\DISPLAY9".to_string(),
            },
            &monitors,
            Language::English,
        );
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![true, false, false]
        );
    }

    #[test]
    fn monitor_options_selects_primary_when_saved_monitor_has_no_taskbar() {
        let mut monitors = test_monitors();
        monitors[1].has_taskbar = false;
        let choice = MonitorChoice::Specific {
            device: r"\\.\DISPLAY2".to_string(),
        };
        let options = monitor_options(&choice, &monitors, Language::English);
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![true, false, false]
        );
        assert_eq!(
            monitor_problem(&choice, &monitors, Language::English),
            Some("The selected monitor has no taskbar; the strip is on the primary monitor.")
        );
    }

    #[test]
    fn monitor_problem_flags_absent_specific_monitor() {
        let monitors = test_monitors();
        let absent = MonitorChoice::Specific {
            device: r"\\.\DISPLAY9".to_string(),
        };
        assert_eq!(
            monitor_problem(&absent, &monitors, Language::English),
            Some("The selected monitor is not connected; the strip is on the primary monitor.")
        );
        assert_eq!(
            monitor_problem(
                &MonitorChoice::Specific {
                    device: r"\\.\DISPLAY2".to_string(),
                },
                &monitors,
                Language::English,
            ),
            None
        );
        assert_eq!(
            monitor_problem(&MonitorChoice::Primary, &monitors, Language::English),
            None
        );
    }
}
