//! Modelo de visão puro do painel: aba ativa, busca, pendências, avisos e confirmações.

use std::collections::HashMap;

use monitor_core::config::{Language, LocationSetting, Place, RefreshKind};
use monitor_core::domain::{IndicatorKind, IndicatorState, IndicatorView, ReadingState};
use monitor_core::i18n::{fill, helper_exit_message};
use monitor_core::ui_ipc::{
    AppSnapshot, AttributionLink, HelperStatus, PanelTab, SaveStatus, UiCommand, UiError, UiValue,
    WeatherView,
};
use monitor_core::weather::Freshness;

use crate::i18n::{load_warning, t};

pub const SEARCH_DEBOUNCE_MS: i64 = 500;
pub const SEARCH_MIN_CHARS: usize = 3;
pub const WEATHER_REFRESH_COOLDOWN_SECS: u64 = 300;
pub const TOAST_DURATION_MS: i64 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocationChoice {
    Unset,
    Ip,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmation {
    ClearLocation,
    RemoveCpuHelper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastTone {
    Success,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub tone: ToastTone,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ControlKey {
    IndicatorVisible(IndicatorKind),
    MoveIndicator(IndicatorKind, i8),
    RefreshInterval(RefreshKind),
    RefreshNow,
    Theme,
    Language,
    GpuIcon,
    CpuIcon,
    WeatherIcon,
    TrayMode,
    Monitor,
    FallbackIconMode,
    Startup,
    IpLocation,
    ManualLocation,
    ClearLocation,
    SearchPlaces,
    OpenExternal(String),
    OpenLogs,
    CpuHelper,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingControl {
    pub key: ControlKey,
    pub command: UiCommand,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchState {
    pub text: String,
    pub results: Vec<Place>,
    pub selected: Option<usize>,
    pub searching: bool,
    pub has_searched: bool,
    pub error: Option<String>,
    pub debounce_due_ms: Option<i64>,
    pub pending_query: Option<String>,
    pub in_flight: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperAction {
    None,
    Activate,
    Retry,
    Remove,
}

impl HelperAction {
    pub fn label(self, language: Language) -> Option<&'static str> {
        let s = t(language);
        match self {
            Self::None => None,
            Self::Activate => Some(s.helper_action_activate),
            Self::Retry => Some(s.helper_action_retry),
            Self::Remove => Some(s.helper_action_remove),
        }
    }

    pub fn command(self) -> Option<UiCommand> {
        match self {
            Self::None => None,
            Self::Activate | Self::Retry => Some(UiCommand::ActivateCpuHelper),
            Self::Remove => Some(UiCommand::RemoveCpuHelper),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HelperCopy {
    pub key: &'static str,
    pub message: String,
    pub action: HelperAction,
    pub busy: bool,
    pub show_pawnio_link: bool,
    pub temperature: Option<f32>,
}

impl HelperCopy {
    pub fn action_label(&self, language: Language) -> Option<&'static str> {
        self.action.label(language)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WeatherStatus {
    UpdatedAt(i64),
    Stale { age_secs: i64 },
    Missing,
}

#[derive(Debug, Clone)]
pub struct ViewModel {
    pub active_tab: PanelTab,
    pub language: Language,
    pub tab_override: Option<PanelTab>,
    initialized: bool,
    pub location_choice: LocationChoice,
    configured_location: Option<LocationSetting>,
    pub search: SearchState,
    pub pending: HashMap<u64, PendingControl>,
    pub toast: Option<Toast>,
    toast_expires_at_ms: Option<i64>,
    pub last_save_seen: Option<i64>,
    pub refresh_cooldown_until: Option<i64>,
    pub confirmation: Option<Confirmation>,
    pub helper: Option<HelperStatus>,
    pub save_error: Option<String>,
    pub command_error: Option<UiError>,
    pub helper_error: Option<String>,
    pub load_warning: Option<String>,
    now_ms: i64,
}

impl ViewModel {
    pub fn new(initial_tab: Option<PanelTab>, now_ms: i64) -> Self {
        Self {
            active_tab: initial_tab.unwrap_or(PanelTab::Panel),
            language: Language::default(),
            tab_override: initial_tab,
            initialized: false,
            location_choice: LocationChoice::Unset,
            configured_location: None,
            search: SearchState::default(),
            pending: HashMap::new(),
            toast: None,
            toast_expires_at_ms: None,
            last_save_seen: None,
            refresh_cooldown_until: None,
            confirmation: None,
            helper: None,
            save_error: None,
            command_error: None,
            helper_error: None,
            load_warning: None,
            now_ms,
        }
    }

    pub fn set_tab(&mut self, tab: PanelTab) {
        self.active_tab = tab;
    }

    pub fn next_tab(&mut self) {
        self.active_tab = next_tab(self.active_tab);
    }

    pub fn prev_tab(&mut self) {
        self.active_tab = prev_tab(self.active_tab);
    }

    pub fn arrow_right(&mut self) {
        self.next_tab();
    }

    pub fn arrow_left(&mut self) {
        self.prev_tab();
    }

    pub fn ctrl_tab(&mut self, digit: u8) -> bool {
        let tab = match digit {
            1 => PanelTab::Panel,
            2 => PanelTab::Climate,
            3 => PanelTab::System,
            _ => return false,
        };
        self.active_tab = tab;
        true
    }

    pub fn note_snapshot(&mut self, snapshot: &AppSnapshot, now_ms: i64) {
        let first_snapshot = !self.initialized;
        self.now_ms = now_ms;
        self.language = snapshot.config.language;
        let s = t(self.language);

        if first_snapshot {
            self.initialized = true;
            self.active_tab = PanelTab::resolve_initial(self.tab_override, snapshot.first_run);
            self.location_choice = LocationChoice::from_setting(&snapshot.config.weather.location);
        } else if self.configured_location.as_ref() != Some(&snapshot.config.weather.location) {
            self.location_choice = LocationChoice::from_setting(&snapshot.config.weather.location);
            self.search = SearchState::default();
        }

        if let SaveStatus::Saved { at_unix_ms } = &snapshot.save_status {
            if first_snapshot {
                self.last_save_seen = Some(*at_unix_ms);
            } else if self.last_save_seen != Some(*at_unix_ms) {
                self.last_save_seen = Some(*at_unix_ms);
                self.show_toast(s.toast_saved, ToastTone::Success, now_ms);
            }
        }
        self.save_error = match &snapshot.save_status {
            SaveStatus::Failed { message } => Some(message.clone()),
            _ => None,
        };
        self.load_warning = load_warning(self.language, &snapshot.config_load_status);

        if self.helper.as_ref() != Some(&snapshot.helper) {
            self.helper = Some(snapshot.helper.clone());
            self.helper_error = None;
        }
        if !matches!(snapshot.helper, HelperStatus::Active { .. })
            && self.confirmation == Some(Confirmation::RemoveCpuHelper)
        {
            self.confirmation = None;
        }
        if matches!(snapshot.config.weather.location, LocationSetting::Unset)
            && self.confirmation == Some(Confirmation::ClearLocation)
        {
            self.confirmation = None;
        }
        self.configured_location = Some(snapshot.config.weather.location.clone());
    }

    pub fn note_command_sent(&mut self, id: u64, command: UiCommand, _now_ms: i64) {
        self.command_error = None;
        let key = control_key(&command);
        if matches!(
            command,
            UiCommand::ActivateCpuHelper | UiCommand::RemoveCpuHelper
        ) {
            self.helper_error = None;
        }
        if matches!(command, UiCommand::SearchPlaces { .. }) {
            self.search.in_flight = Some(id);
        }
        self.pending.insert(id, PendingControl { key, command });
    }

    pub fn note_command_result(&mut self, id: u64, result: Result<UiValue, UiError>, now_ms: i64) {
        let pending = self.pending.remove(&id);
        let is_search = self.search.in_flight == Some(id)
            || pending
                .as_ref()
                .is_some_and(|p| p.key == ControlKey::SearchPlaces);
        if is_search {
            if self.search.in_flight == Some(id) {
                self.search.in_flight = None;
                self.search.searching = false;
                self.search.has_searched = true;
                match result {
                    Ok(UiValue::Places(places)) => {
                        self.search.results = places;
                        self.search.selected = (!self.search.results.is_empty()).then_some(0);
                        self.search.error = None;
                    }
                    Ok(_) => {
                        self.search.results.clear();
                        self.search.selected = None;
                        self.search.error =
                            Some(t(self.language).search_unexpected_response.to_string());
                    }
                    Err(error) => {
                        self.search.results.clear();
                        self.search.selected = None;
                        self.search.error = Some(error.message);
                    }
                }
            }
            return;
        }

        let Some(pending) = pending else {
            return;
        };

        match result {
            Ok(UiValue::Refreshed {
                sensors_updated,
                weather_updated,
                weather_retry_after_secs,
            }) => {
                let s = t(self.language);
                if let Some(secs) = weather_retry_after_secs {
                    self.refresh_cooldown_until = Some(
                        now_ms
                            .saturating_add(secs.saturating_mul(1000).min(i64::MAX as u64) as i64),
                    );
                    let message = if sensors_updated {
                        s.toast_sensors_weather_cooldown
                    } else {
                        s.toast_weather_cooldown
                    };
                    self.show_toast(message, ToastTone::Info, now_ms);
                } else if weather_updated {
                    self.refresh_cooldown_until = Some(now_ms.saturating_add(
                        (WEATHER_REFRESH_COOLDOWN_SECS * 1000).min(i64::MAX as u64) as i64,
                    ));
                    self.show_toast(s.toast_data_updated, ToastTone::Success, now_ms);
                } else {
                    self.refresh_cooldown_until = None;
                    let message = if sensors_updated {
                        s.toast_data_updated
                    } else {
                        s.toast_updated
                    };
                    self.show_toast(message, ToastTone::Success, now_ms);
                }
            }
            Ok(UiValue::None) | Ok(UiValue::Places(_)) => {}
            Err(error) => {
                if pending.key == ControlKey::CpuHelper {
                    self.helper_error = Some(error.message);
                } else {
                    self.command_error = Some(error);
                }
            }
        }
    }

    pub fn tick(&mut self, now_ms: i64) -> bool {
        self.now_ms = now_ms;
        let mut changed = false;
        if let Some(until) = self.refresh_cooldown_until
            && now_ms >= until
        {
            self.refresh_cooldown_until = None;
            changed = true;
        }
        if let Some(expires) = self.toast_expires_at_ms
            && now_ms >= expires
        {
            self.toast = None;
            self.toast_expires_at_ms = None;
            changed = true;
        }
        changed
    }

    pub fn show_toast(&mut self, message: &str, tone: ToastTone, now_ms: i64) {
        self.toast = Some(Toast {
            tone,
            message: message.to_string(),
        });
        self.toast_expires_at_ms = Some(now_ms.saturating_add(TOAST_DURATION_MS));
    }

    pub fn toast(&self) -> Option<&Toast> {
        self.toast.as_ref()
    }

    pub fn dismiss_toast(&mut self) {
        self.toast = None;
        self.toast_expires_at_ms = None;
    }

    pub fn is_pending(&self, key: &ControlKey) -> bool {
        self.pending.values().any(|pending| &pending.key == key)
    }

    pub fn refresh_remaining_secs(&self, now_ms: i64) -> Option<u64> {
        let until = self.refresh_cooldown_until?;
        if until <= now_ms {
            return None;
        }
        let remaining_ms = (until - now_ms) as u64;
        Some(remaining_ms.div_ceil(1000))
    }

    /// Diz se a tentativa de clima está liberada (fora do descanso de 5 min).
    ///
    /// Não é condição para clicar em “Atualizar agora”: o botão só fica desabilitado
    /// enquanto há um `RefreshNow` pendente, porque os sensores sempre atualizam.
    pub fn refresh_allowed(&self, now_ms: i64) -> bool {
        self.refresh_remaining_secs(now_ms).is_none()
    }

    pub fn on_search_text_changed(&mut self, text: String, now_ms: i64) {
        if self.search.text == text {
            return;
        }
        self.search.text = text;
        self.search.results.clear();
        self.search.selected = None;
        self.search.has_searched = false;
        self.search.error = None;
        self.search.in_flight = None;
        self.search.searching = false;
        self.search.pending_query = None;
        self.search.debounce_due_ms = None;

        let trimmed = self.search.text.trim();
        if trimmed.chars().count() >= SEARCH_MIN_CHARS {
            self.search.pending_query = Some(trimmed.to_string());
            self.search.debounce_due_ms = Some(now_ms.saturating_add(SEARCH_DEBOUNCE_MS));
            self.search.searching = true;
        }
    }

    pub fn search_debounce_remaining_ms(&self, now_ms: i64) -> Option<u64> {
        let due = self.search.debounce_due_ms?;
        self.search.pending_query.as_ref()?;
        let remaining = due.saturating_sub(now_ms);
        Some(remaining.max(0) as u64)
    }

    pub fn take_search_request(&mut self, now_ms: i64) -> Option<String> {
        let due = self.search.debounce_due_ms?;
        if now_ms < due {
            return None;
        }
        self.search.debounce_due_ms = None;
        self.search.pending_query.take()
    }

    pub fn reset_search(&mut self) {
        self.search = SearchState::default();
    }

    pub fn search_select_next(&mut self) {
        if self.search.results.is_empty() {
            self.search.selected = None;
            return;
        }
        let next = match self.search.selected {
            Some(index) => (index + 1).min(self.search.results.len() - 1),
            None => 0,
        };
        self.search.selected = Some(next);
    }

    pub fn search_select_prev(&mut self) {
        if self.search.results.is_empty() {
            self.search.selected = None;
            return;
        }
        let prev = match self.search.selected {
            Some(index) => index.saturating_sub(1),
            None => self.search.results.len() - 1,
        };
        self.search.selected = Some(prev);
    }

    pub fn search_select(&mut self, index: usize) {
        if index < self.search.results.len() {
            self.search.selected = Some(index);
        }
    }

    pub fn search_selected_place(&self) -> Option<Place> {
        let index = self.search.selected?;
        self.search.results.get(index).cloned()
    }

    pub fn choose_location(&mut self, choice: LocationChoice) {
        self.location_choice = choice;
    }

    pub fn configured_location(&self) -> Option<&LocationSetting> {
        self.configured_location.as_ref()
    }

    pub fn has_configured_location(&self) -> bool {
        matches!(
            self.configured_location,
            Some(LocationSetting::Ip | LocationSetting::Manual { .. })
        )
    }

    pub fn request_clear_location(&mut self) {
        if self.has_configured_location() {
            self.confirmation = Some(Confirmation::ClearLocation);
        }
    }

    pub fn request_remove_helper(&mut self) {
        if matches!(self.helper, Some(HelperStatus::Active { .. })) {
            self.confirmation = Some(Confirmation::RemoveCpuHelper);
        }
    }

    pub fn cancel_confirmation(&mut self) {
        self.confirmation = None;
    }

    pub fn confirm_pending(&mut self) -> Option<UiCommand> {
        match self.confirmation.take()? {
            Confirmation::ClearLocation => Some(UiCommand::ClearLocation),
            Confirmation::RemoveCpuHelper => Some(UiCommand::RemoveCpuHelper),
        }
    }
}

impl LocationChoice {
    pub fn from_setting(setting: &LocationSetting) -> Self {
        match setting {
            LocationSetting::Unset => Self::Unset,
            LocationSetting::Ip => Self::Ip,
            LocationSetting::Manual { .. } => Self::Manual,
        }
    }
}

pub fn next_tab(tab: PanelTab) -> PanelTab {
    match tab {
        PanelTab::Panel => PanelTab::Climate,
        PanelTab::Climate => PanelTab::System,
        PanelTab::System => PanelTab::Panel,
    }
}

pub fn prev_tab(tab: PanelTab) -> PanelTab {
    match tab {
        PanelTab::Panel => PanelTab::System,
        PanelTab::Climate => PanelTab::Panel,
        PanelTab::System => PanelTab::Climate,
    }
}

pub fn control_key(command: &UiCommand) -> ControlKey {
    match command {
        UiCommand::SetIndicatorVisible { kind, .. } => ControlKey::IndicatorVisible(*kind),
        UiCommand::MoveIndicator { kind, delta } => ControlKey::MoveIndicator(*kind, *delta),
        UiCommand::SetRefresh { kind, .. } => ControlKey::RefreshInterval(*kind),
        UiCommand::SetTheme { .. } => ControlKey::Theme,
        UiCommand::SetLanguage { .. } => ControlKey::Language,
        UiCommand::SetGpuIcon { .. } => ControlKey::GpuIcon,
        UiCommand::SetCpuIcon { .. } => ControlKey::CpuIcon,
        UiCommand::SetWeatherIcon { .. } => ControlKey::WeatherIcon,
        UiCommand::SetTrayMode { .. } => ControlKey::TrayMode,
        UiCommand::SetMonitor { .. } => ControlKey::Monitor,
        UiCommand::SetFallbackIconMode { .. } => ControlKey::FallbackIconMode,
        UiCommand::SetStartup { .. } => ControlKey::Startup,
        UiCommand::UseIpLocation => ControlKey::IpLocation,
        UiCommand::SetManualLocation { .. } => ControlKey::ManualLocation,
        UiCommand::ClearLocation => ControlKey::ClearLocation,
        UiCommand::SearchPlaces { .. } => ControlKey::SearchPlaces,
        UiCommand::RefreshNow { .. } => ControlKey::RefreshNow,
        UiCommand::OpenExternal { url } => ControlKey::OpenExternal(url.clone()),
        UiCommand::OpenLogs => ControlKey::OpenLogs,
        UiCommand::ActivateCpuHelper | UiCommand::RemoveCpuHelper => ControlKey::CpuHelper,
    }
}

pub fn preview_items(snapshot: &AppSnapshot) -> Vec<&IndicatorView> {
    snapshot
        .config
        .indicators
        .visible_in_order()
        .into_iter()
        .filter_map(|kind| snapshot.indicators.iter().find(|view| view.kind == kind))
        .collect()
}

fn helper_shows_pawnio_link(status: &HelperStatus) -> bool {
    matches!(
        status,
        HelperStatus::DriverMissing | HelperStatus::Error { .. } | HelperStatus::Cancelled
    )
}

pub fn helper_copy(status: &HelperStatus, language: Language) -> HelperCopy {
    let s = t(language);
    match status {
        HelperStatus::NotInstalled => HelperCopy {
            key: "not_installed",
            message: s.helper_not_installed.to_string(),
            action: HelperAction::Activate,
            busy: false,
            show_pawnio_link: false,
            temperature: None,
        },
        HelperStatus::Installing => HelperCopy {
            key: "installing",
            message: s.helper_installing.to_string(),
            action: HelperAction::None,
            busy: true,
            show_pawnio_link: false,
            temperature: None,
        },
        HelperStatus::Active { temp_c, .. } => HelperCopy {
            key: "active",
            message: s.helper_active.to_string(),
            action: HelperAction::Remove,
            busy: false,
            show_pawnio_link: false,
            temperature: Some(*temp_c),
        },
        HelperStatus::Removing => HelperCopy {
            key: "removing",
            message: s.helper_removing.to_string(),
            action: HelperAction::None,
            busy: true,
            show_pawnio_link: false,
            temperature: None,
        },
        HelperStatus::DriverMissing => HelperCopy {
            key: "driver_missing",
            message: s.helper_driver_missing.to_string(),
            action: HelperAction::Retry,
            busy: false,
            show_pawnio_link: true,
            temperature: None,
        },
        HelperStatus::UnsupportedCpu => HelperCopy {
            key: "unsupported_cpu",
            message: s.helper_unsupported_cpu.to_string(),
            action: HelperAction::Retry,
            busy: false,
            show_pawnio_link: false,
            temperature: None,
        },
        HelperStatus::Error { code, .. } => {
            let detail = if *code == 0 {
                monitor_core::i18n::strings(language)
                    .helper_no_cpu_reading
                    .to_string()
            } else {
                helper_exit_message(language, *code)
            };
            HelperCopy {
                key: "error",
                message: fill(s.helper_error, &[("message", &detail)]),
                action: HelperAction::Retry,
                busy: false,
                show_pawnio_link: true,
                temperature: None,
            }
        }
        HelperStatus::Cancelled => HelperCopy {
            key: "cancelled",
            message: s.helper_cancelled.to_string(),
            action: HelperAction::Retry,
            busy: false,
            show_pawnio_link: true,
            temperature: None,
        },
    }
}

pub const PAWNIO_URL: &str = "https://pawnio.eu/";
pub const PAWNIO_MODULES_URL: &str = "https://github.com/namazso/PawnIO.Modules";

/// Diz se um link de atribuição é o link de ajuda/instalação do PawnIO.
pub fn is_pawnio_link(link: &AttributionLink) -> bool {
    link.url == PAWNIO_URL || link.url == PAWNIO_MODULES_URL
}

/// Link do PawnIO vindo do snapshot (nunca inventado pela UI), exibido somente
/// nos estados de auxiliar em que ele é aplicável.
pub fn pawnio_link<'a>(
    links: &'a [AttributionLink],
    status: &HelperStatus,
) -> Option<&'a AttributionLink> {
    if !helper_shows_pawnio_link(status) {
        return None;
    }
    links.iter().find(|link| is_pawnio_link(link))
}

pub fn weather_status(weather: &WeatherView, now_unix: i64) -> WeatherStatus {
    if weather.temp_c.is_none() {
        return WeatherStatus::Missing;
    }
    match (weather.updated_at_unix, weather.freshness) {
        (Some(updated), Freshness::Fresh) => WeatherStatus::UpdatedAt(updated),
        (Some(updated), Freshness::Stale | Freshness::VeryOld) => WeatherStatus::Stale {
            age_secs: now_unix.saturating_sub(updated).max(0),
        },
        _ => WeatherStatus::Missing,
    }
}

pub fn format_stale_age(language: Language, age_secs: i64) -> String {
    let s = t(language);
    let secs = age_secs.max(0);
    if secs < 60 {
        s.stale_less_min.to_string()
    } else if secs < 3600 {
        fill(s.stale_min, &[("n", &(secs / 60).to_string())])
    } else if secs < 48 * 3600 {
        fill(s.stale_hour, &[("n", &(secs / 3600).to_string())])
    } else {
        let days = secs / 86400;
        if days == 1 {
            s.stale_one_day.to_string()
        } else {
            fill(s.stale_days, &[("n", &days.to_string())])
        }
    }
}

pub fn place_title(place: &Place) -> String {
    match place
        .admin1
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(admin1) if !admin1.eq_ignore_ascii_case(place.name.trim()) => {
            format!("{}, {}", place.name.trim(), admin1)
        }
        Some(admin1) => format!("{}, {}", place.name.trim(), admin1),
        None => place.name.trim().to_string(),
    }
}

pub fn place_full_label(place: &Place) -> String {
    let mut parts = vec![place.name.trim().to_string()];
    if let Some(admin1) = place
        .admin1
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(admin1.to_string());
    }
    if let Some(country) = place
        .country_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(country.to_string());
    }
    parts.join(", ")
}

pub fn reading_value_text(language: Language, state: &ReadingState) -> String {
    let s = t(language);
    match state {
        ReadingState::Ok { value_c, .. } | ReadingState::Stale { value_c, .. } => {
            monitor_core::domain::format_temp_full(*value_c)
        }
        ReadingState::Loading => s.reading_loading.to_string(),
        ReadingState::Unavailable(_) | ReadingState::Error => s.reading_none.to_string(),
    }
}

pub fn reading_state_text(language: Language, state: &ReadingState) -> String {
    let s = t(language);
    match state {
        ReadingState::Loading => s.reading_waiting.to_string(),
        ReadingState::Ok { .. } => s.reading_current.to_string(),
        ReadingState::Stale { .. } => s.reading_stale.to_string(),
        ReadingState::Unavailable(reason) => match reason {
            monitor_core::domain::UnavailableReason::NoReading => {
                s.reading_unavailable_now.to_string()
            }
            other => other.label(language).to_string(),
        },
        ReadingState::Error => s.reading_failed.to_string(),
    }
}

pub fn reading_value_c(state: &ReadingState) -> Option<f32> {
    match state {
        ReadingState::Ok { value_c, .. } | ReadingState::Stale { value_c, .. } => Some(*value_c),
        _ => None,
    }
}

pub fn weather_row_value(language: Language, weather: &WeatherView) -> String {
    let s = t(language);
    match weather.state {
        IndicatorState::Loading => s.reading_loading.to_string(),
        IndicatorState::Ok | IndicatorState::Stale => weather
            .temp_c
            .map(monitor_core::domain::format_temp_full)
            .unwrap_or_else(|| s.reading_none.to_string()),
        IndicatorState::Unavailable | IndicatorState::Error => s.reading_none.to_string(),
    }
}

pub fn weather_row_state(language: Language, weather: &WeatherView) -> String {
    let s = t(language);
    match weather.state {
        IndicatorState::Loading => s.weather_waiting_data.to_string(),
        IndicatorState::Unavailable => {
            if weather.label.trim().is_empty() {
                s.reading_none.to_string()
            } else {
                weather.label.clone()
            }
        }
        IndicatorState::Error => s.weather_fetch_failed.to_string(),
        IndicatorState::Ok => {
            if weather.label.trim().is_empty() {
                s.toast_updated.to_string()
            } else {
                weather.label.clone()
            }
        }
        IndicatorState::Stale => {
            if weather.label.trim().is_empty() {
                monitor_core::i18n::strings(language)
                    .weather_stale_marker
                    .to_string()
            } else {
                fill(s.weather_stale_suffix, &[("label", &weather.label)])
            }
        }
    }
}

/// Texto exibido quando nenhum indicador está visível na prévia.
pub fn preview_empty_text(language: Language) -> &'static str {
    t(language).panel_preview_empty
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::config::{
        Config, CpuIconChoice, GpuIconChoice, PlaceSource, Theme, WeatherIconChoice,
    };
    use monitor_core::domain::{IconKind, PlacementMode, UnavailableReason, WeatherIcon};
    use monitor_core::ui_ipc::{
        AttributionLink, ConfigLoadStatus, HelperStatus, ReadingsView, UiErrorCode,
    };

    fn place(name: &str) -> Place {
        Place {
            name: name.to_string(),
            admin1: Some("São Paulo".to_string()),
            country_code: Some("BR".to_string()),
            latitude: -23.55,
            longitude: -46.63,
            timezone: Some("America/Sao_Paulo".to_string()),
            source: PlaceSource::Manual,
        }
    }

    fn base_snapshot() -> AppSnapshot {
        AppSnapshot {
            version: "0.1.0".to_string(),
            save_status: SaveStatus::Idle,
            config_load_status: ConfigLoadStatus::Normal,
            config: Config {
                theme: Theme::System,
                ..Config::default()
            },
            indicators: vec![IndicatorView {
                kind: IndicatorKind::Gpu,
                icon: IconKind::Gpu,
                text: "45°".to_string(),
                detail: "GPU 45 °C".to_string(),
                state: IndicatorState::Ok,
            }],
            readings: ReadingsView {
                gpu: ReadingState::Ok {
                    value_c: 45.0,
                    at_unix_ms: 1_700_000_000_000,
                },
                cpu: ReadingState::Unavailable(UnavailableReason::NeedsSetup),
            },
            weather: WeatherView {
                state: IndicatorState::Unavailable,
                temp_c: None,
                label: "Localização não definida".to_string(),
                icon: WeatherIcon::Unknown,
                place: None,
                updated_at_unix: None,
                freshness: Freshness::Missing,
                description: "Localização não definida".to_string(),
            },
            helper: HelperStatus::Active {
                temp_c: 52.0,
                at_unix_ms: 1_700_000_000_000,
            },
            placement_mode: PlacementMode::Full,
            first_run: false,
            attribution_links: vec![AttributionLink {
                label: "Open-Meteo".to_string(),
                url: "https://open-meteo.com/".to_string(),
            }],
            startup_effective: false,
            monitors: Vec::new(),
        }
    }

    #[test]
    fn initial_tab_is_climate_on_first_run_unless_overridden() {
        let mut first = base_snapshot();
        first.first_run = true;
        let mut vm = ViewModel::new(None, 0);
        assert_eq!(vm.active_tab, PanelTab::Panel);
        vm.note_snapshot(&first, 100);
        assert_eq!(vm.active_tab, PanelTab::Climate);

        let mut normal = base_snapshot();
        normal.first_run = false;
        let mut vm = ViewModel::new(None, 0);
        vm.note_snapshot(&normal, 100);
        assert_eq!(vm.active_tab, PanelTab::Panel);

        let mut vm = ViewModel::new(Some(PanelTab::System), 0);
        vm.note_snapshot(&first, 100);
        assert_eq!(vm.active_tab, PanelTab::System);

        // Depois do primeiro snapshot, o usuário manda na aba ativa.
        vm.set_tab(PanelTab::Panel);
        vm.note_snapshot(&first, 200);
        assert_eq!(vm.active_tab, PanelTab::Panel);
    }

    #[test]
    fn arrow_and_ctrl_tab_changes_cycle_all_tabs() {
        let mut vm = ViewModel::new(Some(PanelTab::Panel), 0);
        vm.arrow_right();
        assert_eq!(vm.active_tab, PanelTab::Climate);
        vm.arrow_right();
        assert_eq!(vm.active_tab, PanelTab::System);
        vm.arrow_right();
        assert_eq!(vm.active_tab, PanelTab::Panel);
        vm.arrow_left();
        assert_eq!(vm.active_tab, PanelTab::System);
        vm.arrow_left();
        assert_eq!(vm.active_tab, PanelTab::Climate);
        vm.arrow_left();
        assert_eq!(vm.active_tab, PanelTab::Panel);

        assert!(vm.ctrl_tab(2));
        assert_eq!(vm.active_tab, PanelTab::Climate);
        assert!(vm.ctrl_tab(3));
        assert_eq!(vm.active_tab, PanelTab::System);
        assert!(vm.ctrl_tab(1));
        assert_eq!(vm.active_tab, PanelTab::Panel);
        assert!(!vm.ctrl_tab(0));
        assert!(!vm.ctrl_tab(4));
        assert_eq!(vm.active_tab, PanelTab::Panel);
    }

    #[test]
    fn search_requires_three_chars_and_debounces() {
        let mut vm = ViewModel::new(None, 0);
        vm.choose_location(LocationChoice::Manual);

        vm.on_search_text_changed("Sa".to_string(), 1_000);
        assert_eq!(vm.search_debounce_remaining_ms(2_000), None);
        assert_eq!(vm.take_search_request(2_000), None);
        assert!(!vm.search.searching);

        vm.on_search_text_changed("Sao".to_string(), 3_000);
        assert_eq!(vm.search_debounce_remaining_ms(3_100), Some(400));
        assert_eq!(vm.take_search_request(3_499), None);
        assert_eq!(vm.take_search_request(3_500), Some("Sao".to_string()));
        assert_eq!(vm.take_search_request(4_000), None);

        vm.on_search_text_changed("  ab  ".to_string(), 5_000);
        assert_eq!(vm.take_search_request(6_000), None);

        vm.on_search_text_changed("  Rio  ".to_string(), 7_000);
        assert_eq!(vm.take_search_request(7_499), None);
        assert_eq!(vm.take_search_request(7_500), Some("Rio".to_string()));
    }

    #[test]
    fn search_results_ignore_stale_request_id() {
        let mut vm = ViewModel::new(None, 0);
        vm.on_search_text_changed("Sao".to_string(), 0);
        let query = vm.take_search_request(500).expect("primeira busca");
        vm.note_command_sent(10, UiCommand::SearchPlaces { query }, 500);
        assert!(vm.search.searching);

        vm.on_search_text_changed("Rio".to_string(), 600);
        let query = vm.take_search_request(1_100).expect("segunda busca");
        vm.note_command_sent(11, UiCommand::SearchPlaces { query }, 1_100);

        let stale = vec![place("São Paulo")];
        vm.note_command_result(10, Ok(UiValue::Places(stale)), 1_200);
        assert!(vm.search.results.is_empty(), "resultado antigo ignorado");
        assert!(vm.search.searching);
        assert!(
            vm.is_pending(&ControlKey::SearchPlaces),
            "busca nova segue pendente"
        );

        let fresh = vec![place("Rio de Janeiro")];
        vm.note_command_result(11, Ok(UiValue::Places(fresh.clone())), 1_300);
        assert_eq!(vm.search.results, fresh);
        assert_eq!(vm.search.selected, Some(0));
        assert!(!vm.search.searching);
        assert!(vm.search.has_searched);
        assert!(!vm.is_pending(&ControlKey::SearchPlaces));

        // Erro de requisição antiga também é ignorado.
        vm.on_search_text_changed("Rec".to_string(), 1_400);
        let q1 = vm.take_search_request(1_900).unwrap();
        vm.note_command_sent(12, UiCommand::SearchPlaces { query: q1 }, 1_900);
        vm.on_search_text_changed("Sal".to_string(), 2_000);
        let q2 = vm.take_search_request(2_500).unwrap();
        vm.note_command_sent(13, UiCommand::SearchPlaces { query: q2 }, 2_500);
        vm.on_search_text_changed("Porto".to_string(), 2_600);
        vm.note_command_result(
            12,
            Err(UiError::new(UiErrorCode::Internal, "antigo")),
            2_700,
        );
        assert!(vm.search.error.is_none());
        assert!(vm.search.searching);
    }

    #[test]
    fn save_toast_only_on_new_saved_timestamp() {
        let mut vm = ViewModel::new(None, 0);
        let mut snap = base_snapshot();
        vm.note_snapshot(&snap, 0);
        assert!(vm.toast().is_none());

        snap.save_status = SaveStatus::Saved { at_unix_ms: 1_000 };
        vm.note_snapshot(&snap, 100);
        assert_eq!(vm.toast().unwrap().message, "Saved");
        vm.dismiss_toast();
        assert!(vm.toast().is_none());

        // Mesmo timestamp não gera novo aviso.
        vm.note_snapshot(&snap, 200);
        assert!(vm.toast().is_none());

        // Timestamp novo gera "Saved" de novo.
        snap.save_status = SaveStatus::Saved { at_unix_ms: 2_000 };
        vm.note_snapshot(&snap, 300);
        assert_eq!(vm.toast().unwrap().message, "Saved");

        // Primeiro snapshot já salvo estabelece a linha de base, sem toast.
        let mut vm = ViewModel::new(None, 0);
        let mut already = base_snapshot();
        already.save_status = SaveStatus::Saved { at_unix_ms: 50 };
        vm.note_snapshot(&already, 0);
        assert!(vm.toast().is_none());
        assert_eq!(vm.last_save_seen, Some(50));
    }

    #[test]
    fn save_failure_sets_banner_until_next_snapshot() {
        let mut vm = ViewModel::new(None, 0);
        let mut snap = base_snapshot();
        snap.save_status = SaveStatus::Failed {
            message: "disco cheio".to_string(),
        };
        vm.note_snapshot(&snap, 10);
        assert_eq!(vm.save_error.as_deref(), Some("disco cheio"));

        // Enquanto o snapshot continuar Failed, o banner fica.
        vm.note_snapshot(&snap, 20);
        assert_eq!(vm.save_error.as_deref(), Some("disco cheio"));

        snap.save_status = SaveStatus::Saved { at_unix_ms: 99 };
        vm.note_snapshot(&snap, 30);
        assert!(vm.save_error.is_none());

        snap.save_status = SaveStatus::Idle;
        vm.note_snapshot(&snap, 40);
        assert!(vm.save_error.is_none());
    }

    #[test]
    fn pending_command_disables_only_its_control() {
        let mut vm = ViewModel::new(None, 0);
        vm.note_command_sent(
            7,
            UiCommand::SetIndicatorVisible {
                kind: IndicatorKind::Gpu,
                visible: false,
            },
            0,
        );
        assert!(vm.is_pending(&ControlKey::IndicatorVisible(IndicatorKind::Gpu)));
        assert!(!vm.is_pending(&ControlKey::IndicatorVisible(IndicatorKind::Cpu)));
        assert!(!vm.is_pending(&ControlKey::MoveIndicator(IndicatorKind::Gpu, -1)));
        assert!(!vm.is_pending(&ControlKey::Theme));
        vm.note_command_result(7, Ok(UiValue::None), 10);
        assert!(!vm.is_pending(&ControlKey::IndicatorVisible(IndicatorKind::Gpu)));

        vm.note_command_sent(
            8,
            UiCommand::MoveIndicator {
                kind: IndicatorKind::Cpu,
                delta: -1,
            },
            20,
        );
        assert!(vm.is_pending(&ControlKey::MoveIndicator(IndicatorKind::Cpu, -1)));
        assert!(!vm.is_pending(&ControlKey::MoveIndicator(IndicatorKind::Cpu, 1)));
        assert!(!vm.is_pending(&ControlKey::IndicatorVisible(IndicatorKind::Cpu)));

        vm.note_command_sent(
            9,
            UiCommand::SetRefresh {
                kind: RefreshKind::Sensors,
                value: 2,
            },
            30,
        );
        assert!(vm.is_pending(&ControlKey::RefreshInterval(RefreshKind::Sensors)));
        assert!(!vm.is_pending(&ControlKey::RefreshInterval(RefreshKind::Weather)));
        assert!(!vm.is_pending(&ControlKey::RefreshNow));
    }

    #[test]
    fn refresh_result_sets_cooldown_and_counts_down() {
        let mut vm = ViewModel::new(None, 0);
        let t = 1_000_000;

        vm.note_command_sent(1, UiCommand::RefreshNow { kind: None }, t);
        vm.note_command_result(
            1,
            Ok(UiValue::Refreshed {
                sensors_updated: true,
                weather_updated: false,
                weather_retry_after_secs: Some(120),
            }),
            t,
        );
        assert_eq!(vm.refresh_remaining_secs(t), Some(120));
        assert_eq!(vm.refresh_remaining_secs(t + 30_000), Some(90));
        assert!(!vm.refresh_allowed(t));
        // O descanso é só do clima: não deixa o botão pendente nem bloqueia o clique.
        assert!(!vm.is_pending(&ControlKey::RefreshNow));
        assert_eq!(
            vm.toast().unwrap().message,
            "Sensors updated; weather cooling down"
        );
        vm.tick(t + 119_500);
        assert_eq!(vm.refresh_remaining_secs(t + 119_500), Some(1));
        vm.tick(t + 120_000);
        assert_eq!(vm.refresh_remaining_secs(t + 120_000), None);
        assert!(vm.refresh_allowed(t + 120_000));

        let t2 = t + 200_000;
        vm.note_command_sent(2, UiCommand::RefreshNow { kind: None }, t2);
        vm.note_command_result(
            2,
            Ok(UiValue::Refreshed {
                sensors_updated: true,
                weather_updated: true,
                weather_retry_after_secs: None,
            }),
            t2,
        );
        assert_eq!(vm.refresh_remaining_secs(t2), Some(300));
        assert_eq!(vm.toast().unwrap().message, "Data updated");

        // Sem localização: sensores atualizados, clima não; botão segue habilitado.
        let t3 = t2 + 400_000;
        vm.note_command_sent(3, UiCommand::RefreshNow { kind: None }, t3);
        vm.note_command_result(
            3,
            Ok(UiValue::Refreshed {
                sensors_updated: true,
                weather_updated: false,
                weather_retry_after_secs: None,
            }),
            t3,
        );
        assert_eq!(vm.refresh_remaining_secs(t3), None);
        assert!(vm.refresh_allowed(t3));
        assert!(vm.refresh_cooldown_until.is_none());
        assert_eq!(vm.toast().unwrap().message, "Data updated");
    }

    #[test]
    fn clear_and_remove_need_confirmation() {
        let mut snap = base_snapshot();
        snap.config.weather.location = LocationSetting::Manual {
            place: place("São Paulo"),
        };
        snap.helper = HelperStatus::Active {
            temp_c: 52.0,
            at_unix_ms: 1,
        };
        let mut vm = ViewModel::new(None, 0);
        vm.note_snapshot(&snap, 0);

        assert_eq!(vm.confirm_pending(), None);
        vm.request_clear_location();
        assert_eq!(vm.confirmation, Some(Confirmation::ClearLocation));
        vm.cancel_confirmation();
        assert_eq!(vm.confirmation, None);
        assert_eq!(vm.confirm_pending(), None);

        vm.request_clear_location();
        assert_eq!(vm.confirm_pending(), Some(UiCommand::ClearLocation));
        assert_eq!(vm.confirmation, None);

        vm.request_remove_helper();
        assert_eq!(vm.confirmation, Some(Confirmation::RemoveCpuHelper));
        assert_eq!(vm.confirm_pending(), Some(UiCommand::RemoveCpuHelper));
        assert_eq!(vm.confirmation, None);

        // Sem localização configurada e sem auxiliar ativo, não há confirmação.
        let mut other = base_snapshot();
        other.config.weather.location = LocationSetting::Unset;
        other.helper = HelperStatus::NotInstalled;
        let mut vm = ViewModel::new(None, 0);
        vm.note_snapshot(&other, 0);
        vm.request_clear_location();
        assert!(vm.confirmation.is_none());
        vm.request_remove_helper();
        assert!(vm.confirmation.is_none());
    }

    #[test]
    fn helper_state_maps_to_expected_copy_and_action() {
        type HelperCase<'a> = (
            HelperStatus,
            &'a str,
            HelperAction,
            Option<&'a str>,
            bool,
            bool,
        );
        let language = Language::English;
        let cases: Vec<HelperCase<'_>> = vec![
            (
                HelperStatus::NotInstalled,
                "Windows does not expose CPU temperature. The helper uses the signed PawnIO driver.",
                HelperAction::Activate,
                Some("Enable CPU reading"),
                false,
                false,
            ),
            (
                HelperStatus::Installing,
                "Installing…",
                HelperAction::None,
                None,
                true,
                false,
            ),
            (
                HelperStatus::Active {
                    temp_c: 52.0,
                    at_unix_ms: 10,
                },
                "CPU helper is running.",
                HelperAction::Remove,
                Some("Remove helper"),
                false,
                false,
            ),
            (
                HelperStatus::Removing,
                "Removing…",
                HelperAction::None,
                None,
                true,
                false,
            ),
            (
                HelperStatus::DriverMissing,
                "The PawnIO driver was not found. Install PawnIO and try again.",
                HelperAction::Retry,
                Some("Try again"),
                false,
                true,
            ),
            (
                HelperStatus::UnsupportedCpu,
                "This processor is not supported by the temperature helper.",
                HelperAction::Retry,
                Some("Try again"),
                false,
                false,
            ),
            (
                HelperStatus::Error {
                    code: 5,
                    message: "failed".to_string(),
                },
                "CPU helper error: The service started but did not publish a valid CPU reading. Restart Windows and check.",
                HelperAction::Retry,
                Some("Try again"),
                false,
                true,
            ),
            (
                HelperStatus::Cancelled,
                "Installation was cancelled.",
                HelperAction::Retry,
                Some("Try again"),
                false,
                true,
            ),
        ];
        for (status, message, action, label, busy, link) in cases {
            let copy = helper_copy(&status, language);
            assert_eq!(copy.message, message, "{status:?}");
            assert_eq!(copy.action, action, "{status:?}");
            assert_eq!(copy.action_label(language), label, "{status:?}");
            assert_eq!(copy.busy, busy, "{status:?}");
            assert_eq!(copy.show_pawnio_link, link, "{status:?}");
        }
        let zero_code = helper_copy(
            &HelperStatus::Error {
                code: 0,
                message: "Sem leitura da CPU".to_string(),
            },
            language,
        );
        assert_eq!(zero_code.message, "CPU helper error: No CPU reading");
        let pt_br = helper_copy(
            &HelperStatus::Error {
                code: 0,
                message: String::new(),
            },
            Language::PortugueseBrazil,
        );
        assert_eq!(
            pt_br.message,
            "Falha no auxiliar de CPU: Sem leitura da CPU"
        );
        assert_eq!(
            helper_copy(&HelperStatus::NotInstalled, language)
                .action
                .command(),
            Some(UiCommand::ActivateCpuHelper)
        );
        assert_eq!(
            helper_copy(
                &HelperStatus::Active {
                    temp_c: 50.0,
                    at_unix_ms: 1
                },
                language
            )
            .action
            .command(),
            Some(UiCommand::RemoveCpuHelper)
        );
    }

    #[test]
    fn pawnio_link_is_shown_only_for_applicable_helper_states() {
        let pawnio = AttributionLink {
            label: "Instalar PawnIO".to_string(),
            url: PAWNIO_URL.to_string(),
        };
        let links = vec![
            AttributionLink {
                label: "Abre Open-Meteo".to_string(),
                url: "https://open-meteo.com/".to_string(),
            },
            pawnio.clone(),
        ];
        assert!(is_pawnio_link(&pawnio));
        assert!(is_pawnio_link(&AttributionLink {
            label: "Módulos".to_string(),
            url: PAWNIO_MODULES_URL.to_string(),
        }));
        assert!(!is_pawnio_link(&links[0]));

        for applicable in [
            HelperStatus::DriverMissing,
            HelperStatus::Error {
                code: 7,
                message: "falhou".to_string(),
            },
            HelperStatus::Cancelled,
        ] {
            assert_eq!(
                pawnio_link(&links, &applicable),
                Some(&pawnio),
                "{applicable:?}"
            );
            assert!(
                helper_copy(&applicable, Language::English).show_pawnio_link,
                "{applicable:?}"
            );
        }
        for not_applicable in [
            HelperStatus::NotInstalled,
            HelperStatus::Installing,
            HelperStatus::Active {
                temp_c: 52.0,
                at_unix_ms: 1,
            },
            HelperStatus::Removing,
            HelperStatus::UnsupportedCpu,
        ] {
            assert!(
                pawnio_link(&links, &not_applicable).is_none(),
                "{not_applicable:?}"
            );
            assert!(
                !helper_copy(&not_applicable, Language::English).show_pawnio_link,
                "{not_applicable:?}"
            );
        }

        // A UI nunca inventa o link: sem link do PawnIO no snapshot, não há link.
        assert!(pawnio_link(&[], &HelperStatus::DriverMissing).is_none());
        assert!(pawnio_link(&links[..1], &HelperStatus::DriverMissing).is_none());
    }

    #[test]
    fn preview_empty_when_all_hidden() {
        let mut snap = base_snapshot();
        for kind in [
            IndicatorKind::Gpu,
            IndicatorKind::Cpu,
            IndicatorKind::Weather,
        ] {
            snap.config.indicators.set_visible(kind, false);
        }
        snap.indicators.clear();
        assert!(preview_items(&snap).is_empty());
        assert_eq!(
            preview_empty_text(Language::English),
            "No visible indicators"
        );
        assert_eq!(
            preview_empty_text(Language::PortugueseBrazil),
            "Nenhum indicador visível"
        );

        let mut snap = base_snapshot();
        snap.config.indicators.order = vec![
            IndicatorKind::Weather,
            IndicatorKind::Gpu,
            IndicatorKind::Cpu,
        ];
        snap.config
            .indicators
            .set_visible(IndicatorKind::Cpu, false);
        snap.indicators = vec![
            IndicatorView {
                kind: IndicatorKind::Gpu,
                icon: IconKind::Gpu,
                text: "45°".to_string(),
                detail: "GPU 45 °C".to_string(),
                state: IndicatorState::Ok,
            },
            IndicatorView {
                kind: IndicatorKind::Cpu,
                icon: IconKind::Cpu,
                text: "52°".to_string(),
                detail: "CPU 52 °C".to_string(),
                state: IndicatorState::Ok,
            },
            IndicatorView {
                kind: IndicatorKind::Weather,
                icon: IconKind::Weather(WeatherIcon::ClearDay),
                text: "28°".to_string(),
                detail: "Céu limpo · 28 °C".to_string(),
                state: IndicatorState::Ok,
            },
        ];
        let kinds: Vec<IndicatorKind> = preview_items(&snap).into_iter().map(|v| v.kind).collect();
        assert_eq!(kinds, vec![IndicatorKind::Weather, IndicatorKind::Gpu]);
        assert_eq!(
            preview_items(&snap)
                .iter()
                .map(|v| v.text.as_str())
                .collect::<Vec<_>>(),
            vec!["28°", "45°"]
        );
    }

    #[test]
    fn control_key_maps_set_monitor() {
        let command = UiCommand::SetMonitor {
            monitor: monitor_core::config::MonitorChoice::Specific {
                device: "\\\\.\\DISPLAY2".to_string(),
            },
        };
        assert_eq!(control_key(&command), ControlKey::Monitor);

        let mut vm = ViewModel::new(None, 0);
        vm.note_command_sent(1, command, 0);
        assert!(vm.is_pending(&ControlKey::Monitor));
        vm.note_command_result(1, Ok(UiValue::None), 10);
        assert!(!vm.is_pending(&ControlKey::Monitor));
    }

    #[test]
    fn icon_commands_use_their_own_pending_keys() {
        let mut vm = ViewModel::new(None, 0);
        let cases = [
            (
                UiCommand::SetGpuIcon {
                    icon: GpuIconChoice::Fan,
                },
                ControlKey::GpuIcon,
            ),
            (
                UiCommand::SetCpuIcon {
                    icon: CpuIconChoice::Circuit,
                },
                ControlKey::CpuIcon,
            ),
            (
                UiCommand::SetWeatherIcon {
                    mode: WeatherIconChoice::None,
                },
                ControlKey::WeatherIcon,
            ),
        ];
        for (index, (command, key)) in cases.into_iter().enumerate() {
            let id = index as u64 + 1;
            assert_eq!(control_key(&command), key);
            vm.note_command_sent(id, command, 0);
            assert!(vm.is_pending(&key));
            assert!(!vm.is_pending(&ControlKey::GpuIcon) || key == ControlKey::GpuIcon);
            assert!(!vm.is_pending(&ControlKey::CpuIcon) || key == ControlKey::CpuIcon);
            assert!(!vm.is_pending(&ControlKey::WeatherIcon) || key == ControlKey::WeatherIcon);
            assert!(!vm.is_pending(&ControlKey::Theme));
            vm.note_command_result(id, Ok(UiValue::None), 10);
            assert!(!vm.is_pending(&key));
        }
    }

    #[test]
    fn weather_status_uses_freshness_and_age() {
        let mut weather = base_snapshot().weather;
        weather.temp_c = Some(28.0);
        weather.updated_at_unix = Some(1_000);
        weather.freshness = Freshness::Fresh;
        assert_eq!(
            weather_status(&weather, 1_200),
            WeatherStatus::UpdatedAt(1_000)
        );

        weather.freshness = Freshness::Stale;
        assert_eq!(
            weather_status(&weather, 7_300),
            WeatherStatus::Stale { age_secs: 6_300 }
        );
        assert_eq!(format_stale_age(Language::English, 6_300), "1 h ago");
        assert_eq!(format_stale_age(Language::English, 120), "2 min ago");
        assert_eq!(
            format_stale_age(Language::English, 30),
            "less than 1 min ago"
        );
        assert_eq!(
            format_stale_age(Language::PortugueseBrazil, 6_300),
            "há 1 h"
        );
        assert_eq!(
            format_stale_age(Language::PortugueseBrazil, 120),
            "há 2 min"
        );
        assert_eq!(
            format_stale_age(Language::PortugueseBrazil, 30),
            "há menos de 1 min"
        );

        weather.freshness = Freshness::Missing;
        weather.updated_at_unix = None;
        assert_eq!(weather_status(&weather, 7_300), WeatherStatus::Missing);
    }

    #[test]
    fn language_switch_updates_view_model_copy_and_pending_key() {
        let mut vm = ViewModel::new(None, 0);
        let mut snap = base_snapshot();
        vm.note_snapshot(&snap, 0);
        assert_eq!(vm.language, Language::English);

        snap.config.language = Language::PortugueseBrazil;
        snap.config_load_status = ConfigLoadStatus::FromBackup;
        snap.save_status = SaveStatus::Saved { at_unix_ms: 123 };
        vm.note_snapshot(&snap, 10);
        assert_eq!(vm.language, Language::PortugueseBrazil);
        assert_eq!(
            vm.load_warning.as_deref(),
            Some("A configuração foi recuperada do arquivo de backup.")
        );
        assert_eq!(vm.toast().unwrap().message, "Salvo");

        let command = UiCommand::SetLanguage {
            language: Language::English,
        };
        assert_eq!(control_key(&command), ControlKey::Language);
        vm.note_command_sent(1, command, 20);
        assert!(vm.is_pending(&ControlKey::Language));
        vm.note_command_result(1, Ok(UiValue::None), 30);
        assert!(!vm.is_pending(&ControlKey::Language));
    }
}
