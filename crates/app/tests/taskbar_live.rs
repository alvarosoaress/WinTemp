//! Testes ao vivo da thread da barra na barra de tarefas real.
//!
//! Rodam só com `--ignored`; não alteram nada do sistema (só criam a janela filha e
//! a destroem no fim).

use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use monitor_core::domain::{
    IconKind, IndicatorKind, IndicatorState, IndicatorView, PlacementMode, WeatherIcon,
};
use monitor_de_barra::platform::taskbar::host::HOST_CLASS;
use monitor_de_barra::platform::taskbar::strip::STRIP_CLASS;
use monitor_de_barra::platform::taskbar::{TaskbarEvent, TaskbarHandle};
use monitor_de_barra::render::StripModel;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEINPUT, SendInput, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, FindWindowW, GetClassNameW, GetParent, GetWindowRect,
    IsWindowVisible, PostMessageW, SetCursorPos, WM_CLOSE, WM_RBUTTONUP,
};
use windows::core::{BOOL, PCWSTR, w};

/// Os testes ao vivo compartilham a mesma barra de tarefas: rodam um por vez.
static LIVE_LOCK: Mutex<()> = Mutex::new(());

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

fn wait_until(timeout: Duration, predicate: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if predicate() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn visible_strip(taskbar: HWND) -> Option<HWND> {
    strip_children(taskbar)
        .into_iter()
        .find(|(_, visible)| *visible)
        .map(|(hwnd, _)| hwnd)
}

/// O evento `PlacementChanged` sai antes de `ShowWindow`/`UpdateLayeredWindow` no mesmo
/// ciclo; o teste espera a janela ficar visível em vez de conferir no mesmo instante.
fn wait_visible_strip(taskbar: HWND) -> HWND {
    assert!(
        wait_until(Duration::from_millis(800), || visible_strip(taskbar)
            .is_some()),
        "faixa não ficou visível a tempo: {:?}",
        strip_children(taskbar)
    );
    visible_strip(taskbar).expect("faixa visível")
}

/// Abre o menu de contexto da faixa postando WM_RBUTTONUP com o cursor sobre ela.
fn open_context_menu(strip: HWND) {
    let mut rect = RECT::default();
    assert!(
        unsafe { GetWindowRect(strip, &mut rect) }.is_ok(),
        "GetWindowRect da faixa falhou"
    );
    let cx = (rect.left + rect.right) / 2;
    let cy = (rect.top + rect.bottom) / 2;
    let _ = unsafe { SetCursorPos(cx, cy) };
    let posted = unsafe { PostMessageW(Some(strip), WM_RBUTTONUP, WPARAM(0), LPARAM(0)) };
    assert!(
        posted.is_ok(),
        "PostMessageW(WM_RBUTTONUP) falhou: {posted:?}"
    );
    // Dá tempo de o laço modal do menu começar na thread da barra.
    thread::sleep(Duration::from_millis(350));
}

fn send_mouse_button(flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) -> u32 {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) }
}

