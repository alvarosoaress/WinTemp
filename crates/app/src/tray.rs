//! Bandeja nativa: ícone principal, ícones numéricos de fallback, ícone único e
//! menu de contexto com `Shell_NotifyIconW` + `TrackPopupMenuEx`.
//!
//! As regras puras (`reconcile_plan`, `menu_entries`, `map_menu_selection`,
//! `left_click_command`) não tocam no Windows; o estado nativo (`Tray`) vive na
//! thread de controle e só é atualizado pelo último `AppSnapshot`.

use std::collections::{BTreeMap, BTreeSet};
use std::mem::size_of;
use std::ptr::without_provenance;

use monitor_core::config::{Config, FallbackIconMode, Language, TrayMode};
use monitor_core::domain::{
    IndicatorKind, IndicatorState, IndicatorView, PlacementMode, UNAVAILABLE_TEXT,
};
use monitor_core::i18n::strings;
use monitor_core::ui_ipc::{AppSnapshot, PanelTab};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFY_ICON_DATA_FLAGS,
    NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, IDI_APPLICATION,
    LoadIconW, MF_BYCOMMAND, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, PostMessageW,
    SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
};
use windows::core::PCWSTR;

use crate::control::WM_APP_TRAY;
use crate::render::tray_icon::{
    OwnedIcon, hicon_from_bgra, render_numeric_icon, render_single_icon,
};

/// Lado em pixels dos ícones da bandeja (32×32; 48×48 também é suportado pelo render).
pub const TRAY_ICON_SIZE: u32 = 32;
/// Limite de caracteres da dica da bandeja.
pub const TOOLTIP_MAX_CHARS: usize = 120;

pub const MENU_ID_OPEN: usize = 1;
pub const MENU_ID_GPU: usize = 2;
pub const MENU_ID_CPU: usize = 3;
pub const MENU_ID_CLIMA: usize = 4;
pub const MENU_ID_REFRESH: usize = 5;
pub const MENU_ID_EXIT: usize = 6;

const ICON_RESOURCE_ID: usize = 1;
const MAIN_TOOLTIP: &str = "Monitor de Barra";

/// Identificador estável (1..=5) de cada ícone da bandeja.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TrayIconId {
    Main,
    Gpu,
    Cpu,
    Weather,
    Single,
}

impl TrayIconId {
    /// ID estável usado em `NOTIFYICONDATAW.uID`.
    pub fn uid(self) -> u32 {
        match self {
            Self::Main => 1,
            Self::Gpu => 2,
            Self::Cpu => 3,
            Self::Weather => 4,
            Self::Single => 5,
        }
    }

    /// Converte um `uID` de volta para o identificador estável.
    pub fn from_uid(uid: u32) -> Option<Self> {
        match uid {
            1 => Some(Self::Main),
            2 => Some(Self::Gpu),
            3 => Some(Self::Cpu),
            4 => Some(Self::Weather),
            5 => Some(Self::Single),
            _ => None,
        }
    }

    /// Identificador do ícone numérico de um indicador.
    pub fn from_indicator(kind: IndicatorKind) -> Self {
        match kind {
            IndicatorKind::Gpu => Self::Gpu,
            IndicatorKind::Cpu => Self::Cpu,
            IndicatorKind::Weather => Self::Weather,
        }
    }
}

/// Conteúdo desenhado no ícone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrayIconKind {
    Main,
    Numeric(IndicatorKind),
    Single,
}

/// Um ícone do plano da bandeja.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayIconSpec {
    pub id: TrayIconId,
    pub kind: TrayIconKind,
    pub tooltip: String,
}

/// Plano completo da bandeja para um snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrayPlan {
    pub icons: Vec<TrayIconSpec>,
}

/// Ações pedidas pelo usuário na bandeja e repassadas ao coordenador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    /// `None` = abertura padrão (o painel decide: Clima na primeira execução, Painel depois);
    /// `Some(tab)` = aba explícita.
    OpenSettings(Option<PanelTab>),
    RefreshNow,
    SetIndicatorVisible(IndicatorKind, bool),
    Quit,
}

/// Item do menu nativo (descrição pura, testável sem Win32).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayMenuEntry {
    Item {
        id: usize,
        label: &'static str,
        checked: Option<bool>,
    },
    Separator,
}

/// Garante o limite de 120 caracteres da dica, cortando em limite de caractere.
pub fn truncate_tooltip(text: &str) -> String {
    if text.chars().count() <= TOOLTIP_MAX_CHARS {
        return text.to_string();
    }
    let mut result: String = text.chars().take(TOOLTIP_MAX_CHARS - 1).collect();
    result.push('…');
    result
}

fn label_for(kind: IndicatorKind, language: Language) -> &'static str {
    match kind {
        IndicatorKind::Gpu => "GPU",
        IndicatorKind::Cpu => "CPU",
        IndicatorKind::Weather => strings(language).weather,
    }
}

fn is_available(state: IndicatorState) -> bool {
    matches!(state, IndicatorState::Ok | IndicatorState::Stale)
}

fn full_value_text(view: &IndicatorView) -> String {
    let text = view.text.trim();
    if text.is_empty() {
        return UNAVAILABLE_TEXT.to_string();
    }
    match text.strip_suffix('°') {
        Some(number) if !number.is_empty() => format!("{number} °C"),
        _ => text.to_string(),
    }
}

