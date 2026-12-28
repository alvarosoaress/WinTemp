//! Aba Clima: condição atual, localização (IP/manual), busca e atribuições.

use gpui::prelude::*;
use gpui::{AnyElement, Context, CursorStyle, FontWeight, Role, Window, div, px, svg};
use monitor_core::config::{IconConfig, LocationSetting, PlaceSource};
use monitor_core::domain::{IndicatorKind, IndicatorState, WeatherIcon, format_temp_full};
use monitor_core::ui_ipc::{AppSnapshot, UiCommand};

use crate::assets::icon_kind_path;
use crate::panel_app::PanelApp;
use crate::theme::Palette;
use crate::view_model::{
    Confirmation, ControlKey, LocationChoice, WeatherStatus, format_stale_age, is_pawnio_link,
    place_full_label, place_title, weather_status,
};
use crate::views::panel::format_countdown;
use crate::views::{card, secondary, section_title, temperature_color};
use crate::widgets::button::{ButtonSize, ButtonVariant, button, link_button};
use crate::widgets::segmented::{segmented_group, segmented_option};
use crate::widgets::{FONT_FAMILY, FONT_SIZE_SECONDARY};

fn local_hhmm(unix_secs: i64) -> String {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let ticks = (i128::from(unix_secs) + 11_644_473_600i128) * 10_000_000i128;
        if ticks < 0 {
            return "--:--".to_string();
        }
        let file_time = FILETIME {
            dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
            dwHighDateTime: ((ticks >> 32) & 0xFFFF_FFFF) as u32,
        };
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        unsafe {
            if FileTimeToSystemTime(&file_time, &mut utc).is_err() {
                return "--:--".to_string();
            }
            if SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
                return format!("{:02}:{:02}", utc.wHour, utc.wMinute);
            }
        }
        format!("{:02}:{:02}", local.wHour, local.wMinute)
    }
    #[cfg(not(windows))]
    {
        let secs = unix_secs.rem_euclid(86400);
        format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
    }
}

fn weather_card_icon_path(icons: IconConfig, weather: WeatherIcon) -> Option<&'static str> {
    icon_kind_path(icons.indicator_icon(IndicatorKind::Weather, weather))
}

fn weather_card(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    let weather = &snapshot.weather;
    let now_unix = app.now_ms() / 1000;
    let heading = match &weather.place {
        Some(place) => format!("Agora em {}", place_title(place)),
        None => "Agora".to_string(),
    };
    let condition = if !weather.label.trim().is_empty() {
        weather.label.clone()
    } else if !weather.description.trim().is_empty() {
        weather.description.clone()
    } else {
        "Sem dados do clima".to_string()
    };
    let status = match weather_status(weather, now_unix) {
        WeatherStatus::UpdatedAt(ts) => format!("Atualizado às {}", local_hhmm(ts)),
        WeatherStatus::Stale { age_secs } => {
            format!("Desatualizado {}", format_stale_age(age_secs))
        }
        WeatherStatus::Missing => match weather.state {
            IndicatorState::Loading => "Lendo…".to_string(),
            _ => "Sem leitura".to_string(),
        },
    };
    let available = matches!(weather.state, IndicatorState::Ok | IndicatorState::Stale);
    let temp_text = weather
        .temp_c
        .map(format_temp_full)
        .unwrap_or_else(|| "—".to_string());
    let temp_color = if available {
        temperature_color(weather.temp_c, palette)
    } else {
        palette.text_secondary
    };
    let icon_color = if available {
        palette.text
    } else {
        palette.text_secondary
    };

    let weather_a11y = format!("{heading}. {condition}, {temp_text}. {status}.");
    let mut content = card(palette)
        .id("weather-card")
        .role(Role::Group)
        .aria_label(weather_a11y)
        .gap(px(10.0))
        .child(
            div()
                .font_family(FONT_FAMILY)
                .text_size(px(20.0))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(26.0))
                .text_color(palette.text)
                .truncate()
                .child(heading),
        );

    let mut summary = div().flex().flex_row().items_center().gap(px(14.0));
    if let Some(path) = weather_card_icon_path(snapshot.config.icons, weather.icon) {
        summary = summary.child(svg().path(path).size(px(44.0)).text_color(icon_color));
    }
    content = content.child(
        summary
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
                            .text_size(px(15.0))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(21.0))
                            .text_color(palette.text)
                            .child(condition),
                    )
                    .child(secondary(status, palette)),
            )
            .child(
                div()
                    .font_family(FONT_FAMILY)
                    .text_size(px(32.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(38.0))
                    .text_color(temp_color)
                    .whitespace_nowrap()
                    .child(temp_text),
            ),
    );

    // Offline sem cache e com localização: oferece nova tentativa (respeita descanso).
    if matches!(weather.state, IndicatorState::Unavailable)
        && app.view.has_configured_location()
        && matches!(weather_status(weather, now_unix), WeatherStatus::Missing)
    {
        let now_ms = app.now_ms();
        let remaining = app.view.refresh_remaining_secs(now_ms);
        let pending = app.view.is_pending(&ControlKey::RefreshNow);
        let disabled = remaining.is_some() || pending;
        let label = match remaining {
            Some(secs) => format!("Tentar novamente em {}", format_countdown(secs)),
            None => "Tentar novamente".to_string(),
        };
        let focus = app.handle("weather-retry", cx);
        let retry = button(
            "weather-retry",
            label.clone(),
            label,
            ButtonVariant::Secondary,
            ButtonSize::Normal,
            palette,
            Some(&focus),
            focus.is_focused(window),
            disabled,
        );
        let retry = app.wire_command(
            retry,
            disabled,
            UiCommand::RefreshNow {
                kind: Some(IndicatorKind::Weather),
            },
            cx,
        );
        content = content.child(div().flex().child(retry));
    }

    content.into_any_element()
}

