//! Enumeração de monitores e resolução da barra de tarefas alvo.

use std::ffi::c_void;
use std::mem::size_of;

use monitor_core::config::{Language, MonitorChoice, resolve_monitor_device};
use monitor_core::domain::MonitorInfo;
use monitor_core::i18n::strings;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, IsWindowVisible, MONITORINFOF_PRIMARY,
};
use windows::core::BOOL;

use crate::platform::taskbar::strip;

/// Número extraído dos dígitos ASCII finais do dispositivo (`\\.\DISPLAY12` -> `12`).
pub fn monitor_number(device: &str) -> Option<u32> {
    let start = device
        .char_indices()
        .rev()
        .take_while(|&(_, ch)| ch.is_ascii_digit())
        .last()
        .map(|(index, _)| index)?;
    device[start..].parse::<u32>().ok()
}

/// Rótulo do monitor para a interface (`Monitor 1 · 2560×1440 (primary)`).
pub fn monitor_label(
    device: &str,
    width: i32,
    height: i32,
    primary: bool,
    language: Language,
) -> String {
    let prefix = match monitor_number(device) {
        Some(number) => format!("Monitor {number}"),
        None => "Monitor".to_owned(),
    };
    let suffix = if primary {
        strings(language).monitor_primary_suffix
    } else {
        ""
    };
    format!("{prefix} · {width}×{height}{suffix}")
}

struct MonitorEnumeration {
    monitors: Vec<MonitorInfo>,
    language: Language,
}

/// Enumera os monitores detectados, ordenados por número e depois por dispositivo.
pub fn enumerate_monitors(language: Language) -> Vec<MonitorInfo> {
    let mut enumeration = MonitorEnumeration {
        monitors: Vec::new(),
        language,
    };
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(monitor_proc),
            LPARAM(&mut enumeration as *mut MonitorEnumeration as isize),
        );
    }
    let taskbars: Vec<String> = taskbar_candidates()
        .into_iter()
        .map(|(_, device)| device)
        .collect();
    let mut monitors = enumeration.monitors;
    mark_taskbars(&mut monitors, &taskbars);
    monitors.sort_by_key(|monitor| {
        (
            monitor_number(&monitor.device).unwrap_or(u32::MAX),
            monitor.device.clone(),
        )
    });
    monitors
}

/// Marca em cada monitor se há barra de tarefas no seu dispositivo.
///
/// Lista vazia de barras (enumeração transitória do Windows) mantém todos como tendo
/// barra, por proteção; fora isso vale a presença exata do dispositivo.
fn mark_taskbars(monitors: &mut [MonitorInfo], taskbars: &[String]) {
    if taskbars.is_empty() {
        for monitor in monitors.iter_mut() {
            monitor.has_taskbar = true;
        }
        return;
    }
    for monitor in monitors.iter_mut() {
        monitor.has_taskbar = taskbars.iter().any(|device| device == &monitor.device);
    }
}

/// Devolve o primeiro HWND candidato cujo dispositivo é `target_device`.
pub fn pick_taskbar(target_device: &str, candidates: &[(isize, String)]) -> Option<isize> {
    candidates
        .iter()
        .find(|(_, device)| device == target_device)
        .map(|(taskbar, _)| *taskbar)
}

/// HWND candidato do dispositivo resolvido (`None` sem dispositivo ou sem candidato).
fn pick_for_device(target_device: Option<&str>, candidates: &[(isize, String)]) -> Option<isize> {
    target_device.and_then(|device| pick_taskbar(device, candidates))
}

/// Dispositivo do monitor que contém a janela da barra de tarefas.
pub fn taskbar_device(taskbar: HWND) -> Option<String> {
    let monitor = unsafe { MonitorFromWindow(taskbar, MONITOR_DEFAULTTONEAREST) };
    if monitor.0.is_null() {
        return None;
    }
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut MONITORINFO) }.as_bool() {
        return None;
    }
    Some(sz_device(&info.szDevice))
}

/// Janela da barra de tarefas e dispositivo do monitor correspondente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskbarTarget {
    pub hwnd: HWND,
    pub device: String,
}

/// Resolve a barra de tarefas do monitor escolhido, com fallback para a barra principal.
pub fn resolve_taskbar(choice: &MonitorChoice) -> Option<TaskbarTarget> {
    let monitors = enumerate_monitors(Language::default());
    let device = resolve_monitor_device(choice, &monitors);
    let candidates = taskbar_candidates();
    let hwnd = match pick_for_device(device.as_deref(), &candidates) {
        Some(raw) => HWND(raw as *mut c_void),
        None => strip::find_taskbar()?,
    };
    let device = taskbar_device(hwnd).or(device).unwrap_or_default();
    Some(TaskbarTarget { hwnd, device })
}

fn sz_device(raw: &[u16; 32]) -> String {
    let len = raw.iter().position(|&unit| unit == 0).unwrap_or(raw.len());
    String::from_utf16_lossy(&raw[..len])
}

