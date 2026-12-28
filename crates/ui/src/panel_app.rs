//! `PanelApp`: entidade raiz do painel GPUI, janela, temas, atalhos e ciclo de vida.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Div, FocusHandle, KeyBinding, KeyDownEvent,
    QuitMode, Render, Role, SharedString, Stateful, Subscription, TitlebarOptions, Window,
    WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowOptions, actions, div, px,
    size,
};
use monitor_core::config::{Language, LocationSetting, Theme, TrayMode};
use monitor_core::domain::PlacementMode;
use monitor_core::ui_ipc::{AppSnapshot, PanelTab, UiCommand};

use crate::assets::Assets;
use crate::i18n::t;
use crate::pipe_client::{ClientEvent, PanelClient};
use crate::theme::{Palette, high_contrast_active};
use crate::view_model::{ControlKey, LocationChoice, ViewModel, control_key};
use crate::views;
use crate::widgets::tabs::tab_label;
use crate::widgets::text_input::{TextInput, TextInputEvent};
use crate::widgets::{
    FONT_FAMILY, is_activate_key, is_left_key, is_right_key, tabs, titlebar, toast,
};

actions!(
    panel_app,
    [
        TabNext,
        TabPrev,
        ClosePanel,
        RefreshShortcut,
        ShortcutPanel,
        ShortcutClimate,
        ShortcutSystem
    ]
);

const WINDOW_WIDTH: f32 = 600.0;
const WINDOW_HEIGHT: f32 = 680.0;
const WINDOW_MIN_WIDTH: f32 = 520.0;
const WINDOW_MIN_HEIGHT: f32 = 560.0;
const WINDOW_TITLE: &str = "Monitor de Barra";

pub(crate) fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", TabNext, None),
        KeyBinding::new("shift-tab", TabPrev, None),
        KeyBinding::new("escape", ClosePanel, None),
        KeyBinding::new("f5", RefreshShortcut, None),
        KeyBinding::new("ctrl-1", ShortcutPanel, None),
        KeyBinding::new("ctrl-2", ShortcutClimate, None),
        KeyBinding::new("ctrl-3", ShortcutSystem, None),
    ]);
    cx.bind_keys(crate::widgets::text_input::key_bindings());
}

pub struct PanelApp {
    pub snapshot: Option<AppSnapshot>,
    pub active_tab: PanelTab,
    pub view: ViewModel,
    pub client: PanelClient,
    pub window_active: bool,
    pub(crate) palette: Palette,
    appearance: WindowAppearance,
    high_contrast: bool,
    pub(crate) search_input: gpui::Entity<TextInput>,
    root_focus: FocusHandle,
    handles: HashMap<String, FocusHandle>,
    pub(crate) show_privacy: bool,
    last_location: Option<LocationSetting>,
    _subscriptions: Vec<Subscription>,
}

