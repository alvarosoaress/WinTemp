//! Testes ao vivo da thread da barra na barra de tarefas real.
//!
//! Rodam só com `--ignored`; não alteram nada do sistema (só criam a janela filha e
//! a destroem no fim).

use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use monitor_core::domain::{
    IconKind, IndicatorKind, IndicatorState, IndicatorView, PlacementMode, WeatherIcon,
};
use monitor_de_barra::platform::taskbar::strip::STRIP_CLASS;
use monitor_de_barra::platform::taskbar::{TaskbarEvent, TaskbarHandle};
use monitor_de_barra::render::StripModel;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, FindWindowW, GetClassNameW, GetParent, IsWindowVisible,
};
use windows::core::{BOOL, PCWSTR, w};

fn model() -> StripModel {
    StripModel::new(vec![
        IndicatorView {
            kind: IndicatorKind::Gpu,
            icon: IconKind::Gpu,
            text: "45°".to_owned(),
            detail: "GPU 45 °C".to_owned(),
            state: IndicatorState::Ok,
        },
        IndicatorView {
            kind: IndicatorKind::Cpu,
            icon: IconKind::Cpu,
            text: "52°".to_owned(),
            detail: "CPU 52 °C".to_owned(),
            state: IndicatorState::Ok,
        },
        IndicatorView {
            kind: IndicatorKind::Weather,
            icon: IconKind::Weather(WeatherIcon::ClearDay),
            text: "28°".to_owned(),
            detail: "Céu limpo · 28 °C".to_owned(),
            state: IndicatorState::Ok,
        },
    ])
}

fn class_of(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buffer[..len as usize])
    }
}

fn taskbar() -> Option<HWND> {
    let hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
    if hwnd.0.is_null() { None } else { Some(hwnd) }
}

struct ChildScan {
    taskbar: HWND,
    class: &'static str,
    found: Vec<(HWND, bool)>,
}

unsafe extern "system" fn child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let scan = unsafe { &mut *(lparam.0 as *mut ChildScan) };
    if unsafe { GetParent(hwnd) }.ok() == Some(scan.taskbar)
        && class_of(hwnd).eq_ignore_ascii_case(scan.class)
    {
        scan.found
            .push((hwnd, unsafe { IsWindowVisible(hwnd) }.as_bool()));
    }
    BOOL(1)
}

fn strip_children(taskbar: HWND) -> Vec<(HWND, bool)> {
    let mut scan = ChildScan {
        taskbar,
        class: STRIP_CLASS,
        found: Vec::new(),
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(taskbar),
            Some(child_proc),
            LPARAM(&mut scan as *mut ChildScan as isize),
        );
    }
    scan.found
}

struct TopScan {
    prefix: &'static str,
    classes: Vec<String>,
}

unsafe extern "system" fn top_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let scan = unsafe { &mut *(lparam.0 as *mut TopScan) };
    let class = class_of(hwnd);
    if class.starts_with(scan.prefix) {
        scan.classes.push(class);
    }
    BOOL(1)
}

fn monitor_top_windows() -> Vec<String> {
    let mut scan = TopScan {
        prefix: "MonitorDeBarra.",
        classes: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(top_proc), LPARAM(&mut scan as *mut TopScan as isize));
    }
    scan.classes
}

fn wait_event(
    receiver: &Receiver<TaskbarEvent>,
    timeout: Duration,
    predicate: impl Fn(TaskbarEvent) -> bool,
) -> Option<TaskbarEvent> {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        match receiver.recv_timeout(remaining) {
            Ok(event) if predicate(event) => return Some(event),
            Ok(_) => continue,
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

#[test]
#[ignore = "usa a barra de tarefas real; rodar com --ignored"]
fn live_strip_shows_places_tray_only_hides_and_shutdown_cleans_up() {
    let taskbar = taskbar().expect("Shell_TrayWnd deveria existir");
    assert!(
        strip_children(taskbar).is_empty(),
        "já existe uma faixa MonitorDeBarra.Strip; feche o demo antes do teste"
    );

    let (sender, receiver) = mpsc::channel();
    let mut handle = TaskbarHandle::spawn(sender);

    let started = Instant::now();
    handle.set_model(model());
    let first = wait_event(&receiver, Duration::from_secs(8), |event| {
        matches!(event, TaskbarEvent::PlacementChanged(PlacementMode::Full))
    });
    assert!(first.is_some(), "faixa não apareceu em 8 s");
    println!("PlacementChanged(Full) em {:?}", started.elapsed());

    let children = strip_children(taskbar);
    assert_eq!(
        children.len(),
        1,
        "deveria haver exatamente uma faixa: {children:?}"
    );
    assert!(children[0].1, "faixa deveria estar visível");

    // TrayOnly força Hidden na hora (sem esperar 3 s).
    let tray_requested = Instant::now();
    handle.set_tray_only(true);
    let hidden = wait_event(&receiver, Duration::from_secs(2), |event| {
        matches!(event, TaskbarEvent::PlacementChanged(PlacementMode::Hidden))
    });
    assert!(
        hidden.is_some(),
        "TrayOnly deveria emitir PlacementChanged(Hidden)"
    );
    println!("TrayOnly -> Hidden em {:?}", tray_requested.elapsed());
    assert!(
        strip_children(taskbar).iter().all(|(_, visible)| !visible),
        "faixa deveria estar oculta"
    );

    // Soltar o TrayOnly volta pela histerese: 3 snapshots em pelo menos 10 s, com o
    // probe em fallback de 5 s.
    let released = Instant::now();
    handle.set_tray_only(false);
    let back = wait_event(&receiver, Duration::from_secs(20), |event| {
        matches!(event, TaskbarEvent::PlacementChanged(PlacementMode::Full))
    });
    assert!(back.is_some(), "faixa não voltou depois de soltar TrayOnly");
    let recovery = released.elapsed();
    println!("TrayOnly liberado -> Full em {recovery:?}");
    assert!(
        recovery >= Duration::from_secs(10),
        "recuperação não pode ser mais rápida que 10 s: {recovery:?}"
    );
    assert!(
        strip_children(taskbar).iter().any(|(_, visible)| *visible),
        "faixa deveria estar visível de novo"
    );

    // Atualizar o modelo e acordar o probe não duplica a janela.
    handle.set_model(model());
    handle.refresh_probe();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        strip_children(taskbar).len(),
        1,
        "não pode duplicar a faixa"
    );

    // Encerramento gracioso destrói a faixa e não deixa janela MonitorDeBarra.*.
    handle.shutdown();
    assert!(
        strip_children(taskbar).is_empty(),
        "shutdown deixou faixa órfã: {:?}",
        strip_children(taskbar)
    );
    assert!(
        monitor_top_windows().is_empty(),
        "shutdown deixou janelas MonitorDeBarra.*: {:?}",
        monitor_top_windows()
    );
}
