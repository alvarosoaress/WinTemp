//! Worker UIA e classificação pura do snapshot de geometria da barra.
//!
//! O worker roda em thread própria com apartamento COM dedicado e publica um
//! [`GeometrySnapshot`] por callback. A thread da barra nunca chama UIA: só recebe o
//! snapshot e posiciona a faixa. Todas as coordenadas do snapshot são relativas ao
//! cliente da barra, não à tela.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    AutomationElementMode_None, CUIAutomation, IUIAutomation, IUIAutomationCacheRequest,
    TreeScope_Descendants, UIA_AutomationIdPropertyId, UIA_BoundingRectanglePropertyId,
    UIA_ButtonControlTypeId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId,
    UIA_IsOffscreenPropertyId, UIA_NamePropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, FindWindowW, GetClassNameW, GetClientRect, GetParent, GetWindowRect,
    IsWindow, IsWindowVisible,
};
use windows::core::{BOOL, BSTR, IUnknown, PCWSTR};

use super::placement::{Orientation, Rect};

/// Valor de `UIA_ButtonControlTypeId` em `RawElement::control_type`.
pub const UIA_BUTTON_CONTROL_TYPE: i32 = UIA_ButtonControlTypeId.0;

/// Classes de janela conhecidas da barra e do próprio app.
///
/// Janelas filhas com uma dessas classes não entram em `occupied`.
pub const KNOWN_CLASSES: &[&str] = &[
    "Start",
    "TrayNotifyWnd",
    "ReBarWindow32",
    "MSTaskSwWClass",
    "MSTaskListWClass",
    "TrayDummySearchControl",
    "Windows.UI.Composition.DesktopWindowContentBridge",
    "Windows.UI.Core.CoreWindow",
    "Windows.UI.Input.InputSite.WindowClass",
    "WorkerW",
    "ClockButton",
    "TrayClockWClass",
    "TrayButton",
    "TrayShowDesktopButtonWClass",
    "MonitorDeBarra.Strip",
    "MonitorDeBarra.Tip",
];

/// Elemento UIA já convertido para coordenadas de cliente da barra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawElement {
    pub name: String,
    pub class_name: String,
    pub automation_id: String,
    pub control_type: i32,
    /// Retângulo relativo ao cliente da barra; `right` e `bottom` são exclusivos.
    pub rect: Rect,
}

/// Geometria da barra pronta para a colocação da faixa.
///
/// Todos os campos de coordenadas são relativos ao cliente da barra. `taskbar` é o
/// HWND da barra e só é preenchido pelo worker; [`classify_elements`] devolve zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeometrySnapshot {
    pub taskbar: isize,
    pub orientation: Orientation,
    pub bar: Rect,
    pub tray_left: i32,
    pub buttons_right: i32,
    pub occupied: Vec<(i32, i32)>,
    pub captured_at: Instant,
}

/// `true` se a classe está em [`KNOWN_CLASSES`] (sem diferenciar maiúsculas).
pub fn is_known_class(class_name: &str) -> bool {
    let class_name = class_name.trim();
    KNOWN_CLASSES
        .iter()
        .any(|known| class_name.eq_ignore_ascii_case(known))
}