impl PanelApp {
    pub fn new(
        initial_tab: Option<PanelTab>,
        client: PanelClient,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let now_ms = unix_now_ms();
        let view = ViewModel::new(initial_tab, now_ms);
        let active_tab = view.active_tab;
        let high_contrast = high_contrast_active();
        let appearance = window.appearance();
        let palette = Palette::resolve(Theme::System, appearance, high_contrast);
        let root_focus = cx.focus_handle();
        let default_language = Language::default();
        let s = t(default_language);
        let search_input =
            cx.new(|cx| TextInput::new(s.search_placeholder, s.search_field_label, &palette, cx));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe(
            &search_input,
            |this, _input, event: &TextInputEvent, cx| match event {
                TextInputEvent::Changed(text) => this.on_search_changed(text.clone(), cx),
                TextInputEvent::Submitted => this.on_search_submitted(cx),
            },
        ));
        subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| {
            this.appearance = window.appearance();
            this.refresh_palette(cx);
            cx.notify();
        }));
        subscriptions.push(cx.observe_window_activation(window, |this, window, cx| {
            this.window_active = window.is_window_active();
            cx.notify();
        }));
        // Quando o controle focado sai da árvore (troca de aba, botão que fica
        // pendente/desabilitado ou some após um snapshot), o foco volta à raiz
        // para Tab/Esc/F5/Ctrl+1/2/3 continuarem funcionando.
        subscriptions.push(cx.on_focus_lost(window, |this, window, cx| {
            window.focus(&this.root_focus, cx);
        }));

        let events = client.events();
        let event_task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let result =
                    this.update_in(cx, |app, window, cx| app.on_client_event(event, window, cx));
                match result {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        });
        event_task.detach();

        let tick_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let result = this.update_in(cx, |app, _window, cx| {
                    let active =
                        app.view.refresh_cooldown_until.is_some() || app.view.toast.is_some();
                    let changed = app.view.tick(unix_now_ms());
                    if active || changed {
                        cx.notify();
                    }
                });
                if result.is_err() {
                    break;
                }
            }
        });
        tick_task.detach();

        // Minimização forçada pelo shell (Win+D): fecha a janela e encerra o processo.
        let minimize_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let result = this.update_in(cx, |_app, window, _cx| {
                    if window_is_minimized(window) {
                        window.remove_window();
                        true
                    } else {
                        false
                    }
                });
                match result {
                    Ok(true) | Err(_) => break,
                    Ok(false) => {}
                }
            }
        });
        minimize_task.detach();

        window.focus(&root_focus, cx);
        window.activate_window();

        Self {
            snapshot: None,
            active_tab,
            view,
            client,
            window_active: window.is_window_active(),
            palette,
            appearance,
            high_contrast,
            search_input,
            root_focus,
            handles: HashMap::new(),
            show_privacy: false,
            last_location: None,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn now_ms(&self) -> i64 {
        unix_now_ms()
    }

    pub(crate) fn handle(&mut self, key: impl Into<String>, cx: &mut Context<Self>) -> FocusHandle {
        let key = key.into();
        self.handles
            .entry(key)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    fn refresh_palette(&mut self, cx: &mut Context<Self>) {
        let theme = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.config.theme)
            .unwrap_or(Theme::System);
        let palette = Palette::resolve(theme, self.appearance, self.high_contrast);
        self.palette = palette;
        self.search_input
            .update(cx, |input, cx| input.update_theme(&palette, cx));
    }

    fn select_tab(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        self.view.set_tab(tab);
        self.active_tab = tab;
        cx.notify();
    }

    pub(crate) fn choose_location(&mut self, choice: LocationChoice, cx: &mut Context<Self>) {
        self.view.choose_location(choice);
        cx.notify();
    }

    pub(crate) fn request_clear_location(&mut self, cx: &mut Context<Self>) {
        self.view.request_clear_location();
        cx.notify();
    }

    pub(crate) fn request_remove_helper(&mut self, cx: &mut Context<Self>) {
        self.view.request_remove_helper();
        cx.notify();
    }

    pub(crate) fn cancel_confirmation(&mut self, cx: &mut Context<Self>) {
        self.view.cancel_confirmation();
        cx.notify();
    }

    pub(crate) fn confirm_pending(&mut self, cx: &mut Context<Self>) {
        if let Some(command) = self.view.confirm_pending() {
            self.dispatch_command(command, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn dispatch_command(&mut self, command: UiCommand, cx: &mut Context<Self>) {
        let is_search = matches!(command, UiCommand::SearchPlaces { .. });
        if !is_search && self.view.is_pending(&control_key(&command)) {
            return;
        }
        let now = unix_now_ms();
        let id = self.client.send(command.clone());
        self.view.note_command_sent(id, command, now);
        cx.notify();
    }

    pub(crate) fn wire_action<F>(
        &mut self,
        el: Stateful<Div>,
        disabled: bool,
        action: F,
        cx: &mut Context<Self>,
    ) -> Stateful<Div>
    where
        F: Fn(&mut Self, &mut Context<Self>) + 'static,
    {
        if disabled {
            return el;
        }
        let action = Rc::new(action);
        let click_action = Rc::clone(&action);
        let key_action = action;
        el.on_click(cx.listener(move |this, _event, _window, cx| {
            click_action(this, cx);
        }))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _window, cx| {
            if is_activate_key(event) {
                key_action(this, cx);
            }
        }))
    }

    pub(crate) fn wire_command(
        &mut self,
        el: Stateful<Div>,
        disabled: bool,
        command: UiCommand,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.wire_action(
            el,
            disabled,
            move |this, cx| this.dispatch_command(command.clone(), cx),
            cx,
        )
    }

    pub(crate) fn wire_arrow_nav<F>(
        &mut self,
        el: Stateful<Div>,
        disabled: bool,
        handles: Vec<FocusHandle>,
        on_select: F,
        cx: &mut Context<Self>,
    ) -> Stateful<Div>
    where
        F: Fn(&mut Self, usize, &mut Context<Self>) + 'static,
    {
        if disabled || handles.len() < 2 {
            return el;
        }
        let on_select = Rc::new(on_select);
        el.on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            if event.is_held {
                return;
            }
            let target = if is_left_key(event) {
                handles
                    .iter()
                    .position(|handle| handle.is_focused(window))
                    .and_then(|index| index.checked_sub(1))
            } else if is_right_key(event) {
                handles
                    .iter()
                    .position(|handle| handle.is_focused(window))
                    .and_then(|index| {
                        let next = index + 1;
                        (next < handles.len()).then_some(next)
                    })
            } else {
                None
            };
            if let Some(target) = target {
                window.focus(&handles[target], cx);
                on_select(this, target, cx);
            }
        }))
    }

    fn on_search_changed(&mut self, text: String, cx: &mut Context<Self>) {
        let now = unix_now_ms();
        self.view.on_search_text_changed(text, now);
        if let Some(remaining_ms) = self.view.search_debounce_remaining_ms(now) {
            cx.spawn(async move |this, cx| {
                if remaining_ms > 0 {
                    cx.background_executor()
                        .timer(Duration::from_millis(remaining_ms))
                        .await;
                }
                let _ = this.update(cx, |app, cx| app.flush_due_search(cx));
            })
            .detach();
        }
        cx.notify();
    }

    fn flush_due_search(&mut self, cx: &mut Context<Self>) {
        let now = unix_now_ms();
        if let Some(query) = self.view.take_search_request(now) {
            self.dispatch_command(UiCommand::SearchPlaces { query }, cx);
        }
    }

    fn on_search_submitted(&mut self, cx: &mut Context<Self>) {
        if let Some(place) = self.view.search_selected_place() {
            self.dispatch_command(UiCommand::SetManualLocation { place }, cx);
        }
    }

    fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.is_held
            || self.active_tab != PanelTab::Climate
            || self.view.location_choice != LocationChoice::Manual
        {
            return;
        }
        let Some(focused) = window.focused(cx) else {
            return;
        };
        let input_handle = self.search_input.read(cx).focus_handle().clone();
        if focused != input_handle {
            return;
        }
        match event.keystroke.key.as_str() {
            "down" => {
                self.view.search_select_next();
                cx.notify();
            }
            "up" => {
                self.view.search_select_prev();
                cx.notify();
            }
            _ => {}
        }
    }

    fn on_client_event(
        &mut self,
        event: ClientEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ClientEvent::Snapshot(snapshot) => {
                self.apply_snapshot(snapshot, window, cx);
                false
            }
            ClientEvent::Result { id, result } => {
                self.view.note_command_result(id, result, unix_now_ms());
                cx.notify();
                false
            }
            ClientEvent::Focus => {
                window.activate_window();
                cx.activate(true);
                false
            }
            ClientEvent::Disconnected => {
                window.remove_window();
                true
            }
        }
    }

    fn apply_snapshot(
        &mut self,
        snapshot: AppSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = unix_now_ms();
        let new_location = snapshot.config.weather.location.clone();
        let old_language = self.snapshot.as_ref().map(|old| old.config.language);
        let language_changed = old_language != Some(snapshot.config.language);
        let location_changed =
            self.last_location.is_some() && self.last_location.as_ref() != Some(&new_location);
        self.view.note_snapshot(&snapshot, now);
        self.active_tab = self.view.active_tab;
        if location_changed {
            self.view.reset_search();
            self.search_input
                .update(cx, |input, cx| input.reset(window, cx));
        }
        if language_changed {
            let s = t(snapshot.config.language);
            let placeholder = s.search_placeholder;
            let aria_label = s.search_field_label;
            self.search_input.update(cx, |input, cx| {
                input.update_copy(placeholder, aria_label, cx);
            });
        }
        self.last_location = Some(new_location);
        self.snapshot = Some(snapshot);
        self.refresh_palette(cx);
        self.window_active = window.is_window_active();
        cx.notify();
    }

    fn on_tab_next(&mut self, _: &TabNext, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_next(cx);
    }

    fn on_tab_prev(&mut self, _: &TabPrev, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_prev(cx);
    }

    fn on_close(&mut self, _: &ClosePanel, window: &mut Window, _cx: &mut Context<Self>) {
        window.remove_window();
    }

    fn on_refresh_shortcut(
        &mut self,
        _: &RefreshShortcut,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // F5 sempre pede RefreshNow(None): o coordenador atualiza os sensores e
        // respeita o descanso do clima, devolvendo o tempo restante se for o caso.
        if self.snapshot.is_some() && !self.view.is_pending(&ControlKey::RefreshNow) {
            self.dispatch_command(UiCommand::RefreshNow { kind: None }, cx);
        }
    }

    fn on_shortcut_panel(&mut self, _: &ShortcutPanel, _w: &mut Window, cx: &mut Context<Self>) {
        self.select_tab(PanelTab::Panel, cx);
    }

    fn on_shortcut_climate(
        &mut self,
        _: &ShortcutClimate,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_tab(PanelTab::Climate, cx);
    }

    fn on_shortcut_system(&mut self, _: &ShortcutSystem, _w: &mut Window, cx: &mut Context<Self>) {
        self.select_tab(PanelTab::System, cx);
    }

    fn banner_elements(&self, snapshot: &AppSnapshot) -> Vec<AnyElement> {
        let palette = &self.palette;
        let s = t(snapshot.config.language);
        let mut banners: Vec<AnyElement> = Vec::new();

        if snapshot.placement_mode == PlacementMode::Hidden
            && snapshot.config.tray.mode == TrayMode::TaskbarPreferred
        {
            banners.push(
                views::info_banner("banner-placement", s.banner_fallback, palette)
                    .into_any_element(),
            );
        }
        if let Some(warning) = &self.view.load_warning {
            banners.push(
                views::info_banner("banner-load", warning.clone(), palette).into_any_element(),
            );
        }
        if let Some(message) = &self.view.save_error {
            banners.push(
                views::error_banner(
                    "banner-save",
                    format!("{}{}", s.save_error_prefix, message),
                    palette,
                )
                .into_any_element(),
            );
        }
        if let Some(error) = &self.view.command_error {
            let duplicate = self
                .view
                .save_error
                .as_deref()
                .is_some_and(|message| message == error.message);
            if !duplicate {
                banners.push(
                    views::error_banner("banner-command", error.message.clone(), palette)
                        .into_any_element(),
                );
            }
        }
        banners
    }

    fn render_tabs(
        &mut self,
        language: Language,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let palette = self.palette;
        let tabs_order = [PanelTab::Panel, PanelTab::Climate, PanelTab::System];
        let tab_focus: Vec<FocusHandle> = tabs_order
            .iter()
            .map(|tab| self.handle(format!("tab-{}", tab.as_arg()), cx))
            .collect();
        let mut tab_elements = Vec::with_capacity(3);

        for (index, tab) in tabs_order.iter().copied().enumerate() {
            let focus = tab_focus[index].clone();
            let selected = self.active_tab == tab;
            let button = tabs::tab_button(
                tab,
                language,
                selected,
                &palette,
                &focus,
                focus.is_focused(window),
            );
            let button = button.on_click(cx.listener(move |this, _event, _window, cx| {
                this.select_tab(tab, cx);
            }));
            let focus_list = tab_focus.clone();
            let button =
                button.on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if event.is_held {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "left" | "right" => {
                            let target = if event.keystroke.key == "left" {
                                (index + tabs_order.len() - 1) % tabs_order.len()
                            } else {
                                (index + 1) % tabs_order.len()
                            };
                            window.focus(&focus_list[target], cx);
                            this.select_tab(tabs_order[target], cx);
                        }
                        "enter" | "space" | " " => this.select_tab(tab, cx),
                        _ => {}
                    }
                }));
            tab_elements.push(button.into_any_element());
        }

        div()
            .id("tab-bar")
            .role(Role::TabList)
            .aria_label(t(language).tab_bar_aria)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .px(px(24.0))
            .h(px(44.0))
            .flex_none()
            .border_b_1()
            .border_color(palette.border)
            .children(tab_elements)
    }
}

