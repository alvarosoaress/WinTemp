//! Aba Sistema: aparência, início com o Windows, auxiliar de CPU, posição, rodapé.

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Role, Window, div, px, relative};
use monitor_core::config::{
    CpuIconChoice, FallbackIconMode, GpuIconChoice, IconConfig, MonitorChoice, Theme, TrayMode,
    WeatherIconChoice,
};
use monitor_core::domain::{MonitorInfo, WeatherIcon, format_temp_full};
use monitor_core::ui_ipc::{AppSnapshot, UiCommand};

use crate::assets::weather_icon_path;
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

const MONITOR_ABSENT: &str =
    "O monitor escolhido não está conectado; a faixa está no monitor principal.";
const MONITOR_NO_TASKBAR: &str =
    "O monitor escolhido não tem barra de tarefas; a faixa está no monitor principal.";

fn monitor_problem(choice: &MonitorChoice, monitors: &[MonitorInfo]) -> Option<&'static str> {
    let MonitorChoice::Specific { device } = choice else {
        return None;
    };
    match monitors.iter().find(|monitor| monitor.device == *device) {
        None => Some(MONITOR_ABSENT),
        Some(monitor) if !monitor.has_taskbar => Some(MONITOR_NO_TASKBAR),
        Some(_) => None,
    }
}