/// Classifica elementos UIA e janelas filhas em um snapshot de geometria.
///
/// `bar`, os retângulos de `elements` e os de `foreign_children` estão todos em
/// coordenadas de cliente da barra. `foreign_children` contém apenas janelas filhas
/// diretas visíveis da barra, com classe e retângulo. Retorna `None` se não houver
/// barra válida, bandeja identificável ou elementos da barra.
pub fn classify_elements(
    bar: Rect,
    elements: &[RawElement],
    foreign_children: &[(String, Rect)],
) -> Option<GeometrySnapshot> {
    let bar_width = bar.right.checked_sub(bar.left)?;
    let bar_height = bar.bottom.checked_sub(bar.top)?;
    if bar_width <= 0 || bar_height <= 0 {
        return None;
    }

    let visible: Vec<(&RawElement, Rect)> = elements
        .iter()
        .filter_map(|element| {
            let rect = intersect(element.rect, bar);
            is_nonempty(rect).then_some((element, rect))
        })
        .collect();

    let tray_left = find_tray_left(bar, bar_width, &visible)?;

    let mut buttons_right = bar.left;
    let mut occupied = Vec::new();
    for (element, rect) in &visible {
        if is_known_class(&element.class_name) || rect.left >= tray_left {
            continue;
        }
        let widgets = is_widgets_button(element);
        let is_button =
            element.control_type == UIA_BUTTON_CONTROL_TYPE || widgets || is_start_button(element);
        if !is_button {
            continue;
        }
        let end = rect.right.min(tray_left);
        if end <= rect.left {
            continue;
        }
        occupied.push((rect.left, end));
        if !widgets {
            buttons_right = buttons_right.max(end);
        }
    }

    for (class_name, rect) in foreign_children {
        if is_known_class(class_name) {
            continue;
        }
        let rect = intersect(*rect, bar);
        if !is_nonempty(rect) {
            continue;
        }
        let width = rect.right - rect.left;
        if width * 2 >= bar_width {
            continue;
        }
        occupied.push((rect.left, rect.right));
    }

    occupied.sort_unstable();
    occupied.dedup();

    let orientation = if bar_width >= bar_height {
        Orientation::HorizontalBottom
    } else {
        Orientation::VerticalLeft
    };

    Some(GeometrySnapshot {
        taskbar: 0,
        orientation,
        bar,
        tray_left,
        buttons_right,
        occupied,
        captured_at: Instant::now(),
    })
}

fn find_tray_left(bar: Rect, bar_width: i32, visible: &[(&RawElement, Rect)]) -> Option<i32> {
    let mut strong: Option<i32> = None;
    let mut weak: Option<i32> = None;
    let mut right_buttons: Option<i32> = None;
    let right_region_start = i64::from(bar.left) + (i64::from(bar_width) * 4) / 5;

    for (element, rect) in visible {
        if is_system_tray_icon(element) || is_tray_notify_wnd(element) {
            strong = Some(strong.map_or(rect.left, |current| current.min(rect.left)));
        } else if is_weak_tray_marker(element) {
            weak = Some(weak.map_or(rect.left, |current| current.min(rect.left)));
        }
        if element.control_type == UIA_BUTTON_CONTROL_TYPE
            && !is_start_button(element)
            && !is_widgets_button(element)
            && i64::from(rect.left) >= right_region_start
        {
            right_buttons = Some(right_buttons.map_or(rect.left, |current| current.min(rect.left)));
        }
    }

    strong.or(weak).or(right_buttons)
}

fn is_system_tray_icon(element: &RawElement) -> bool {
    named(element, "SystemTrayIcon")
}

fn is_tray_notify_wnd(element: &RawElement) -> bool {
    element
        .class_name
        .trim()
        .eq_ignore_ascii_case("TrayNotifyWnd")
}

fn is_weak_tray_marker(element: &RawElement) -> bool {
    let class_prefix = element
        .class_name
        .trim()
        .get(..11)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("SystemTray."));
    class_prefix
        || element
            .automation_id
            .trim()
            .eq_ignore_ascii_case("NotifyItemIcon")
}

fn is_start_button(element: &RawElement) -> bool {
    named(element, "StartButton") || element.automation_id.trim().eq_ignore_ascii_case("Start")
}

fn is_widgets_button(element: &RawElement) -> bool {
    named(element, "WidgetsButton") || named(element, "Widgets")
}

fn named(element: &RawElement, expected: &str) -> bool {
    element.automation_id.trim().eq_ignore_ascii_case(expected)
        || element.class_name.trim().eq_ignore_ascii_case(expected)
        || element.name.trim().eq_ignore_ascii_case(expected)
}