fn location_segmented(
    app: &mut PanelApp,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    let choice = app.view.location_choice;
    let ip_selected = choice == LocationChoice::Ip;
    let manual_selected = choice == LocationChoice::Manual;
    let ip_focus = app.handle("location-ip", cx);
    let manual_focus = app.handle("location-manual", cx);
    let handles = vec![ip_focus.clone(), manual_focus.clone()];

    let ip = segmented_option(
        "location-ip",
        "Detectar por IP",
        ip_selected,
        palette,
        Some(&ip_focus),
        ip_focus.is_focused(window),
        false,
    );
    let ip = app.wire_action(
        ip,
        false,
        |this, cx| this.choose_location(LocationChoice::Ip, cx),
        cx,
    );
    let ip = app.wire_arrow_nav(
        ip,
        false,
        handles.clone(),
        |this, target, cx| {
            this.choose_location(
                if target == 0 {
                    LocationChoice::Ip
                } else {
                    LocationChoice::Manual
                },
                cx,
            );
        },
        cx,
    );

    let manual = segmented_option(
        "location-manual",
        "Escolher cidade",
        manual_selected,
        palette,
        Some(&manual_focus),
        manual_focus.is_focused(window),
        false,
    );
    let manual = app.wire_action(
        manual,
        false,
        |this, cx| this.choose_location(LocationChoice::Manual, cx),
        cx,
    );
    let manual = app.wire_arrow_nav(
        manual,
        false,
        handles,
        |this, target, cx| {
            this.choose_location(
                if target == 0 {
                    LocationChoice::Ip
                } else {
                    LocationChoice::Manual
                },
                cx,
            );
        },
        cx,
    );

    div()
        .flex()
        .w_full()
        .child(segmented_group(
            "seg-location",
            palette,
            "Localização",
            [ip, manual],
        ))
        .into_any_element()
}

fn ip_panel(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    let pending = app.view.is_pending(&ControlKey::IpLocation);
    let focus = app.handle("detect-ip", cx);
    let detect = button(
        "detect-ip",
        "Detectar",
        "Detectar cidade pelo IP",
        ButtonVariant::Primary,
        ButtonSize::Large,
        palette,
        Some(&focus),
        focus.is_focused(window),
        pending,
    );
    let detect = app.wire_command(detect, pending, UiCommand::UseIpLocation, cx);

    let consent = "A detecção usa seu IP para estimar a cidade. O provedor vê seu IP; a localização é aproximada.";
    let mut panel = div()
        .id("ip-consent")
        .role(Role::Group)
        .aria_label(consent)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface_secondary)
        .child(
            div()
                .font_family(FONT_FAMILY)
                .text_size(px(13.0))
                .line_height(px(18.0))
                .text_color(palette.text)
                .child(consent),
        );

    if matches!(snapshot.config.weather.location, LocationSetting::Ip)
        && let Some(place) = &snapshot.weather.place
        && place.source != PlaceSource::Manual
    {
        panel = panel.child(secondary(
            format!("Localização aproximada: {}", place_title(place)),
            palette,
        ));
    }
    panel = panel.child(div().flex().child(detect));
    panel.into_any_element()
}

