//! Demo visual da faixa na barra de tarefas real.
//!
//! Sobe a thread da barra com um modelo falso (`GPU 45°`, `CPU 52°`, `28°`) e fica vivo
//! até Ctrl+C. Imprime os eventos que a faixa manda ao backend (hover, clique, menu).
//! Opcional: `--light` ou `--dark` força o tema da barra para captura de tela.

use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

use monitor_core::domain::{IconKind, IndicatorKind, IndicatorState, IndicatorView, WeatherIcon};
use monitor_de_barra::platform::taskbar::{TaskbarEvent, TaskbarHandle};
use monitor_de_barra::render::StripModel;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (sender, receiver) = mpsc::channel::<TaskbarEvent>();
    let mut handle = TaskbarHandle::spawn(sender);

    let model = StripModel::new(vec![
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
    ]);
    handle.set_model(model);

    if args.iter().any(|arg| arg == "--light") {
        handle.set_theme_bar(true);
    }
    if args.iter().any(|arg| arg == "--dark") {
        handle.set_theme_bar(false);
    }

    println!(
        "strip_demo: faixa GPU 45° / CPU 52° / 28° na barra; hover, clique esquerdo e menu direito emitem eventos; Ctrl+C para sair."
    );
    let _ = std::io::stdout().flush();

    loop {
        match receiver.recv_timeout(Duration::from_millis(250)) {
            Ok(event) => {
                println!("evento: {event:?}");
                let _ = std::io::stdout().flush();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    handle.shutdown();
}