fn intersect(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

fn is_nonempty(rect: Rect) -> bool {
    rect.right > rect.left && rect.bottom > rect.top
}

/// Intervalos entre snapshots do worker UIA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeConfig {
    pub active_interval: Duration,
    pub fallback_interval: Duration,
}

impl ProbeConfig {
    /// Intervalo com a faixa ativa.
    pub const ACTIVE_INTERVAL: Duration = Duration::from_secs(2);
    /// Intervalo em fallback.
    pub const FALLBACK_INTERVAL: Duration = Duration::from_secs(5);

    /// Cria uma configuração com os dois intervalos informados.
    pub const fn new(active_interval: Duration, fallback_interval: Duration) -> Self {
        Self {
            active_interval,
            fallback_interval,
        }
    }
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self::new(Self::ACTIVE_INTERVAL, Self::FALLBACK_INTERVAL)
    }
}

struct Shared {
    state: Mutex<ProbeState>,
    condvar: Condvar,
}

struct ProbeState {
    generation: u64,
    stop: bool,
    active: bool,
}

fn lock_state(shared: &Shared) -> MutexGuard<'_, ProbeState> {
    shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Worker UIA em thread própria.
///
/// O callback `sink` é chamado na thread do worker, nunca na thread que criou o
/// handle. O worker é acordado por [`ProbeHandle::wake`] e encerrado e unido no
/// `Drop` de [`ProbeHandle`].
pub struct ProbeHandle {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl ProbeHandle {
    /// Acorda o worker para tirar um snapshot imediatamente.
    pub fn wake(&self) {
        let mut state = lock_state(&self.shared);
        state.generation = state.generation.wrapping_add(1);
        self.shared.condvar.notify_all();
    }