fn send_escape() {
    let mut inputs = Vec::new();
    for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_ESCAPE,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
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
            Ok(event) if predicate(event.clone()) => return Some(event),
            Ok(_) => continue,
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

#[test]
#[ignore = "usa a barra de tarefas real; rodar com --ignored"]
fn live_strip_shows_places_tray_only_hides_and_shutdown_cleans_up() {
    let _serial = LIVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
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

    let strip = wait_visible_strip(taskbar);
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
        wait_until(Duration::from_millis(800), || {
            strip_children(taskbar).iter().all(|(_, visible)| !visible)
        }),
        "faixa deveria estar oculta: {:?}",
        strip_children(taskbar)
    );

    // Soltar o TrayOnly volta na hora: o host aplica o próximo snapshot fresco
    // (dispara o probe) sem esperar a histerese automática de 3 snapshots/10 s.
    let released = Instant::now();
    handle.set_tray_only(false);
    let back = wait_event(&receiver, Duration::from_secs(5), |event| {
        matches!(event, TaskbarEvent::PlacementChanged(PlacementMode::Full))
    });
    assert!(back.is_some(), "faixa não voltou depois de soltar TrayOnly");
    let recovery = released.elapsed();
    println!("TrayOnly liberado -> Full em {recovery:?}");
    assert!(
        recovery < Duration::from_secs(3),
        "volta manual deveria ser imediata: {recovery:?}"
    );
    assert!(
        wait_until(Duration::from_millis(800), || {
            strip_children(taskbar).iter().any(|(_, visible)| *visible)
        }),
        "faixa deveria estar visível de novo: {:?}",
        strip_children(taskbar)
    );
    assert_eq!(
        strip_children(taskbar).first().map(|(hwnd, _)| *hwnd),
        Some(strip)
    );

    // Atualizar o modelo e acordar o probe não duplica a janela.
    handle.set_model(model());
    handle.refresh_probe();
    thread::sleep(Duration::from_millis(400));
    assert_eq!(
        strip_children(taskbar).len(),
        1,
        "não pode duplicar a faixa"
    );

    // Hover e cliques numa área VAZIA do segmento (não sobre ícone/texto): a janela
    // em camadas só recebe mouse onde o alfa > 0, então isto prova o preenchimento
    // de hit-test do segmento. ~7 px à direita da borda esquerda: depois do padding
    // externo (4 DIP) e antes do ícone (que começa em 10 DIP), em escala 1.0.
    let mut rect = RECT::default();
    assert!(unsafe { GetWindowRect(strip, &mut rect) }.is_ok());
    let height = rect.bottom - rect.top;
    let blank_x = rect.left + ((height * 7) / 32).max(6);
    let blank_y = (rect.top + rect.bottom) / 2;
    while receiver.try_recv().is_ok() {}
    let moved = unsafe { SetCursorPos(blank_x, blank_y) };
    assert!(moved.is_ok(), "SetCursorPos falhou");
    let hover = wait_event(&receiver, Duration::from_secs(2), |event| {
        matches!(event, TaskbarEvent::HoverChanged(Some(IndicatorKind::Gpu)))
    });
    assert!(
        hover.is_some(),
        "hover em área vazia do segmento GPU não chegou (alfa 0?)"
    );
    let clicked = {
        let down = send_mouse_button(MOUSEEVENTF_LEFTDOWN);
        let up = send_mouse_button(MOUSEEVENTF_LEFTUP);
        assert_eq!((down, up), (1, 1), "SendInput do clique esquerdo falhou");
        wait_event(&receiver, Duration::from_secs(2), |event| {
            matches!(event, TaskbarEvent::SegmentClicked(IndicatorKind::Gpu))
        })
    };
    assert!(
        clicked.is_some(),
        "clique esquerdo em área vazia do segmento GPU não chegou"
    );
    println!("Hover e clique esquerdo em área vazia do segmento GPU: OK");

    // Clique direito na mesma área vazia abre o menu nativo; Esc fecha.
    let _ = send_mouse_button(MOUSEEVENTF_RIGHTDOWN);
    let _ = send_mouse_button(MOUSEEVENTF_RIGHTUP);
    thread::sleep(Duration::from_millis(350));
    let menu = unsafe { FindWindowW(w!("#32768"), PCWSTR::null()) };
    assert!(
        menu.is_ok(),
        "clique direito em área vazia não abriu o menu nativo"
    );
    send_escape();
    assert!(
        wait_until(Duration::from_secs(2), || unsafe {
            FindWindowW(w!("#32768"), PCWSTR::null()).is_err()
        }),
        "menu nativo não fechou com Esc"
    );
    println!("Clique direito em área vazia do segmento GPU abriu o menu: OK");
    // Move o cursor para fora da faixa antes de continuar.
    let _ = unsafe { SetCursorPos(10, 10) };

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

/// Regressão do achado 2: `WM_CLOSE` (ex.: taskkill gracioso) e `Shutdown` do coordenador
/// com o menu de contexto aberto não podem liberar o `HostState` durante o laço modal de
/// `TrackPopupMenuEx`. O encerramento é adiado, o menu é encerrado com `EndMenu`, a janela
/// oculta é destruída depois e nenhuma janela sobra.
#[test]
#[ignore = "usa a barra de tarefas real; rodar com --ignored"]
fn live_close_and_shutdown_during_open_menu_stay_safe() {
    let _serial = LIVE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let taskbar = taskbar().expect("Shell_TrayWnd deveria existir");
    assert!(strip_children(taskbar).is_empty(), "já existe faixa aberta");

    // Cenário 1: WM_CLOSE na janela oculta enquanto o menu modal está aberto.
    let (sender, receiver) = mpsc::channel();
    let mut handle = TaskbarHandle::spawn(sender);
    handle.set_model(model());
    assert!(
        wait_event(&receiver, Duration::from_secs(8), |event| matches!(
            event,
            TaskbarEvent::PlacementChanged(PlacementMode::Full)
        ))
        .is_some(),
        "faixa não apareceu antes do cenário de WM_CLOSE"
    );
    let strip = wait_visible_strip(taskbar);
    open_context_menu(strip);
    let host = unsafe { FindWindowW(w!("MonitorDeBarra.Host"), PCWSTR::null()) }
        .expect("janela oculta MonitorDeBarra.Host");
    assert_eq!(class_of(host), HOST_CLASS);
    let posted = unsafe { PostMessageW(Some(host), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    assert!(posted.is_ok(), "PostMessageW(WM_CLOSE) falhou: {posted:?}");
    assert!(
        wait_until(Duration::from_secs(3), || {
            monitor_top_windows().is_empty() && strip_children(taskbar).is_empty()
        }),
        "WM_CLOSE com menu aberto não encerrou em 3 s: top={:?} strip={:?}",
        monitor_top_windows(),
        strip_children(taskbar)
    );
    println!("WM_CLOSE com menu aberto encerrou sem travar");
    handle.shutdown();
    assert!(monitor_top_windows().is_empty());

    // Cenário 2: Shutdown do coordenador (TaskbarHandle::shutdown de outra thread) com o
    // menu aberto: precisa retornar rápido, sem esperar o usuário fechar o menu.
    let (sender2, receiver2) = mpsc::channel();
    let mut handle2 = TaskbarHandle::spawn(sender2);
    handle2.set_model(model());
    assert!(
        wait_event(&receiver2, Duration::from_secs(8), |event| matches!(
            event,
            TaskbarEvent::PlacementChanged(PlacementMode::Full)
        ))
        .is_some(),
        "faixa não apareceu antes do cenário de Shutdown"
    );
    let strip2 = wait_visible_strip(taskbar);
    open_context_menu(strip2);
    let (finished_tx, finished_rx) = mpsc::channel();
    let starter = Instant::now();
    let joiner = thread::spawn(move || {
        handle2.shutdown();
        let _ = finished_tx.send(());
    });
    let returned = finished_rx.recv_timeout(Duration::from_secs(3));
    assert!(
        returned.is_ok(),
        "shutdown com menu aberto não retornou em 3 s"
    );
    joiner.join().expect("thread de shutdown entrou em pânico");
    println!(
        "Shutdown com menu aberto retornou em {:?}",
        starter.elapsed()
    );
    assert!(
        wait_until(Duration::from_secs(2), || {
            monitor_top_windows().is_empty() && strip_children(taskbar).is_empty()
        }),
        "Shutdown com menu aberto deixou janelas: top={:?} strip={:?}",
        monitor_top_windows(),
        strip_children(taskbar)
    );
}