fn window_is_minimized(window: &Window) -> bool {
    use raw_window_handle::RawWindowHandle;
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowRect, IsIconic, WindowFromPoint,
    };

    let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return false;
    };
    let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);

    unsafe {
        if IsIconic(hwnd).as_bool() {
            return true;
        }
        // Win+D / "Mostrar área de trabalho": com `is_minimizable: false` (sem WS_MINIMIZEBOX)
        // o shell pode elevar a área de trabalho acima da janela sem marcar SW_MINIMIZE.
        // Só fecha quando o desktop está em primeiro plano E cobre o centro da nossa janela;
        // clicar no desktop ao lado do painel não fecha.
        let foreground = GetForegroundWindow();
        if foreground.0.is_null() || !is_desktop_window(foreground) {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        let center = POINT {
            x: (rect.left + rect.right) / 2,
            y: (rect.top + rect.bottom) / 2,
        };
        let at = WindowFromPoint(center);
        if at.0.is_null() {
            return false;
        }
        let root = GetAncestor(at, GA_ROOT);
        root != hwnd && is_desktop_window(root)
    }
}

unsafe fn is_desktop_window(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buffer = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if len <= 0 {
        return false;
    }
    let class = String::from_utf16_lossy(&buffer[..len as usize]);
    class.eq_ignore_ascii_case("Progman") || class.eq_ignore_ascii_case("WorkerW")
}