    /// Alterna entre o intervalo ativo (2 s) e o de fallback (5 s).
    ///
    /// A troca acorda o worker para aplicar o novo intervalo e atualizar o snapshot.
    pub fn set_active(&self, active: bool) {
        let mut state = lock_state(&self.shared);
        if state.active != active {
            state.active = active;
            state.generation = state.generation.wrapping_add(1);
            self.shared.condvar.notify_all();
        }
    }
}

impl Drop for ProbeHandle {
    fn drop(&mut self) {
        {
            let mut state = lock_state(&self.shared);
            state.stop = true;
            state.generation = state.generation.wrapping_add(1);
            self.shared.condvar.notify_all();
        }
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}

/// Cria o worker UIA com os intervalos padrão (2 s ativo, 5 s em fallback).
pub fn spawn_probe(sink: impl Fn(GeometrySnapshot) + Send + 'static) -> ProbeHandle {
    spawn_probe_with_config(ProbeConfig::default(), sink)
}

/// Cria o worker UIA com intervalos próprios.
pub fn spawn_probe_with_config(
    config: ProbeConfig,
    sink: impl Fn(GeometrySnapshot) + Send + 'static,
) -> ProbeHandle {
    let shared = Arc::new(Shared {
        state: Mutex::new(ProbeState {
            generation: 0,
            stop: false,
            active: true,
        }),
        condvar: Condvar::new(),
    });
    let worker_shared = Arc::clone(&shared);
    let sink: Box<dyn Fn(GeometrySnapshot) + Send> = Box::new(sink);
    let worker = thread::Builder::new()
        .name("monitor-taskbar-probe".to_owned())
        .spawn(move || probe_worker(worker_shared, config, sink))
        .map_err(|error| {
            crate::debug_log(&format!("probe UIA: falha ao criar thread: {error}"));
        })
        .ok();

    ProbeHandle { shared, worker }
}

fn probe_worker(
    shared: Arc<Shared>,
    config: ProbeConfig,
    sink: Box<dyn Fn(GeometrySnapshot) + Send>,
) {
    let Some(_apartment) = ComApartment::init() else {
        return;
    };
    let Some(uia) = create_uia() else {
        return;
    };

    let mut seen_generation = 0u64;
    let mut first = true;
    loop {
        if !first && !wait_for_next(&shared, &config, &mut seen_generation) {
            break;
        }
        first = false;
        {
            let state = lock_state(&shared);
            if state.stop {
                break;
            }
            seen_generation = state.generation;
        }
        if let Some(snapshot) = take_snapshot(&uia) {
            sink(snapshot);
        }
    }
    // `uia` cai antes de `_apartment`, então o CoUninitialize acontece por último.
}

fn wait_for_next(shared: &Shared, config: &ProbeConfig, seen_generation: &mut u64) -> bool {
    let mut state = lock_state(shared);
    let interval = if state.active {
        config.active_interval
    } else {
        config.fallback_interval
    };
    let deadline = Instant::now() + interval;
    loop {
        if state.stop {
            return false;
        }
        if state.generation != *seen_generation {
            *seen_generation = state.generation;
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let (guard, _) = shared
            .condvar
            .wait_timeout(state, deadline.saturating_duration_since(now))
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state = guard;
    }
}

struct ComApartment;

impl ComApartment {
    fn init() -> Option<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Some(Self)
        } else {
            crate::debug_log(&format!("probe UIA: CoInitializeEx falhou: {hr:?}"));
            None
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn create_uia() -> Option<IUIAutomation> {
    match unsafe { CoCreateInstance(&CUIAutomation, None::<&IUnknown>, CLSCTX_INPROC_SERVER) } {
        Ok(uia) => Some(uia),
        Err(error) => {
            crate::debug_log(&format!("probe UIA: CoCreateInstance falhou: {error}"));
            None
        }
    }
}

fn take_snapshot(uia: &IUIAutomation) -> Option<GeometrySnapshot> {
    let taskbar = find_taskbar()?;

    let mut client = RECT::default();
    unsafe { GetClientRect(taskbar, &mut client) }.ok()?;
    let bar = Rect {
        left: client.left,
        top: client.top,
        right: client.right,
        bottom: client.bottom,
    };
    if !is_nonempty(bar) {
        return None;
    }

    let mut origin = POINT::default();
    if !unsafe { ClientToScreen(taskbar, &mut origin) }.as_bool() {
        return None;
    }

    let elements = collect_uia_elements(uia, taskbar, origin)?;
    let foreign = collect_foreign_children(taskbar, origin);
    let mut snapshot = classify_elements(bar, &elements, &foreign)?;
    snapshot.taskbar = taskbar.0 as isize;
    snapshot.orientation = detect_orientation(taskbar);
    snapshot.captured_at = Instant::now();
    Some(snapshot)
}

fn find_taskbar() -> Option<HWND> {
    let class = wide("Shell_TrayWnd");
    let taskbar = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }.ok()?;
    if taskbar.0.is_null() || !unsafe { IsWindow(Some(taskbar)) }.as_bool() {
        return None;
    }
    has_descendant_class(taskbar, "TrayNotifyWnd").then_some(taskbar)
}

struct DescendantSearch {
    class_name: &'static str,
    found: bool,
}

unsafe extern "system" fn descendant_search_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let search = unsafe { &mut *(lparam.0 as *mut DescendantSearch) };
    if window_class(hwnd).eq_ignore_ascii_case(search.class_name) {
        search.found = true;
        return BOOL(0);
    }
    BOOL(1)
}

fn has_descendant_class(parent: HWND, class_name: &'static str) -> bool {
    let mut search = DescendantSearch {
        class_name,
        found: false,
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(parent),
            Some(descendant_search_proc),
            LPARAM(&mut search as *mut DescendantSearch as isize),
        );
    }
    search.found
}

struct ChildCollect {
    taskbar: HWND,
    origin: POINT,
    foreign: *mut Vec<(String, Rect)>,
}

unsafe extern "system" fn child_collect_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut ChildCollect) };
    let is_direct = unsafe { GetParent(hwnd) }.ok() == Some(ctx.taskbar);
    if !is_direct || !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }

    let class_name = window_class(hwnd);
    if class_name.is_empty() || is_known_class(&class_name) {
        return BOOL(1);
    }

    let mut window_rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut window_rect) }.is_err() {
        return BOOL(1);
    }
    let client_rect = screen_rect_to_client(window_rect, ctx.origin);
    if !is_nonempty(client_rect) {
        return BOOL(1);
    }

    unsafe { &mut *ctx.foreign }.push((class_name, client_rect));
    BOOL(1)
}