fn monitor_options(choice: &MonitorChoice, monitors: &[MonitorInfo]) -> Vec<MonitorOption> {
    let problem = monitor_problem(choice, monitors).is_some();
    let mut options = Vec::with_capacity(monitors.len() + 1);
    options.push(MonitorOption {
        key: "primary".to_string(),
        label: "Principal".to_string(),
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

fn gpu_icon_options(icons: IconConfig) -> Vec<IconOption> {
    [
        ("card", "Placa", Some("icons/gpu.svg"), GpuIconChoice::Card),
        (
            "fan",
            "Ventoinha",
            Some("icons/gpu-fan.svg"),
            GpuIconChoice::Fan,
        ),
        (
            "thermometer",
            "Termômetro",
            Some("icons/thermometer.svg"),
            GpuIconChoice::Thermometer,
        ),
        ("none", "Nenhum", None, GpuIconChoice::None),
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

fn cpu_icon_options(icons: IconConfig) -> Vec<IconOption> {
    [
        (
            "processor",
            "Processador",
            Some("icons/cpu.svg"),
            CpuIconChoice::Processor,
        ),
        (
            "circuit",
            "Circuito",
            Some("icons/cpu-circuit.svg"),
            CpuIconChoice::Circuit,
        ),
        (
            "thermometer",
            "Termômetro",
            Some("icons/thermometer.svg"),
            CpuIconChoice::Thermometer,
        ),
        ("none", "Nenhum", None, CpuIconChoice::None),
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

fn weather_icon_options(icons: IconConfig, weather: WeatherIcon) -> Vec<IconOption> {
    [
        (
            "standard",
            "Padrão",
            Some(weather_icon_path(weather)),
            WeatherIconChoice::Standard,
        ),
        ("none", "Nenhum", None, WeatherIconChoice::None),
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
    let copy = helper_copy(&snapshot.helper);
    let pending_helper = app.view.is_pending(&ControlKey::CpuHelper);
    let helper_label = format!(
        "Temperatura da CPU: {}. {}",
        copy.temperature
            .map(format_temp_full)
            .unwrap_or_else(|| "Sem leitura".to_string()),
        copy.message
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
            let label = copy.action_label().unwrap_or("Tentar novamente");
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
            let label = copy.action_label().unwrap_or("Remover auxiliar");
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
                    "Remover",
                    "Confirmar remoção do auxiliar de CPU",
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
                    "Cancelar",
                    "Cancelar remoção do auxiliar de CPU",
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
                            .child("Remover o auxiliar de CPU? O PawnIO permanece instalado."),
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
            "Sobre o PawnIO".to_string()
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
    let mut sections: Vec<AnyElement> = Vec::new();

    // Aparência
    let theme_disabled = app.view.is_pending(&ControlKey::Theme);
    let theme_options = vec![
        (
            "theme-light".to_string(),
            "Claro".to_string(),
            snapshot.config.theme == Theme::Light,
            UiCommand::SetTheme {
                theme: Theme::Light,
            },
        ),
        (
            "theme-dark".to_string(),
            "Escuro".to_string(),
            snapshot.config.theme == Theme::Dark,
            UiCommand::SetTheme { theme: Theme::Dark },
        ),
        (
            "theme-system".to_string(),
            "Sistema".to_string(),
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
        "Tema da janela",
        "Aparência",
        theme_options,
        theme_disabled,
        "theme",
    );
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title("Aparência", palette))
            .child(card(palette).child(theme_row))
            .into_any_element(),
    );

    // Ícones
    let gpu_icon_disabled = app.view.is_pending(&ControlKey::GpuIcon);
    let gpu_icon_group = icon_segmented_card(
        app,
        window,
        palette,
        cx,
        "Ícone da GPU",
        "Ícone da GPU",
        gpu_icon_options(snapshot.config.icons),
        gpu_icon_disabled,
        "gpu-icon",
    );
    let cpu_icon_disabled = app.view.is_pending(&ControlKey::CpuIcon);
    let cpu_icon_group = icon_segmented_card(
        app,
        window,
        palette,
        cx,
        "Ícone da CPU",
        "Ícone da CPU",
        cpu_icon_options(snapshot.config.icons),
        cpu_icon_disabled,
        "cpu-icon",
    );
    let weather_icon_disabled = app.view.is_pending(&ControlKey::WeatherIcon);
    let weather_icon_group = icon_segmented_card(
        app,
        window,
        palette,
        cx,
        "Ícones do clima",
        "Ícones do clima",
        weather_icon_options(snapshot.config.icons, snapshot.weather.icon),
        weather_icon_disabled,
        "weather-icon",
    );
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title("Ícones", palette))
            .child(
                card(palette)
                    .gap(px(14.0))
                    .child(gpu_icon_group)
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(cpu_icon_group)
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(weather_icon_group)
                    .child(secondary(
                        "A escolha vale para a barra, a prévia e os ícones da bandeja.",
                        palette,
                    )),
            )
            .into_any_element(),
    );

    // Inicialização
    let startup_disabled = app.view.is_pending(&ControlKey::Startup);
    let startup_focus = app.handle("startup-switch", cx);
    let startup = switch(
        "startup-switch",
        "Iniciar com o Windows",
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
        .aria_description("Abre em segundo plano, sem janela.");
    sections.push(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title("Inicialização", palette))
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
                                        .child("Iniciar com o Windows"),
                                )
                                .child(secondary("Abre em segundo plano, sem janela.", palette)),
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
            .child(section_title("Temperatura da CPU", palette))
            .child(helper_section(app, snapshot, window, palette, cx))
            .into_any_element(),
    );

    // Posição dos indicadores
    let monitor_disabled = app.view.is_pending(&ControlKey::Monitor);
    let monitor_entries: Vec<(String, String, bool, UiCommand)> =
        monitor_options(&snapshot.config.tray.monitor, &snapshot.monitors)
            .into_iter()
            .map(|option| (option.key, option.label, option.selected, option.command))
            .collect();
    let monitor_group = segmented_card(
        app,
        window,
        palette,
        cx,
        "Monitor",
        monitor_entries,
        monitor_disabled,
        "monitor",
    );
    let monitor_problem = monitor_problem(&snapshot.config.tray.monitor, &snapshot.monitors);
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
                .child("Monitor"),
        )
        .child(monitor_group);
    if let Some(problem) = monitor_problem {
        monitor_section = monitor_section.child(secondary(problem, palette));
    }

    let tray_disabled = app.view.is_pending(&ControlKey::TrayMode);
    let tray_options = vec![
        (
            "tray-taskbar".to_string(),
            "Na barra de tarefas".to_string(),
            snapshot.config.tray.mode == TrayMode::TaskbarPreferred,
            UiCommand::SetTrayMode {
                mode: TrayMode::TaskbarPreferred,
            },
        ),
        (
            "tray-only".to_string(),
            "Ícones da bandeja".to_string(),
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
        "Posição dos indicadores",
        tray_options,
        tray_disabled,
        "tray",
    );

    let fallback_disabled = app.view.is_pending(&ControlKey::FallbackIconMode);
    let fallback_options = vec![
        (
            "fallback-numeric".to_string(),
            "Ícones numéricos".to_string(),
            snapshot.config.tray.fallback_icon_mode == FallbackIconMode::Numeric,
            UiCommand::SetFallbackIconMode {
                mode: FallbackIconMode::Numeric,
            },
        ),
        (
            "fallback-single".to_string(),
            "Ícone único".to_string(),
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
        "Ícones de fallback",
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
            .child(section_title("Posição dos indicadores", palette))
            .child(
                card(palette)
                    .gap(px(12.0))
                    .child(monitor_section)
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(tray_group)
                    .child(secondary(
                        "Arraste a faixa na barra para mudar a posição; clique direito nela para redefinir.",
                        palette,
                    ))
                    .child(div().h(px(1.0)).w_full().bg(palette.border))
                    .child(div().flex().flex_col().gap(px(6.0)).child(secondary(
                        "Se a barra não tiver espaço:",
                        palette,
                    )).child(fallback_group))
                    .child(secondary(
                        "No Windows 11, os ícones novos ficam no menu ^ da bandeja até você mostrá-los nas configurações do Windows.",
                        palette,
                    )),
            )
            .into_any_element(),
    );

    // Rodapé
    let logs_disabled = app.view.is_pending(&ControlKey::OpenLogs);
    let logs_focus = app.handle("open-logs", cx);
    let privacy_focus = app.handle("privacy-toggle", cx);
    let logs_button = button(
        "open-logs",
        "Abrir logs",
        "Abrir logs",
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
        "Privacidade",
        "Privacidade",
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
        const PRIVACY_TEXT: &str = "O Monitor de Barra não coleta telemetria. A localização por IP só é consultada depois que você escolhe “Detectar por IP”, e o provedor vê seu IP; a localização é aproximada. O clima usa a Open-Meteo e a busca de cidades usa Open-Meteo Geocoding/GeoNames.";
        footer = footer.child(
            div()
                .id("privacy-text")
                .role(Role::Label)
                .aria_label(PRIVACY_TEXT)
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
                .child(PRIVACY_TEXT),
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
        let options = gpu_icon_options(icons);
        let summary: Vec<(&str, &str, Option<&str>)> = options
            .iter()
            .map(|option| (option.key, option.label, option.icon_path))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("card", "Placa", Some("icons/gpu.svg")),
                ("fan", "Ventoinha", Some("icons/gpu-fan.svg")),
                ("thermometer", "Termômetro", Some("icons/thermometer.svg")),
                ("none", "Nenhum", None),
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
        let options = gpu_icon_options(icons);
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
        let options = cpu_icon_options(icons);
        let summary: Vec<(&str, &str, Option<&str>)> = options
            .iter()
            .map(|option| (option.key, option.label, option.icon_path))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("processor", "Processador", Some("icons/cpu.svg")),
                ("circuit", "Circuito", Some("icons/cpu-circuit.svg")),
                ("thermometer", "Termômetro", Some("icons/thermometer.svg")),
                ("none", "Nenhum", None),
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
        let options = cpu_icon_options(icons);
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
        let options = weather_icon_options(icons, WeatherIcon::Rain);
        let summary: Vec<(&str, &str, Option<&str>)> = options
            .iter()
            .map(|option| (option.key, option.label, option.icon_path))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("standard", "Padrão", Some("icons/rain.svg")),
                ("none", "Nenhum", None),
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
        let options = weather_icon_options(icons, WeatherIcon::Rain);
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
        let options = monitor_options(&MonitorChoice::Primary, &monitors);
        assert_eq!(
            options,
            vec![
                MonitorOption {
                    key: "primary".to_string(),
                    label: "Principal".to_string(),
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
        let options = monitor_options(&choice, &monitors);
        assert_eq!(
            options
                .iter()
                .map(|option| option.selected)
                .collect::<Vec<_>>(),
            vec![true, false, false]
        );
        assert_eq!(
            monitor_problem(&choice, &monitors),
            Some(
                "O monitor escolhido não tem barra de tarefas; a faixa está no monitor principal."
            )
        );
    }

    #[test]
    fn monitor_problem_flags_absent_specific_monitor() {
        let monitors = test_monitors();
        let absent = MonitorChoice::Specific {
            device: r"\\.\DISPLAY9".to_string(),
        };
        assert_eq!(
            monitor_problem(&absent, &monitors),
            Some("O monitor escolhido não está conectado; a faixa está no monitor principal.")
        );
        assert_eq!(
            monitor_problem(
                &MonitorChoice::Specific {
                    device: r"\\.\DISPLAY2".to_string(),
                },
                &monitors,
            ),
            None
        );
        assert_eq!(monitor_problem(&MonitorChoice::Primary, &monitors), None);
    }
}