/// Dica de um ícone numérico: valor completo quando há leitura; `—` e motivo quando não.
pub fn numeric_tooltip(view: &IndicatorView, language: Language) -> String {
    let label = label_for(view.kind, language);
    let detail = view.detail.trim();
    let raw = if is_available(view.state) {
        let full = full_value_text(view);
        if view.kind == IndicatorKind::Weather {
            if detail.is_empty() {
                format!("{label} {full}")
            } else if detail.contains("°C") {
                format!("{label}: {detail}")
            } else {
                format!("{label} {full} · {detail}")
            }
        } else if detail.starts_with(label) && detail.contains("°C") {
            detail.to_string()
        } else if detail.is_empty() {
            format!("{label} {full}")
        } else {
            format!("{label} {full} · {detail}")
        }
    } else {
        let unavailable = format!("{label} {UNAVAILABLE_TEXT}");
        if detail.is_empty() {
            unavailable
        } else {
            format!("{unavailable} · {detail}")
        }
    };
    truncate_tooltip(&raw)
}

/// Dica do ícone único: `GPU 45° · CPU 52° · Clima 28°`.
///
/// Indicadores fora de `Ok` mantêm o estado/motivo (ex.: `CPU — · Auxiliar não
/// instalado`, clima `Desatualizado`/`Muito desatualizado`) em vez de mostrar só o
/// número como se fosse leitura atual.
pub fn summary_tooltip(views: &[&IndicatorView], language: Language) -> String {
    let parts: Vec<String> = views
        .iter()
        .map(|view| {
            let label = label_for(view.kind, language);
            let text = view.text.trim();
            let value = if text.is_empty() {
                UNAVAILABLE_TEXT
            } else {
                text
            };
            let detail = view.detail.trim();
            if view.state == IndicatorState::Ok || detail.is_empty() {
                return format!("{label} {value}");
            }
            if view.kind == IndicatorKind::Weather && detail.contains("°C") {
                // A descrição do clima já traz condição, temperatura e frescor.
                format!("{label}: {detail}")
            } else if detail.starts_with(label) {
                detail.to_string()
            } else {
                format!("{label} {value} · {detail}")
            }
        })
        .collect();
    truncate_tooltip(&parts.join(" · "))
}

fn main_spec() -> TrayIconSpec {
    TrayIconSpec {
        id: TrayIconId::Main,
        kind: TrayIconKind::Main,
        tooltip: MAIN_TOOLTIP.to_string(),
    }
}

/// Calcula o plano de ícones da bandeja para o snapshot atual.
///
/// - `TaskbarPreferred` com a faixa visível (`Full`/`Compact`): só o ícone principal.
/// - Fallback (faixa `Hidden` ou `TrayOnly`): ícones numéricos dos indicadores
///   visíveis; `fallback_icon_mode = Single` usa um único ícone com o resumo.
/// - Nenhum indicador visível: ícone principal, que dá acesso ao painel e ao menu.
/// - `TrayOnly` sempre usa o fallback, mesmo que a colocação reportada seja visível.
pub fn reconcile_plan(
    config: &Config,
    placement: PlacementMode,
    indicators: &[IndicatorView],
) -> TrayPlan {
    let fallback = config.tray.mode == TrayMode::TrayOnly || placement == PlacementMode::Hidden;
    if !fallback {
        return TrayPlan {
            icons: vec![main_spec()],
        };
    }
    let visible: Vec<&IndicatorView> = config
        .indicators
        .visible_in_order()
        .into_iter()
        .filter_map(|kind| indicators.iter().find(|view| view.kind == kind))
        .collect();
    if visible.is_empty() {
        return TrayPlan {
            icons: vec![main_spec()],
        };
    }
    match config.tray.fallback_icon_mode {
        FallbackIconMode::Single => TrayPlan {
            icons: vec![TrayIconSpec {
                id: TrayIconId::Single,
                kind: TrayIconKind::Single,
                tooltip: summary_tooltip(&visible, config.language),
            }],
        },
        FallbackIconMode::Numeric => TrayPlan {
            icons: visible
                .iter()
                .map(|view| TrayIconSpec {
                    id: TrayIconId::from_indicator(view.kind),
                    kind: TrayIconKind::Numeric(view.kind),
                    tooltip: numeric_tooltip(view, config.language),
                })
                .collect(),
        },
    }
}

/// Itens do menu de contexto na ordem fixa: configurações, GPU/CPU/Clima marcáveis,
/// separador, atualizar agora e sair.
pub fn menu_entries(
    gpu_visible: bool,
    cpu_visible: bool,
    weather_visible: bool,
    language: Language,
) -> Vec<TrayMenuEntry> {
    let t = strings(language);
    vec![
        TrayMenuEntry::Item {
            id: MENU_ID_OPEN,
            label: t.open_settings,
            checked: None,
        },
        TrayMenuEntry::Item {
            id: MENU_ID_GPU,
            label: "GPU",
            checked: Some(gpu_visible),
        },
        TrayMenuEntry::Item {
            id: MENU_ID_CPU,
            label: "CPU",
            checked: Some(cpu_visible),
        },
        TrayMenuEntry::Item {
            id: MENU_ID_CLIMA,
            label: t.weather,
            checked: Some(weather_visible),
        },
        TrayMenuEntry::Separator,
        TrayMenuEntry::Item {
            id: MENU_ID_REFRESH,
            label: t.refresh_now,
            checked: None,
        },
        TrayMenuEntry::Item {
            id: MENU_ID_EXIT,
            label: t.exit,
            checked: None,
        },
    ]
}

/// Traduz o ID escolhido no menu nativo em comando; `None` para cancelar/separador.
pub fn map_menu_selection(
    chosen: usize,
    gpu_visible: bool,
    cpu_visible: bool,
    weather_visible: bool,
) -> Option<TrayCommand> {
    let toggle =
        |kind: IndicatorKind, visible: bool| TrayCommand::SetIndicatorVisible(kind, !visible);
    match chosen {
        MENU_ID_OPEN => Some(TrayCommand::OpenSettings(None)),
        MENU_ID_GPU => Some(toggle(IndicatorKind::Gpu, gpu_visible)),
        MENU_ID_CPU => Some(toggle(IndicatorKind::Cpu, cpu_visible)),
        MENU_ID_CLIMA => Some(toggle(IndicatorKind::Weather, weather_visible)),
        MENU_ID_REFRESH => Some(TrayCommand::RefreshNow),
        MENU_ID_EXIT => Some(TrayCommand::Quit),
        _ => None,
    }
}