fn collect_foreign_children(taskbar: HWND, origin: POINT) -> Vec<(String, Rect)> {
    let mut foreign = Vec::new();
    let mut ctx = ChildCollect {
        taskbar,
        origin,
        foreign: &mut foreign,
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(taskbar),
            Some(child_collect_proc),
            LPARAM(&mut ctx as *mut ChildCollect as isize),
        );
    }
    foreign
}

fn collect_uia_elements(
    uia: &IUIAutomation,
    taskbar: HWND,
    origin: POINT,
) -> Option<Vec<RawElement>> {
    let root = unsafe { uia.ElementFromHandle(taskbar) }.ok()?;
    let condition = unsafe { uia.CreateTrueCondition() }.ok()?;
    let cache = build_cache_request(uia)?;
    let array =
        unsafe { root.FindAllBuildCache(TreeScope_Descendants, &condition, &cache) }.ok()?;
    let len = unsafe { array.Length() }.unwrap_or(0);
    let mut elements = Vec::with_capacity(len.max(0) as usize);

    for index in 0..len {
        let Ok(element) = (unsafe { array.GetElement(index) }) else {
            continue;
        };
        let Ok(rect) = (unsafe { element.CachedBoundingRectangle() }) else {
            continue;
        };
        let client_rect = screen_rect_to_client(rect, origin);
        if !is_nonempty(client_rect) {
            continue;
        }
        if let Ok(offscreen) = unsafe { element.CachedIsOffscreen() }
            && offscreen.as_bool()
        {
            continue;
        }

        let name = bstr_string(unsafe { element.CachedName() });
        let class_name = bstr_string(unsafe { element.CachedClassName() });
        let automation_id = bstr_string(unsafe { element.CachedAutomationId() });
        let control_type = unsafe { element.CachedControlType() }
            .map(|control_type| control_type.0)
            .unwrap_or(0);

        elements.push(RawElement {
            name,
            class_name,
            automation_id,
            control_type,
            rect: client_rect,
        });
    }

    Some(elements)
}

fn build_cache_request(uia: &IUIAutomation) -> Option<IUIAutomationCacheRequest> {
    let cache = unsafe { uia.CreateCacheRequest() }.ok()?;
    for property in [
        UIA_NamePropertyId,
        UIA_ClassNamePropertyId,
        UIA_AutomationIdPropertyId,
        UIA_BoundingRectanglePropertyId,
        UIA_ControlTypePropertyId,
        UIA_IsOffscreenPropertyId,
    ] {
        unsafe { cache.AddProperty(property) }.ok()?;
    }
    unsafe { cache.SetAutomationElementMode(AutomationElementMode_None) }.ok()?;
    Some(cache)
}

fn bstr_string(value: windows::core::Result<BSTR>) -> String {
    value
        .map(|bstr| String::from_utf16_lossy(&bstr))
        .unwrap_or_default()
}

fn detect_orientation(taskbar: HWND) -> Orientation {
    let mut bar_rect = RECT::default();
    if unsafe { GetWindowRect(taskbar, &mut bar_rect) }.is_err() {
        return Orientation::Unsupported;
    }
    let width = bar_rect.right - bar_rect.left;
    let height = bar_rect.bottom - bar_rect.top;
    if width <= 0 || height <= 0 {
        return Orientation::Unsupported;
    }

    let monitor = unsafe { MonitorFromWindow(taskbar, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return Orientation::Unsupported;
    }
    let monitor_rect = info.rcMonitor;

    if width >= height {
        let bar_center = (i64::from(bar_rect.top) + i64::from(bar_rect.bottom)) / 2;
        let monitor_center = (i64::from(monitor_rect.top) + i64::from(monitor_rect.bottom)) / 2;
        if bar_center < monitor_center {
            Orientation::HorizontalTop
        } else {
            Orientation::HorizontalBottom
        }
    } else {
        let bar_center = (i64::from(bar_rect.left) + i64::from(bar_rect.right)) / 2;
        let monitor_center = (i64::from(monitor_rect.left) + i64::from(monitor_rect.right)) / 2;
        if bar_center < monitor_center {
            Orientation::VerticalLeft
        } else {
            Orientation::VerticalRight
        }
    }
}

fn window_class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..len as usize])
}

