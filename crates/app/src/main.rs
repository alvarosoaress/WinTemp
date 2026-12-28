#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = monitor_de_barra::run() {
        monitor_de_barra::debug_log(&format!("falha fatal: {error}"));
        std::process::exit(1);
    }
}