impl Render for PanelApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let snapshot = self.snapshot.clone();
        let active_tab = self.active_tab;
        let language = snapshot
            .as_ref()
            .map(|snapshot| snapshot.config.language)
            .unwrap_or_default();

        let tabs_bar = self.render_tabs(language, window, cx);

        let mut body = div().flex().flex_col().flex_1().min_h_0().w_full();
        if let Some(snapshot) = snapshot.as_ref() {
            let banners = self.banner_elements(snapshot);
            if !banners.is_empty() {
                body = body.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .px(px(24.0))
                        .pt(px(16.0))
                        .children(banners),
                );
            }
            let content: AnyElement = match active_tab {
                PanelTab::Panel => views::panel::render(self, snapshot, window, &palette, cx),
                PanelTab::Climate => views::climate::render(self, snapshot, window, &palette, cx),
                PanelTab::System => views::system::render(self, snapshot, window, &palette, cx),
            };
            body = body.child(
                div()
                    .id("tab-content")
                    .accessibility_id("tab-content")
                    .role(Role::TabPanel)
                    .aria_label(tab_label(active_tab, language))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .px(px(24.0))
                            .pt(px(16.0))
                            .pb(px(24.0))
                            .child(content),
                    ),
            );
        } else {
            body = body.child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(FONT_FAMILY)
                    .text_size(px(14.0))
                    .text_color(palette.text_secondary)
                    .child(t(language).connecting),
            );
        }

        let mut root = div()
            .id("panel-root")
            .accessibility_id("panel-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(palette.background)
            .text_color(palette.text)
            .font_family(FONT_FAMILY)
            .text_size(px(14.0))
            .track_focus(&self.root_focus)
            .on_action(cx.listener(Self::on_tab_next))
            .on_action(cx.listener(Self::on_tab_prev))
            .on_action(cx.listener(Self::on_close))
            .on_action(cx.listener(Self::on_refresh_shortcut))
            .on_action(cx.listener(Self::on_shortcut_panel))
            .on_action(cx.listener(Self::on_shortcut_climate))
            .on_action(cx.listener(Self::on_shortcut_system))
            .on_key_down(cx.listener(Self::on_root_key_down))
            .child(titlebar::titlebar(&palette, language, |window, _cx| {
                window.remove_window();
            }))
            .child(tabs_bar)
            .child(body);

        if let Some(toast_message) = self.view.toast() {
            root = root.child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(16.0))
                    .flex()
                    .justify_start()
                    .pl(px(24.0))
                    .child(toast::toast(toast_message, &palette)),
            );
        }

        root
    }
}