fn search_results(
    app: &mut PanelApp,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> Option<AnyElement> {
    let search = &app.view.search;
    let trimmed = search.text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() < 3 {
        return Some(
            secondary("Digite pelo menos 3 caracteres.", palette)
                .id("search-hint")
                .role(Role::Label)
                .aria_label("Digite pelo menos 3 caracteres.")
                .into_any_element(),
        );
    }
    if let Some(error) = &search.error {
        let message = format!("Não foi possível buscar cidades: {error}");
        return Some(
            div()
                .id("search-error")
                .role(Role::Alert)
                .aria_label(message.clone())
                .font_family(FONT_FAMILY)
                .text_size(px(FONT_SIZE_SECONDARY))
                .line_height(px(18.0))
                .text_color(palette.danger)
                .child(message)
                .into_any_element(),
        );
    }
    if search.searching {
        return Some(
            div()
                .id("search-status")
                .role(Role::Status)
                .aria_label("Buscando cidades…")
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_color(palette.text_secondary)
                .child(
                    svg()
                        .path("icons/search.svg")
                        .size(px(14.0))
                        .text_color(palette.text_secondary),
                )
                .child(secondary("Buscando…", palette))
                .into_any_element(),
        );
    }
    if search.results.is_empty() {
        if search.has_searched {
            return Some(
                secondary("Nenhuma cidade encontrada.", palette)
                    .id("search-status")
                    .role(Role::Status)
                    .aria_label("Nenhuma cidade encontrada.")
                    .into_any_element(),
            );
        }
        return None;
    }

    let pending_selection = app.view.is_pending(&ControlKey::ManualLocation);
    let selected_index = search.selected;
    let results = search.results.clone();
    let result_count = results.len();
    let mut rows: Vec<AnyElement> = Vec::with_capacity(result_count);

    for (index, place) in results.into_iter().enumerate() {
        let id = format!(
            "place-{}-{:.2}-{:.2}",
            place.name, place.latitude, place.longitude
        );
        let focus = app.handle(format!("focus-{id}"), cx);
        let selected = selected_index == Some(index);
        let focused = focus.is_focused(window);
        let full_label = place_full_label(&place);
        let aria = format!("Escolher {full_label}");
        let aria_desc = format!(
            "Opção {} de {}{}",
            index + 1,
            result_count,
            if selected { ", selecionada" } else { "" }
        );
        let ring = if focused && !pending_selection {
            palette.focus
        } else {
            palette.background.alpha(0.0)
        };
        let bg = if selected {
            palette
                .surface
                .blend(
                    palette
                        .accent
                        .alpha(if palette.is_high_contrast { 0.0 } else { 0.14 }),
                )
        } else {
            palette.background.alpha(0.0)
        };
        let hover_bg = palette.surface.blend(palette.hover_soft());

        let row = div()
            .id(id.clone())
            .accessibility_id(id)
            .role(Role::Button)
            .aria_label(aria)
            .aria_description(aria_desc)
            .aria_selected(selected)
            .track_focus(&focus)
            .tab_stop(true)
            .w_full()
            .min_h(px(40.0))
            .px(px(10.0))
            .py(px(6.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(6.0))
            .border_2()
            .border_color(ring)
            .bg(bg)
            .cursor(CursorStyle::PointingHand)
            .hover(move |style| style.bg(hover_bg))
            .child(
                svg()
                    .path("icons/check.svg")
                    .size(px(14.0))
                    .text_color(palette.focus)
                    .opacity(if selected { 1.0 } else { 0.0 }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.0))
                    .child(
                        div()
                            .font_family(FONT_FAMILY)
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(19.0))
                            .text_color(palette.text)
                            .truncate()
                            .child(place.name.clone()),
                    )
                    .child(
                        div()
                            .font_family(FONT_FAMILY)
                            .text_size(px(FONT_SIZE_SECONDARY))
                            .line_height(px(17.0))
                            .text_color(palette.text_secondary)
                            .truncate()
                            .child(full_label),
                    ),
            );

        let row = if pending_selection {
            row.opacity(0.55)
        } else {
            app.wire_command(
                row,
                false,
                UiCommand::SetManualLocation {
                    place: place.clone(),
                },
                cx,
            )
        };
        rows.push(row.into_any_element());
    }

    let list_label =
        format!("{result_count} resultado(s). Use as setas para escolher e Enter para confirmar.");
    Some(
        div()
            .id("search-results")
            .role(Role::Group)
            .aria_label(list_label)
            .flex()
            .flex_col()
            .w_full()
            .gap(px(2.0))
            .children(rows)
            .into_any_element(),
    )
}