fn screen_rect_to_client(rect: RECT, origin: POINT) -> Rect {
    Rect {
        left: rect.left.saturating_sub(origin.x),
        top: rect.top.saturating_sub(origin.y),
        right: rect.right.saturating_sub(origin.x),
        bottom: rect.bottom.saturating_sub(origin.y),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR_WIDTH: i32 = 2560;
    const BAR_HEIGHT: i32 = 48;
    const BUTTON: i32 = UIA_BUTTON_CONTROL_TYPE;

    fn bar() -> Rect {
        Rect {
            left: 0,
            top: 0,
            right: BAR_WIDTH,
            bottom: BAR_HEIGHT,
        }
    }

    fn rect(left: i32, right: i32) -> Rect {
        Rect {
            left,
            top: 0,
            right,
            bottom: BAR_HEIGHT,
        }
    }

    fn raw(id: &str, class_name: &str, control_type: i32, left: i32, right: i32) -> RawElement {
        RawElement {
            name: id.to_owned(),
            class_name: class_name.to_owned(),
            automation_id: id.to_owned(),
            control_type,
            rect: rect(left, right),
        }
    }

    fn button(id: &str, left: i32, right: i32) -> RawElement {
        raw(id, "Button", BUTTON, left, right)
    }

    fn base_elements() -> Vec<RawElement> {
        vec![
            raw("StartButton", "ToggleButton", BUTTON, 0, 48),
            button("App1", 48, 500),
            button("App2", 500, 1000),
            button("App3", 1000, 1413),
            raw("WidgetsButton", "ToggleButton", BUTTON, 2000, 2060),
            button("SystemTrayIcon", 2142, 2174),
            button("NotifyItemIcon", 2174, 2206),
            button("Clock", 2400, 2560),
        ]
    }

    fn widget_child() -> (String, Rect) {
        ("WirelessBatteryWidget".to_owned(), rect(2085, 2142))
    }

    #[test]
    fn probe_classify_snapshot_contains_buttons_widget_and_tray() {
        let snapshot = classify_elements(bar(), &base_elements(), &[widget_child()])
            .expect("deveria classificar a barra");

        assert_eq!(snapshot.bar, bar());
        assert_eq!(snapshot.taskbar, 0);
        assert_eq!(snapshot.orientation, Orientation::HorizontalBottom);
        assert!(
            snapshot.tray_left <= 2142,
            "tray_left={}",
            snapshot.tray_left
        );
        assert_eq!(snapshot.tray_left, 2142);
        assert!(
            snapshot.buttons_right >= 1413,
            "buttons_right={}",
            snapshot.buttons_right
        );
        assert_eq!(snapshot.buttons_right, 1413);
        for span in [
            (0, 48),
            (48, 500),
            (500, 1000),
            (1000, 1413),
            (2000, 2060),
            (2085, 2142),
        ] {
            assert!(
                snapshot.occupied.contains(&span),
                "faltou {span:?} em {:?}",
                snapshot.occupied
            );
        }
        assert!(
            snapshot
                .occupied
                .iter()
                .all(|&(start, end)| start < end && end <= snapshot.tray_left),
            "área da bandeja vazou: {:?}",
            snapshot.occupied
        );
    }

    #[test]
    fn probe_classify_accepts_button_control_type_in_right_region_as_tray() {
        let elements = vec![
            raw("StartButton", "ToggleButton", BUTTON, 0, 48),
            button("App1", 48, 1413),
            raw("WidgetsButton", "ToggleButton", BUTTON, 2000, 2060),
            button("", 2142, 2174),
            button("", 2174, 2300),
            button("", 2300, 2560),
        ];
        let snapshot = classify_elements(bar(), &elements, &[]).expect("snapshot");

        assert_eq!(snapshot.tray_left, 2142);
        assert_eq!(snapshot.buttons_right, 1413);
        assert_eq!(snapshot.occupied, vec![(0, 48), (48, 1413), (2000, 2060)]);
    }

    #[test]
    fn probe_classify_accepts_system_tray_icon_marker_without_button_type() {
        let elements = vec![
            button("App1", 0, 1413),
            raw("WidgetsButton", "ToggleButton", BUTTON, 2000, 2060),
            raw("SystemTrayIcon", "Pane", 50_033, 2142, 2560),
        ];
        let snapshot = classify_elements(bar(), &elements, &[]).expect("snapshot");

        assert_eq!(snapshot.tray_left, 2142);
        assert_eq!(snapshot.buttons_right, 1413);
        assert!(snapshot.occupied.contains(&(2000, 2060)));
        assert!(snapshot.occupied.iter().all(|&(start, _)| start < 2142));
    }

    #[test]
    fn probe_classify_accepts_tray_notify_window_class_marker() {
        let elements = vec![
            button("App1", 0, 1413),
            raw("", "TrayNotifyWnd", 50_033, 2142, 2560),
        ];
        let snapshot = classify_elements(bar(), &elements, &[]).expect("snapshot");

        assert_eq!(snapshot.tray_left, 2142);
        assert_eq!(snapshot.buttons_right, 1413);
        assert!(snapshot.occupied.iter().all(|&(start, _)| start < 2142));
    }

    #[test]
    fn probe_classify_returns_none_for_empty_or_non_taskbar_elements() {
        assert!(classify_elements(bar(), &[], &[]).is_none());
        assert!(classify_elements(bar(), &[], &[widget_child()]).is_none());

        let only_panes = vec![
            raw("", "Taskbar.TaskbarFrameAutomationPeer", 50_033, 0, 2560),
            raw("", "Shell_Content", 50_033, 0, 2560),
        ];
        assert!(classify_elements(bar(), &only_panes, &[]).is_none());

        let only_buttons_on_left = vec![button("App1", 0, 1413)];
        assert!(classify_elements(bar(), &only_buttons_on_left, &[]).is_none());

        let zero_bar = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: BAR_HEIGHT,
        };
        assert!(classify_elements(zero_bar, &base_elements(), &[widget_child()]).is_none());
    }

    #[test]
    fn probe_classify_ignores_known_classes_and_invisible_elements() {
        let elements = vec![
            button("App1", 48, 1413),
            button("SystemTrayIcon", 2142, 2174),
            raw("Strip", "MonitorDeBarra.Strip", BUTTON, 1500, 1600),
            raw("Tip", "MonitorDeBarra.Tip", BUTTON, 1600, 1700),
            raw("Worker", "WorkerW", BUTTON, 1700, 1800),
            button("Empty", 1900, 1900),
            RawElement {
                name: "Hidden".to_owned(),
                class_name: "Button".to_owned(),
                automation_id: "Hidden".to_owned(),
                control_type: BUTTON,
                rect: Rect {
                    left: 1880,
                    top: 0,
                    right: 1880,
                    bottom: BAR_HEIGHT,
                },
            },
        ];
        let foreign = vec![
            ("WirelessBatteryWidget".to_owned(), rect(2085, 2142)),
            ("WorkerW".to_owned(), rect(1800, 1900)),
            ("MonitorDeBarra.Strip".to_owned(), rect(1860, 1900)),
            ("MonitorDeBarra.Tip".to_owned(), rect(1900, 1950)),
            (
                "Invisible".to_owned(),
                Rect {
                    left: 2000,
                    top: 0,
                    right: 2000,
                    bottom: BAR_HEIGHT,
                },
            ),
            ("HugeUnknown".to_owned(), rect(0, 2000)),
        ];

        let snapshot = classify_elements(bar(), &elements, &foreign).expect("snapshot");

        assert_eq!(snapshot.tray_left, 2142);
        assert_eq!(snapshot.buttons_right, 1413);
        assert_eq!(snapshot.occupied, vec![(48, 1413), (2085, 2142)]);
    }

    #[test]
    fn probe_classify_excludes_tray_area_elements_from_button_occupied_spans() {
        let mut elements = base_elements();
        elements.push(button("Network", 2300, 2350));
        elements.push(button("Volume", 2350, 2400));

        let snapshot = classify_elements(bar(), &elements, &[]).expect("snapshot");

        assert_eq!(snapshot.tray_left, 2142);
        assert_eq!(snapshot.buttons_right, 1413);
        assert!(
            snapshot
                .occupied
                .iter()
                .all(|&(start, _)| start < snapshot.tray_left),
            "elemento da bandeja virou ocupado: {:?}",
            snapshot.occupied
        );
        assert!(!snapshot.occupied.contains(&(2174, 2206)));
        assert!(!snapshot.occupied.contains(&(2300, 2350)));
    }

    #[test]
    fn probe_classify_widgets_button_is_occupied_but_not_part_of_buttons_right() {
        let elements = vec![
            raw("StartButton", "ToggleButton", BUTTON, 0, 48),
            button("App3", 1369, 1413),
            raw("WidgetsButton", "ToggleButton", BUTTON, 2000, 2060),
            button("SystemTrayIcon", 2142, 2174),
        ];

        let snapshot = classify_elements(bar(), &elements, &[]).expect("snapshot");

        assert_eq!(snapshot.buttons_right, 1413);
        assert!(snapshot.occupied.contains(&(2000, 2060)));
        assert!(snapshot.occupied.contains(&(0, 48)));
    }

    #[test]
    fn probe_classify_unknown_child_at_half_bar_width_is_excluded() {
        let elements = vec![button("App1", 0, 100), button("SystemTrayIcon", 2142, 2560)];
        let exact_half = (bar().right - bar().left) / 2;
        let foreign = vec![
            ("HalfBarOverlay".to_owned(), rect(0, exact_half)),
            ("BelowHalf".to_owned(), rect(0, exact_half - 1)),
        ];

        let snapshot = classify_elements(bar(), &elements, &foreign).expect("snapshot");

        assert!(snapshot.occupied.contains(&(0, exact_half - 1)));
        assert!(!snapshot.occupied.contains(&(0, exact_half)));
    }

    #[test]
    fn probe_constants_match_windows_uia_and_known_class_list() {
        assert_eq!(UIA_BUTTON_CONTROL_TYPE, UIA_ButtonControlTypeId.0);
        for class_name in [
            "Start",
            "TrayNotifyWnd",
            "ReBarWindow32",
            "MSTaskSwWClass",
            "MSTaskListWClass",
            "TrayDummySearchControl",
            "Windows.UI.Composition.DesktopWindowContentBridge",
            "Windows.UI.Core.CoreWindow",
            "Windows.UI.Input.InputSite.WindowClass",
            "WorkerW",
            "ClockButton",
            "TrayClockWClass",
            "TrayButton",
            "TrayShowDesktopButtonWClass",
            "MonitorDeBarra.Strip",
        ] {
            assert!(is_known_class(class_name), "{class_name}");
        }
        assert!(is_known_class("MonitorDeBarra.Tip"));
        assert!(!is_known_class("WirelessBatteryWidget"));
    }

    #[test]
    fn probe_handle_drop_stops_worker_without_waiting_full_interval() {
        let config = ProbeConfig::new(Duration::from_secs(60), Duration::from_secs(60));
        let handle = spawn_probe_with_config(config, |_snapshot| {});
        let started = Instant::now();
        drop(handle);
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(4),
            "drop do probe demorou {elapsed:?}"
        );
    }
}