/// Comando do clique esquerdo: principal/único/GPU/CPU abrem Painel (aba explícita);
/// clima abre Clima.
pub fn left_click_command(uid: u32) -> TrayCommand {
    match TrayIconId::from_uid(uid) {
        Some(TrayIconId::Weather) => TrayCommand::OpenSettings(Some(PanelTab::Climate)),
        _ => TrayCommand::OpenSettings(Some(PanelTab::Panel)),
    }
}

/// Dados do menu já copiados do estado da bandeja (sem empréstimo de `Tray`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayMenu {
    hwnd: HWND,
    gpu_visible: bool,
    cpu_visible: bool,
    weather_visible: bool,
    language: Language,
}

impl TrayMenu {
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn entries(&self) -> Vec<TrayMenuEntry> {
        menu_entries(
            self.gpu_visible,
            self.cpu_visible,
            self.weather_visible,
            self.language,
        )
    }

    pub fn command_for(&self, chosen: usize) -> Option<TrayCommand> {
        map_menu_selection(
            chosen,
            self.gpu_visible,
            self.cpu_visible,
            self.weather_visible,
        )
    }
}

/// Resultado de um callback da bandeja.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCallback {
    None,
    Command(TrayCommand),
    ShowMenu(TrayMenu),
}

/// Mostra o menu nativo e devolve o comando escolhido.
///
/// Não empresta `ControlState`: o laço modal de `TrackPopupMenuEx` pode despachar
/// outras mensagens para a janela de controle (inclusive `WM_CLOSE`), e o estado
/// precisa continuar válido e desemprestado.
pub fn run_menu(menu: TrayMenu) -> Option<TrayCommand> {
    unsafe {
        let hmenu = CreatePopupMenu().ok()?;
        for entry in menu.entries() {
            match entry {
                TrayMenuEntry::Separator => {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
                }
                TrayMenuEntry::Item { id, label, checked } => {
                    let label_wide = wide(label);
                    let _ = AppendMenuW(hmenu, MF_STRING, id, PCWSTR(label_wide.as_ptr()));
                    if let Some(visible) = checked {
                        let state = if visible { MF_CHECKED } else { MF_UNCHECKED };
                        let _ = CheckMenuItem(hmenu, id as u32, MF_BYCOMMAND.0 | state.0);
                    }
                }
            }
        }
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(menu.hwnd());
        let flags = TPM_RETURNCMD.0 | TPM_NONOTIFY.0 | TPM_RIGHTBUTTON.0;
        let chosen = TrackPopupMenuEx(hmenu, flags, point.x, point.y, menu.hwnd(), None).0 as usize;
        // Documentado pela Microsoft: garante que o menu feche ao clicar fora.
        let _ = PostMessageW(Some(menu.hwnd()), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(hmenu);
        menu.command_for(chosen)
    }
}

enum IconSource {
    Shared(HICON),
    Owned(OwnedIcon),
}

impl IconSource {
    fn hicon(&self) -> HICON {
        match self {
            Self::Shared(icon) => *icon,
            Self::Owned(icon) => icon.handle(),
        }
    }
}

struct TrayIcon {
    kind: TrayIconKind,
    tooltip: String,
    pixels: Option<Vec<u8>>,
    source: IconSource,
    installed: bool,
}

/// Ordem de tentativa de `Shell_NotifyIconW` ao (re)instalar um ícone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotifyOrder {
    ModifyThenAdd,
    AddThenModify,
}

/// Estado nativo da bandeja na thread de controle.
pub struct Tray {
    hwnd: HWND,
    icons: BTreeMap<u32, TrayIcon>,
    gpu_visible: bool,
    cpu_visible: bool,
    weather_visible: bool,
    language: Language,
}