unsafe extern "system" fn monitor_proc(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let enumeration = unsafe { &mut *(lparam.0 as *mut MonitorEnumeration) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut MONITORINFO) }.as_bool() {
        let device = sz_device(&info.szDevice);
        let rect = info.monitorInfo.rcMonitor;
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let primary = info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
        let label = monitor_label(&device, width, height, primary, enumeration.language);
        enumeration.monitors.push(MonitorInfo {
            device,
            label,
            primary,
            has_taskbar: false,
        });
    }
    BOOL(1)
}

unsafe extern "system" fn taskbar_candidate_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let mut buffer = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if len <= 0 {
        return BOOL(1);
    }
    let class_name = String::from_utf16_lossy(&buffer[..len as usize]);
    if !class_name.eq_ignore_ascii_case("Shell_TrayWnd")
        && !class_name.eq_ignore_ascii_case("Shell_SecondaryTrayWnd")
    {
        return BOOL(1);
    }
    let Some(device) = taskbar_device(hwnd) else {
        return BOOL(1);
    };
    let candidates = unsafe { &mut *(lparam.0 as *mut Vec<(isize, String)>) };
    candidates.push((hwnd.0 as isize, device));
    BOOL(1)
}

fn taskbar_candidates() -> Vec<(isize, String)> {
    let mut candidates = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(taskbar_candidate_proc),
            LPARAM(&mut candidates as *mut Vec<(isize, String)> as isize),
        );
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_number_parses_trailing_ascii_digits() {
        assert_eq!(monitor_number("\\\\.\\DISPLAY12"), Some(12));
        assert_eq!(monitor_number("DISPLAY"), None);
        assert_eq!(monitor_number("\\\\.\\DISPLAY0"), Some(0));
    }

    #[test]
    fn monitor_label_formats_number_resolution_and_primary() {
        assert_eq!(
            monitor_label("\\\\.\\DISPLAY1", 2560, 1440, true, Language::English),
            "Monitor 1 · 2560×1440 (primary)"
        );
        assert_eq!(
            monitor_label(
                "\\\\.\\DISPLAY1",
                2560,
                1440,
                true,
                Language::PortugueseBrazil
            ),
            "Monitor 1 · 2560×1440 (principal)"
        );
        assert_eq!(
            monitor_label("\\\\.\\DISPLAY1", 2560, 1440, false, Language::English),
            "Monitor 1 · 2560×1440"
        );
        assert_eq!(
            monitor_label("\\\\.\\NO_NUMBER", 1920, 1080, false, Language::English),
            "Monitor · 1920×1080"
        );
    }

    #[test]
    fn pick_taskbar_returns_first_matching_candidate() {
        let candidates = [
            (10, "\\\\.\\DISPLAY1".to_owned()),
            (20, "\\\\.\\DISPLAY2".to_owned()),
            (30, "\\\\.\\DISPLAY2".to_owned()),
        ];
        assert_eq!(pick_taskbar("\\\\.\\DISPLAY2", &candidates), Some(20));
        assert_eq!(pick_taskbar("\\\\.\\DISPLAY3", &candidates), None);
        assert_eq!(pick_taskbar("\\\\.\\DISPLAY1", &[]), None);
    }

    fn monitor(device: &str) -> MonitorInfo {
        MonitorInfo {
            device: device.to_owned(),
            label: device.to_owned(),
            primary: device.ends_with('1'),
            has_taskbar: false,
        }
    }

    #[test]
    fn mark_taskbars_uses_exact_device_membership() {
        let mut monitors = vec![monitor("\\\\.\\DISPLAY1"), monitor("\\\\.\\DISPLAY2")];
        let taskbars = vec!["\\\\.\\DISPLAY1".to_owned()];
        mark_taskbars(&mut monitors, &taskbars);
        assert!(monitors[0].has_taskbar);
        assert!(!monitors[1].has_taskbar);
    }

    #[test]
    fn mark_taskbars_keeps_all_monitors_when_enumeration_returns_none() {
        let mut monitors = vec![monitor("\\\\.\\DISPLAY1"), monitor("\\\\.\\DISPLAY2")];
        mark_taskbars(&mut monitors, &[]);
        assert!(monitors.iter().all(|monitor| monitor.has_taskbar));
    }

    #[test]
    fn pick_for_device_requires_resolved_device_and_matching_candidate() {
        let candidates = [
            (10, "\\\\.\\DISPLAY1".to_owned()),
            (20, "\\\\.\\DISPLAY2".to_owned()),
        ];
        assert_eq!(
            pick_for_device(Some("\\\\.\\DISPLAY2"), &candidates),
            Some(20)
        );
        assert_eq!(pick_for_device(Some("\\\\.\\DISPLAY9"), &candidates), None);
        assert_eq!(pick_for_device(None, &candidates), None);
    }
}