fn manual_panel(
    app: &mut PanelApp,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    let input = app.search_input.clone();
    let mut panel = div()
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
                .child("Cidade"),
        )
        .child(input);

    if let Some(results) = search_results(app, window, palette, cx) {
        panel = panel.child(results);
    } else if app.view.search.text.trim().is_empty() {
        panel = panel.child(secondary("Digite o nome da cidade para buscar.", palette));
    }
    panel.into_any_element()
}

fn clear_location_section(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> Option<AnyElement> {
    if !app.view.has_configured_location() {
        return None;
    }
    let pending = app.view.is_pending(&ControlKey::ClearLocation);
    let focus = app.handle("clear-location", cx);
    let trigger = button(
        "clear-location",
        "Limpar localização",
        "Limpar localização",
        ButtonVariant::GhostDanger,
        ButtonSize::Normal,
        palette,
        Some(&focus),
        focus.is_focused(window),
        pending,
    );
    let trigger = app.wire_action(
        trigger,
        pending,
        |this, cx| this.request_clear_location(cx),
        cx,
    );

    let mut section = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(div().flex().child(trigger));

    if app.view.confirmation == Some(Confirmation::ClearLocation) {
        let confirm_focus = app.handle("confirm-clear-location", cx);
        let cancel_focus = app.handle("cancel-clear-location", cx);
        let confirm = button(
            "confirm-clear-location",
            "Limpar",
            "Confirmar limpeza da localização",
            ButtonVariant::Danger,
            ButtonSize::Large,
            palette,
            Some(&confirm_focus),
            confirm_focus.is_focused(window),
            pending,
        );
        let confirm = app.wire_action(confirm, pending, |this, cx| this.confirm_pending(cx), cx);
        let cancel = button(
            "cancel-clear-location",
            "Cancelar",
            "Cancelar limpeza da localização",
            ButtonVariant::Secondary,
            ButtonSize::Large,
            palette,
            Some(&cancel_focus),
            cancel_focus.is_focused(window),
            false,
        );
        let cancel = app.wire_action(cancel, false, |this, cx| this.cancel_confirmation(cx), cx);
        let has_place = snapshot.weather.place.is_some();
        let message = if has_place {
            "Limpar a localização atual? O clima deixa de ser atualizado até você escolher outra cidade."
        } else {
            "Limpar a localização?"
        };
        section = section.child(
            div()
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
                        .child(message),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(confirm)
                        .child(cancel),
                ),
        );
    }

    Some(section.into_any_element())
}

fn attribution_links(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    // O link do PawnIO, quando presente no snapshot, pertence ao cartão da CPU.
    let links: Vec<AnyElement> = snapshot
        .attribution_links
        .iter()
        .filter(|link| !is_pawnio_link(link))
        .map(|link| {
            let id = format!("climate-link-{}", link.url);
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

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .pt(px(2.0))
        .children(links)
        .into_any_element()
}

pub(crate) fn render(
    app: &mut PanelApp,
    snapshot: &AppSnapshot,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<PanelApp>,
) -> AnyElement {
    let weather = weather_card(app, snapshot, window, palette, cx);
    let segmented = location_segmented(app, window, palette, cx);
    let choice = app.view.location_choice;

    let mut location_card = card(palette).gap(px(12.0)).child(segmented);
    match choice {
        LocationChoice::Unset => {
            location_card = location_card.child(secondary(
                "Escolha como o clima deve descobrir sua cidade.",
                palette,
            ));
        }
        LocationChoice::Ip => {
            location_card = location_card.child(ip_panel(app, snapshot, window, palette, cx));
        }
        LocationChoice::Manual => {
            location_card = location_card.child(manual_panel(app, window, palette, cx));
        }
    }

    let mut sections: Vec<AnyElement> = vec![
        weather,
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.0))
            .child(section_title("Localização", palette))
            .child(location_card)
            .into_any_element(),
    ];

    if let Some(clear) = clear_location_section(app, snapshot, window, palette, cx) {
        sections.push(clear);
    }
    sections.push(attribution_links(app, snapshot, window, palette, cx));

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
    use monitor_core::config::WeatherIconChoice;
    use monitor_core::domain::WeatherIcon;

    #[test]
    fn weather_card_icon_respects_weather_icon_choice() {
        let mut icons = IconConfig::default();
        assert_eq!(
            weather_card_icon_path(icons, WeatherIcon::Rain),
            Some("icons/rain.svg")
        );
        icons.weather = WeatherIconChoice::None;
        assert_eq!(weather_card_icon_path(icons, WeatherIcon::Rain), None);
    }
}