impl Tray {
    /// Começa sem ícones; o primeiro snapshot aplica o plano inicial.
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            icons: BTreeMap::new(),
            gpu_visible: true,
            cpu_visible: true,
            weather_visible: true,
            language: Language::default(),
        }
    }

    fn compute_pixels(kind: TrayIconKind, snapshot: &AppSnapshot) -> Option<Vec<u8>> {
        match kind {
            TrayIconKind::Main => None,
            TrayIconKind::Numeric(indicator) => snapshot
                .indicators
                .iter()
                .find(|view| view.kind == indicator)
                .map(|view| render_numeric_icon(view, TRAY_ICON_SIZE)),
            TrayIconKind::Single => Some(render_single_icon(&snapshot.indicators, TRAY_ICON_SIZE)),
        }
    }

    fn build_source(kind: TrayIconKind, pixels: Option<&[u8]>) -> Option<IconSource> {
        match kind {
            TrayIconKind::Main => Some(IconSource::Shared(embedded_tray_icon())),
            TrayIconKind::Numeric(_) | TrayIconKind::Single => {
                let pixels = pixels?;
                match hicon_from_bgra(pixels, TRAY_ICON_SIZE) {
                    Ok(icon) => Some(IconSource::Owned(icon)),
                    Err(error) => {
                        crate::debug_log(&format!("bandeja: HICON falhou: {error}"));
                        None
                    }
                }
            }
        }
    }

    fn notify_data(hwnd: HWND, uid: u32, icon: &TrayIcon) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: uid,
            uFlags: NOTIFY_ICON_DATA_FLAGS(NIF_MESSAGE.0 | NIF_ICON.0 | NIF_TIP.0),
            uCallbackMessage: WM_APP_TRAY,
            hIcon: icon.source.hicon(),
            ..Default::default()
        };
        copy_wide(&mut data.szTip, &icon.tooltip);
        data
    }

    fn notify(hwnd: HWND, message: NOTIFY_ICON_MESSAGE, uid: u32) -> bool {
        let data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: uid,
            ..Default::default()
        };
        unsafe { Shell_NotifyIconW(message, &data) }.as_bool()
    }

    fn add_icon(hwnd: HWND, uid: u32, icon: &TrayIcon) -> bool {
        let data = Self::notify_data(hwnd, uid, icon);
        unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool()
    }

    fn modify_icon(hwnd: HWND, uid: u32, icon: &TrayIcon) -> bool {
        let data = Self::notify_data(hwnd, uid, icon);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool()
    }

    /// Ordem de tentativa para instalar/atualizar um ícone na bandeja.
    ///
    /// - Novo ou não instalado (`!existed || !installed`): tenta `NIM_ADD` primeiro e
    ///   cai para `NIM_MODIFY` se o shell ainda tiver o ícone (mesma ordem de `re_add_all`).
    /// - Existente e instalado: tenta `NIM_MODIFY` primeiro e cai para `NIM_ADD`.
    fn notify_order(existed: bool, installed: bool) -> NotifyOrder {
        if existed && installed {
            NotifyOrder::ModifyThenAdd
        } else {
            NotifyOrder::AddThenModify
        }
    }

    fn notify_with_order(hwnd: HWND, uid: u32, icon: &TrayIcon, order: NotifyOrder) -> bool {
        match order {
            NotifyOrder::ModifyThenAdd => {
                Self::modify_icon(hwnd, uid, icon) || Self::add_icon(hwnd, uid, icon)
            }
            NotifyOrder::AddThenModify => {
                Self::add_icon(hwnd, uid, icon) || Self::modify_icon(hwnd, uid, icon)
            }
        }
    }

    /// Aplica o plano do snapshot: remove primeiro os IDs que saíram do plano e
    /// depois adiciona/modifica os atuais. Ícones inalterados não são recriados.
    pub fn apply(&mut self, snapshot: &AppSnapshot) {
        self.gpu_visible = snapshot.config.indicators.is_visible(IndicatorKind::Gpu);
        self.cpu_visible = snapshot.config.indicators.is_visible(IndicatorKind::Cpu);
        self.weather_visible = snapshot
            .config
            .indicators
            .is_visible(IndicatorKind::Weather);
        self.language = snapshot.config.language;

        let plan = reconcile_plan(
            &snapshot.config,
            snapshot.placement_mode,
            &snapshot.indicators,
        );
        let wanted: BTreeSet<u32> = plan.icons.iter().map(|spec| spec.id.uid()).collect();
        let stale: Vec<u32> = self
            .icons
            .keys()
            .copied()
            .filter(|uid| !wanted.contains(uid))
            .collect();
        let hwnd = self.hwnd;
        for uid in stale {
            if let Some(icon) = self.icons.remove(&uid) {
                let _ = Self::notify(hwnd, NIM_DELETE, uid);
                drop(icon);
            }
        }

        for spec in plan.icons {
            let uid = spec.id.uid();
            let pixels = Self::compute_pixels(spec.kind, snapshot);
            let same_art = self
                .icons
                .get(&uid)
                .is_some_and(|icon| icon.kind == spec.kind && icon.pixels == pixels);
            if same_art {
                let Some(icon) = self.icons.get_mut(&uid) else {
                    continue;
                };
                let tooltip_changed = icon.tooltip != spec.tooltip;
                if tooltip_changed {
                    icon.tooltip = spec.tooltip;
                }
                // Se a última tentativa falhou (`installed == false`), tenta de novo
                // com ADD primeiro; o shell pode ter mantido o ícone (MODIFY falhou) e
                // recusado ADD, então o fallback para MODIFY também é necessário.
                if tooltip_changed || !icon.installed {
                    let order = Self::notify_order(true, icon.installed);
                    icon.installed = Self::notify_with_order(hwnd, uid, icon, order);
                }
                continue;
            }
            let Some(source) = Self::build_source(spec.kind, pixels.as_deref()) else {
                continue;
            };
            let mut icon = TrayIcon {
                kind: spec.kind,
                tooltip: spec.tooltip,
                pixels,
                source,
                installed: false,
            };
            let existed = self.icons.contains_key(&uid);
            let was_installed = existed && self.icons.get(&uid).is_some_and(|old| old.installed);
            let order = Self::notify_order(existed, was_installed);
            icon.installed = Self::notify_with_order(hwnd, uid, &icon, order);
            let old = self.icons.insert(uid, icon);
            drop(old);
        }
    }

    /// Recria todos os ícones do plano atual (`TaskbarCreated` / Explorer reiniciado).
    pub fn re_add_all(&mut self) {
        let hwnd = self.hwnd;
        let uids: Vec<u32> = self.icons.keys().copied().collect();
        for uid in uids {
            let Some(icon) = self.icons.get(&uid) else {
                continue;
            };
            // Se o shell ainda tinha o ícone (broadcast repetido), MODIFY cobre.
            let installed = Self::notify_with_order(hwnd, uid, icon, NotifyOrder::AddThenModify);
            if let Some(icon) = self.icons.get_mut(&uid) {
                icon.installed = installed;
            }
        }
    }

    /// Trata a mensagem de callback da bandeja (`wparam` = `uID`, `lparam` = evento).
    pub fn on_callback(&mut self, wparam: WPARAM, lparam: LPARAM) -> TrayCallback {
        let event = (lparam.0 as u32) & 0xFFFF;
        let uid = wparam.0 as u32;
        match event {
            WM_LBUTTONUP => TrayCallback::Command(left_click_command(uid)),
            WM_RBUTTONUP => TrayCallback::ShowMenu(TrayMenu {
                hwnd: self.hwnd,
                gpu_visible: self.gpu_visible,
                cpu_visible: self.cpu_visible,
                weather_visible: self.weather_visible,
                language: self.language,
            }),
            _ => TrayCallback::None,
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let hwnd = self.hwnd;
        let uids: Vec<u32> = self.icons.keys().copied().collect();
        for uid in uids {
            let _ = Self::notify(hwnd, NIM_DELETE, uid);
        }
        self.icons.clear();
    }
}