/// Abre a janela do painel e roda o `Application` do GPUI (um por processo).
pub fn run(initial_tab: Option<PanelTab>, client: PanelClient) {
    gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            bind_keys(cx);
            let (width, height) = {
                let visible = cx.primary_display().map(|display| display.visible_bounds());
                match visible {
                    Some(bounds) => {
                        let avail_w = bounds.size.width.as_f32();
                        let avail_h = bounds.size.height.as_f32();
                        let width = WINDOW_WIDTH.min(avail_w.max(WINDOW_MIN_WIDTH));
                        let height = WINDOW_HEIGHT.min((avail_h - 48.0).max(WINDOW_MIN_HEIGHT));
                        (width, height)
                    }
                    None => (WINDOW_WIDTH, WINDOW_HEIGHT),
                }
            };
            let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::from(WINDOW_TITLE)),
                    appears_transparent: true,
                    ..Default::default()
                }),
                is_minimizable: false,
                is_resizable: true,
                window_min_size: Some(size(px(WINDOW_MIN_WIDTH), px(WINDOW_MIN_HEIGHT))),
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            };
            let opening = cx.open_window(options, move |window, cx| {
                cx.new(|cx| PanelApp::new(initial_tab, client, window, cx))
            });
            cx.spawn(async move |cx: &mut gpui::AsyncApp| match opening.await {
                Ok(_window) => {
                    cx.update(|cx| cx.activate(true));
                }
                Err(error) => {
                    eprintln!("monitor-de-barra-ui: falha ao abrir a janela: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}
