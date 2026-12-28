//! Leitura ao vivo do probe UIA na barra de tarefas real.
//!
//! Roda só com `--ignored`; imprime o snapshot sem gravar nada no sistema.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use monitor_core::config::MonitorChoice;
use monitor_de_barra::platform::monitor::resolve_taskbar;
use monitor_de_barra::platform::taskbar::probe::spawn_probe;

#[test]
#[ignore = "lê a barra de tarefas real; rodar com --ignored"]
fn live_probe_prints_snapshot() {
    let (sender, receiver) = mpsc::channel();
    let started = Instant::now();
    let handle = spawn_probe(move |snapshot| {
        let _ = sender.send(snapshot);
    });
    let target = resolve_taskbar(&MonitorChoice::Primary);
    handle.set_taskbar(target.map(|t| t.hwnd.0 as isize));

    let snapshot = receiver
        .recv_timeout(Duration::from_secs(4))
        .expect("nenhum snapshot UIA em 4 s");
    let elapsed = started.elapsed();
    drop(handle);

    println!(
        "taskbar={} orientation={:?} bar=({},{}..{},{}) tray_left={} buttons_right={} occupied={:?} elapsed={:?}",
        snapshot.taskbar,
        snapshot.orientation,
        snapshot.bar.left,
        snapshot.bar.top,
        snapshot.bar.right,
        snapshot.bar.bottom,
        snapshot.tray_left,
        snapshot.buttons_right,
        snapshot.occupied,
        elapsed,
    );

    assert!(
        snapshot.tray_left > snapshot.bar.left && snapshot.tray_left <= snapshot.bar.right,
        "tray_left fora da barra: {:?}",
        snapshot
    );
    assert!(
        snapshot.buttons_right < snapshot.tray_left,
        "buttons_right deveria ficar antes da bandeja: {:?}",
        snapshot
    );
}