fn embedded_tray_icon() -> HICON {
    if let Ok(module) = unsafe { GetModuleHandleW(None) } {
        let instance = HINSTANCE(module.0);
        let resource = PCWSTR(without_provenance(ICON_RESOURCE_ID));
        if let Ok(icon) = unsafe { LoadIconW(Some(instance), resource) } {
            return icon;
        }
    }
    unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() }
}

fn copy_wide(destination: &mut [u16], text: &str) {
    if destination.is_empty() {
        return;
    }
    let encoded: Vec<u16> = text.encode_utf16().collect();
    let count = encoded.len().min(destination.len() - 1);
    destination[..count].copy_from_slice(&encoded[..count]);
    destination[count] = 0;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::domain::IconKind;

    fn view(kind: IndicatorKind) -> IndicatorView {
        match kind {
            IndicatorKind::Gpu => IndicatorView {
                kind,
                icon: IconKind::Gpu,
                text: "45°".to_string(),
                detail: "GPU 45 °C".to_string(),
                state: IndicatorState::Ok,
            },
            IndicatorKind::Cpu => IndicatorView {
                kind,
                icon: IconKind::Cpu,
                text: "52°".to_string(),
                detail: "CPU 52 °C".to_string(),
                state: IndicatorState::Ok,
            },
            IndicatorKind::Weather => IndicatorView {
                kind,
                icon: IconKind::Weather(monitor_core::domain::WeatherIcon::ClearDay),
                text: "28°".to_string(),
                detail: "Clear sky · 28 °C".to_string(),
                state: IndicatorState::Ok,
            },
        }
    }

    fn all_views() -> Vec<IndicatorView> {
        vec![
            view(IndicatorKind::Gpu),
            view(IndicatorKind::Cpu),
            view(IndicatorKind::Weather),
        ]
    }

    fn config_with(mode: TrayMode, fallback: FallbackIconMode) -> Config {
        let mut config = Config::default();
        config.tray.mode = mode;
        config.tray.fallback_icon_mode = fallback;
        config
    }

    fn ids(plan: &TrayPlan) -> Vec<TrayIconId> {
        plan.icons.iter().map(|spec| spec.id).collect()
    }

    fn kinds(plan: &TrayPlan) -> Vec<TrayIconKind> {
        plan.icons.iter().map(|spec| spec.kind).collect()
    }

    fn uids(plan: &TrayPlan) -> Vec<u32> {
        plan.icons.iter().map(|spec| spec.id.uid()).collect()
    }

    #[test]
    fn taskbar_visible_prefers_only_main_icon() {
        let config = config_with(TrayMode::TaskbarPreferred, FallbackIconMode::Numeric);
        let views = all_views();
        for placement in [PlacementMode::Full, PlacementMode::Compact] {
            let plan = reconcile_plan(&config, placement, &views);
            assert_eq!(ids(&plan), vec![TrayIconId::Main], "{placement:?}");
            assert_eq!(uids(&plan), vec![1]);
            assert_eq!(kinds(&plan), vec![TrayIconKind::Main]);
            assert_eq!(plan.icons[0].tooltip, "Monitor de Barra");
        }
    }

    #[test]
    fn taskbar_hidden_uses_numeric_icons_for_visible_indicators() {
        let mut config = config_with(TrayMode::TaskbarPreferred, FallbackIconMode::Numeric);
        config.indicators.order = vec![
            IndicatorKind::Weather,
            IndicatorKind::Gpu,
            IndicatorKind::Cpu,
        ];
        config.indicators.set_visible(IndicatorKind::Cpu, false);
        let plan = reconcile_plan(&config, PlacementMode::Hidden, &all_views());
        assert_eq!(ids(&plan), vec![TrayIconId::Weather, TrayIconId::Gpu,]);
        assert_eq!(
            kinds(&plan),
            vec![
                TrayIconKind::Numeric(IndicatorKind::Weather),
                TrayIconKind::Numeric(IndicatorKind::Gpu),
            ]
        );
        assert_eq!(uids(&plan), vec![4, 2]);
        assert_eq!(plan.icons[0].tooltip, "Weather: Clear sky · 28 °C");
        assert_eq!(plan.icons[1].tooltip, "GPU 45 °C");

        // Sem filtro manual na fatia: a visibilidade vem do config.
        let default_config = config_with(TrayMode::TaskbarPreferred, FallbackIconMode::Numeric);
        let plan = reconcile_plan(&default_config, PlacementMode::Hidden, &all_views());
        assert_eq!(uids(&plan), vec![2, 3, 4]);
        assert_eq!(
            kinds(&plan),
            vec![
                TrayIconKind::Numeric(IndicatorKind::Gpu),
                TrayIconKind::Numeric(IndicatorKind::Cpu),
                TrayIconKind::Numeric(IndicatorKind::Weather),
            ]
        );
        assert_eq!(plan.icons[1].tooltip, "CPU 52 °C");
    }

    #[test]
    fn hidden_single_mode_uses_one_icon_with_summary_tooltip() {
        let config = config_with(TrayMode::TaskbarPreferred, FallbackIconMode::Single);
        let plan = reconcile_plan(&config, PlacementMode::Hidden, &all_views());
        assert_eq!(ids(&plan), vec![TrayIconId::Single]);
        assert_eq!(uids(&plan), vec![5]);
        assert_eq!(kinds(&plan), vec![TrayIconKind::Single]);
        assert_eq!(plan.icons[0].tooltip, "GPU 45° · CPU 52° · Weather 28°");
    }

    #[test]
    fn no_visible_indicator_shows_main_icon_in_every_fallback_mode() {
        let mut config = config_with(TrayMode::TaskbarPreferred, FallbackIconMode::Numeric);
        for kind in [
            IndicatorKind::Gpu,
            IndicatorKind::Cpu,
            IndicatorKind::Weather,
        ] {
            config.indicators.set_visible(kind, false);
        }
        for placement in [
            PlacementMode::Hidden,
            PlacementMode::Full,
            PlacementMode::Compact,
        ] {
            for mode in [TrayMode::TaskbarPreferred, TrayMode::TrayOnly] {
                for fallback in [FallbackIconMode::Numeric, FallbackIconMode::Single] {
                    config.tray.mode = mode;
                    config.tray.fallback_icon_mode = fallback;
                    let plan = reconcile_plan(&config, placement, &all_views());
                    assert_eq!(
                        ids(&plan),
                        vec![TrayIconId::Main],
                        "{placement:?} {mode:?} {fallback:?}"
                    );
                    assert_eq!(kinds(&plan), vec![TrayIconKind::Main]);
                }
            }
        }
    }

    #[test]
    fn tray_only_always_uses_fallback_even_when_placement_is_visible() {
        let views = all_views();
        let numeric = config_with(TrayMode::TrayOnly, FallbackIconMode::Numeric);
        for placement in [
            PlacementMode::Full,
            PlacementMode::Compact,
            PlacementMode::Hidden,
        ] {
            let plan = reconcile_plan(&numeric, placement, &views);
            assert_eq!(uids(&plan), vec![2, 3, 4], "{placement:?}");
            assert_eq!(
                kinds(&plan),
                vec![
                    TrayIconKind::Numeric(IndicatorKind::Gpu),
                    TrayIconKind::Numeric(IndicatorKind::Cpu),
                    TrayIconKind::Numeric(IndicatorKind::Weather),
                ]
            );
        }

        let single = config_with(TrayMode::TrayOnly, FallbackIconMode::Single);
        for placement in [
            PlacementMode::Full,
            PlacementMode::Compact,
            PlacementMode::Hidden,
        ] {
            let plan = reconcile_plan(&single, placement, &views);
            assert_eq!(ids(&plan), vec![TrayIconId::Single], "{placement:?}");
        }
    }

    #[test]
    fn fallback_mode_switches_between_three_numeric_and_single() {
        let views = all_views();
        for placement in [PlacementMode::Hidden, PlacementMode::Compact] {
            let numeric = config_with(TrayMode::TaskbarPreferred, FallbackIconMode::Numeric);
            let plan = reconcile_plan(&numeric, placement, &views);
            if placement == PlacementMode::Hidden {
                assert_eq!(ids(&plan).len(), 3);
            } else {
                assert_eq!(ids(&plan), vec![TrayIconId::Main]);
            }
            let single = config_with(TrayMode::TaskbarPreferred, FallbackIconMode::Single);
            let plan = reconcile_plan(&single, placement, &views);
            if placement == PlacementMode::Hidden {
                assert_eq!(ids(&plan), vec![TrayIconId::Single]);
            } else {
                assert_eq!(ids(&plan), vec![TrayIconId::Main]);
            }
        }
    }

    #[test]
    fn numeric_tooltip_marks_unavailable_and_respects_120_chars() {
        let mut cpu = view(IndicatorKind::Cpu);
        cpu.text = "—".to_string();
        cpu.detail = "Helper not installed".to_string();
        cpu.state = IndicatorState::Unavailable;
        let tooltip = numeric_tooltip(&cpu, Language::English);
        assert!(tooltip.contains("—"), "{tooltip}");
        assert!(tooltip.starts_with("CPU"), "{tooltip}");
        assert!(tooltip.chars().count() <= TOOLTIP_MAX_CHARS);
        assert_eq!(
            numeric_tooltip(&view(IndicatorKind::Gpu), Language::English),
            "GPU 45 °C"
        );
        assert_eq!(
            numeric_tooltip(&view(IndicatorKind::Cpu), Language::English),
            "CPU 52 °C"
        );
        assert_eq!(
            numeric_tooltip(&view(IndicatorKind::Weather), Language::English),
            "Weather: Clear sky · 28 °C"
        );

        let mut loading = view(IndicatorKind::Gpu);
        loading.text = "—".to_string();
        loading.detail = "Waiting for reading".to_string();
        loading.state = IndicatorState::Loading;
        assert_eq!(
            numeric_tooltip(&loading, Language::English),
            "GPU — · Waiting for reading"
        );

        // Dica longa é truncada em 120 caracteres, terminando em reticências.
        let mut long = view(IndicatorKind::Weather);
        long.detail = "x".repeat(300);
        let tooltip = numeric_tooltip(&long, Language::English);
        assert_eq!(tooltip.chars().count(), TOOLTIP_MAX_CHARS);
        assert!(tooltip.ends_with('…'));
        assert_eq!(truncate_tooltip("curta"), "curta");
        assert_eq!(
            truncate_tooltip(&"á".repeat(121)).chars().count(),
            TOOLTIP_MAX_CHARS
        );

        // Todas as dicas do plano respeitam o limite.
        let config = config_with(TrayMode::TrayOnly, FallbackIconMode::Numeric);
        let plan = reconcile_plan(&config, PlacementMode::Hidden, &[cpu, long]);
        for spec in &plan.icons {
            assert!(
                spec.tooltip.chars().count() <= TOOLTIP_MAX_CHARS,
                "{}",
                spec.tooltip
            );
        }
    }

    #[test]
    fn notify_order_retries_add_first_after_a_failed_install() {
        // Ícone novo: ADD e, se o shell já o tinha, MODIFY.
        assert_eq!(Tray::notify_order(false, false), NotifyOrder::AddThenModify);
        // Ícone existente e instalado: MODIFY e, se o shell o perdeu, ADD.
        assert_eq!(Tray::notify_order(true, true), NotifyOrder::ModifyThenAdd);
        // Ícone existente cuja última atualização falhou (installed=false): volta a
        // tentar ADD primeiro e cai para MODIFY, em vez de repetir só ADD para sempre.
        assert_eq!(Tray::notify_order(true, false), NotifyOrder::AddThenModify);
        // `existed` é sempre true no caminho de mesmo bitmap; garante que o par
        // (false, true) não ocorre, mas cai no caminho seguro.
        assert_eq!(Tray::notify_order(false, true), NotifyOrder::AddThenModify);
    }

    #[test]
    fn stale_and_very_old_weather_tooltips_do_not_look_current() {
        use crate::state::{weather_indicator, weather_ready};
        use monitor_core::weather::{
            Freshness, WEATHER_ATTRIBUTION, WeatherNow, WeatherProviderId,
        };

        let place = monitor_core::config::Place {
            name: "São Paulo".to_string(),
            admin1: Some("São Paulo".to_string()),
            country_code: Some("BR".to_string()),
            latitude: -23.55,
            longitude: -46.63,
            timezone: Some("America/Sao_Paulo".to_string()),
            source: monitor_core::config::PlaceSource::Manual,
        };
        let weather = WeatherNow {
            temp_c: 28.0,
            code: 0,
            is_day: true,
            observed_at_unix: 1_700_000_000,
            utc_offset_seconds: -3 * 3600,
            timezone: "America/Sao_Paulo".to_string(),
            provider: WeatherProviderId::OpenMeteo,
            attribution: WEATHER_ATTRIBUTION,
        };
        let stale_view = weather_indicator(
            &weather_ready(
                Language::English,
                Some(&place),
                &weather,
                1_700_000_000,
                Freshness::Stale,
            ),
            monitor_core::config::IconConfig::default(),
            Language::English,
        );
        let stale_tip = numeric_tooltip(&stale_view, Language::English);
        assert!(stale_tip.starts_with("Weather:"), "{stale_tip}");
        assert!(stale_tip.contains("Stale"), "{stale_tip}");
        assert!(!stale_tip.contains("Very stale"), "{stale_tip}");
        assert!(stale_tip.contains("Updated at 19:13"), "{stale_tip}");
        assert!(stale_tip.chars().count() <= TOOLTIP_MAX_CHARS);

        let very_old_view = weather_indicator(
            &weather_ready(
                Language::English,
                Some(&place),
                &weather,
                1_700_000_000,
                Freshness::VeryOld,
            ),
            monitor_core::config::IconConfig::default(),
            Language::English,
        );
        let very_old_tip = numeric_tooltip(&very_old_view, Language::English);
        assert!(very_old_tip.contains("Very stale"), "{very_old_tip}");
        assert!(very_old_tip.contains("Updated at 19:13"), "{very_old_tip}");

        // Resumo do ícone único: clima velho e CPU indisponível mantêm estado/detalhe.
        let mut cpu = view(IndicatorKind::Cpu);
        cpu.text = "—".to_string();
        cpu.detail = "Helper not installed".to_string();
        cpu.state = IndicatorState::Unavailable;
        let summary = summary_tooltip(&[&stale_view, &cpu], Language::English);
        assert!(summary.contains("Weather:"), "{summary}");
        assert!(summary.contains("Stale"), "{summary}");
        assert!(
            summary.contains("CPU — · Helper not installed"),
            "{summary}"
        );
        assert!(summary.chars().count() <= TOOLTIP_MAX_CHARS);

        let summary_old = summary_tooltip(&[&very_old_view, &cpu], Language::English);
        assert!(summary_old.contains("Very stale"), "{summary_old}");

        // Todos OK continuam no formato compacto documentado.
        let ok = all_views();
        let refs: Vec<&IndicatorView> = ok.iter().collect();
        assert_eq!(
            summary_tooltip(&refs, Language::English),
            "GPU 45° · CPU 52° · Weather 28°"
        );
        assert_eq!(
            summary_tooltip(&refs, Language::PortugueseBrazil),
            "GPU 45° · CPU 52° · Clima 28°"
        );
    }

    #[test]
    fn icon_ids_are_stable_from_1_to_5() {
        assert_eq!(TrayIconId::Main.uid(), 1);
        assert_eq!(TrayIconId::Gpu.uid(), 2);
        assert_eq!(TrayIconId::Cpu.uid(), 3);
        assert_eq!(TrayIconId::Weather.uid(), 4);
        assert_eq!(TrayIconId::Single.uid(), 5);
        for id in [
            TrayIconId::Main,
            TrayIconId::Gpu,
            TrayIconId::Cpu,
            TrayIconId::Weather,
            TrayIconId::Single,
        ] {
            assert_eq!(TrayIconId::from_uid(id.uid()), Some(id));
        }
        assert_eq!(TrayIconId::from_uid(0), None);
        assert_eq!(TrayIconId::from_uid(6), None);
        assert_eq!(
            TrayIconId::from_indicator(IndicatorKind::Weather),
            TrayIconId::Weather
        );
    }

    #[test]
    fn menu_entries_follow_plan_and_check_state() {
        let entries = menu_entries(true, false, true, Language::English);
        assert_eq!(
            entries,
            vec![
                TrayMenuEntry::Item {
                    id: MENU_ID_OPEN,
                    label: "Open settings",
                    checked: None,
                },
                TrayMenuEntry::Item {
                    id: MENU_ID_GPU,
                    label: "GPU",
                    checked: Some(true),
                },
                TrayMenuEntry::Item {
                    id: MENU_ID_CPU,
                    label: "CPU",
                    checked: Some(false),
                },
                TrayMenuEntry::Item {
                    id: MENU_ID_CLIMA,
                    label: "Weather",
                    checked: Some(true),
                },
                TrayMenuEntry::Separator,
                TrayMenuEntry::Item {
                    id: MENU_ID_REFRESH,
                    label: "Refresh now",
                    checked: None,
                },
                TrayMenuEntry::Item {
                    id: MENU_ID_EXIT,
                    label: "Exit",
                    checked: None,
                },
            ]
        );
        let entries = menu_entries(false, true, false, Language::English);
        assert_eq!(
            entries[1],
            TrayMenuEntry::Item {
                id: MENU_ID_GPU,
                label: "GPU",
                checked: Some(false),
            }
        );
        assert_eq!(
            entries[2],
            TrayMenuEntry::Item {
                id: MENU_ID_CPU,
                label: "CPU",
                checked: Some(true),
            }
        );
        assert_eq!(
            entries[3],
            TrayMenuEntry::Item {
                id: MENU_ID_CLIMA,
                label: "Weather",
                checked: Some(false),
            }
        );
        let pt_br = menu_entries(true, false, true, Language::PortugueseBrazil);
        assert_eq!(
            pt_br[0].clone(),
            TrayMenuEntry::Item {
                id: MENU_ID_OPEN,
                label: "Abrir configurações",
                checked: None,
            }
        );
        assert_eq!(
            pt_br[3].clone(),
            TrayMenuEntry::Item {
                id: MENU_ID_CLIMA,
                label: "Clima",
                checked: Some(true),
            }
        );
    }

    #[test]
    fn menu_selection_maps_to_tray_commands() {
        let visible = (true, false, true);
        assert_eq!(
            map_menu_selection(MENU_ID_OPEN, visible.0, visible.1, visible.2),
            Some(TrayCommand::OpenSettings(None)),
            "Abrir configurações usa a abertura padrão (o painel decide a aba)"
        );
        // Marcar/desmarcar inverte o estado atual do indicador.
        assert_eq!(
            map_menu_selection(MENU_ID_GPU, true, false, true),
            Some(TrayCommand::SetIndicatorVisible(IndicatorKind::Gpu, false))
        );
        assert_eq!(
            map_menu_selection(MENU_ID_GPU, false, false, true),
            Some(TrayCommand::SetIndicatorVisible(IndicatorKind::Gpu, true))
        );
        assert_eq!(
            map_menu_selection(MENU_ID_CPU, true, false, true),
            Some(TrayCommand::SetIndicatorVisible(IndicatorKind::Cpu, true))
        );
        assert_eq!(
            map_menu_selection(MENU_ID_CPU, true, true, true),
            Some(TrayCommand::SetIndicatorVisible(IndicatorKind::Cpu, false))
        );
        assert_eq!(
            map_menu_selection(MENU_ID_CLIMA, true, false, true),
            Some(TrayCommand::SetIndicatorVisible(
                IndicatorKind::Weather,
                false
            ))
        );
        assert_eq!(
            map_menu_selection(MENU_ID_CLIMA, true, false, false),
            Some(TrayCommand::SetIndicatorVisible(
                IndicatorKind::Weather,
                true
            ))
        );
        assert_eq!(
            map_menu_selection(MENU_ID_REFRESH, true, true, true),
            Some(TrayCommand::RefreshNow)
        );
        assert_eq!(
            map_menu_selection(MENU_ID_EXIT, true, true, true),
            Some(TrayCommand::Quit)
        );
        assert_eq!(map_menu_selection(0, true, true, true), None);
        assert_eq!(map_menu_selection(99, true, true, true), None);
    }

    #[test]
    fn left_click_maps_icon_to_panel_tab() {
        assert_eq!(
            left_click_command(TrayIconId::Main.uid()),
            TrayCommand::OpenSettings(Some(PanelTab::Panel))
        );
        assert_eq!(
            left_click_command(TrayIconId::Single.uid()),
            TrayCommand::OpenSettings(Some(PanelTab::Panel))
        );
        assert_eq!(
            left_click_command(TrayIconId::Gpu.uid()),
            TrayCommand::OpenSettings(Some(PanelTab::Panel))
        );
        assert_eq!(
            left_click_command(TrayIconId::Cpu.uid()),
            TrayCommand::OpenSettings(Some(PanelTab::Panel))
        );
        assert_eq!(
            left_click_command(TrayIconId::Weather.uid()),
            TrayCommand::OpenSettings(Some(PanelTab::Climate))
        );
        assert_eq!(
            left_click_command(99),
            TrayCommand::OpenSettings(Some(PanelTab::Panel))
        );
    }

    #[test]
    fn menu_wrapper_uses_snapshot_visibility() {
        let menu = TrayMenu {
            hwnd: HWND::default(),
            gpu_visible: true,
            cpu_visible: false,
            weather_visible: true,
            language: Language::English,
        };
        let entries = menu.entries();
        assert_eq!(
            entries[1],
            TrayMenuEntry::Item {
                id: MENU_ID_GPU,
                label: "GPU",
                checked: Some(true),
            }
        );
        assert_eq!(
            menu.command_for(MENU_ID_CPU),
            Some(TrayCommand::SetIndicatorVisible(IndicatorKind::Cpu, true))
        );
        assert_eq!(menu.command_for(0), None);
    }
}
