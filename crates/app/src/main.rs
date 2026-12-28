#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Flags do auxiliar de CPU rodam antes de qualquer mutex, janela ou bandeja.
    if let Some(mode) = monitor_de_barra::setup_cpu::mode_from_args(std::env::args().skip(1)) {
        std::process::exit(monitor_de_barra::setup_cpu::run_cli(mode));
    }
    if let Err(error) = monitor_de_barra::run() {
        monitor_de_barra::debug_log(&format!("falha fatal: {error}"));
        std::process::exit(1);
    }
}
