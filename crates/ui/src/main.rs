#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Processo do painel GPUI do Monitor de Barra.
//!
//! Conecta ao named pipe do usuário atual com timeout de 2 s, envia o `Hello`
//! (protocolo, PID e `--tab`) e só então abre a janela. Falha de conexão mostra
//! a mensagem nativa em pt-BR e sai com código 2. O processo nunca esconde a
//! janela: fechar a última janela (ou receber `Shutdown`/desconexão) encerra.

use std::time::Duration;

use monitor_core::ui_ipc::PanelTab;
use monitor_de_barra_ui::panel_app;
use monitor_de_barra_ui::pipe_client::PanelClient;
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONWARNING, MB_OK, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::w;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

fn main() {
    let tab = parse_tab();
    let client = match connect_panel() {
        Ok(client) => client,
        Err(error) => {
            eprintln!("monitor-de-barra-ui: falha ao conectar ao pipe: {error}");
            show_connection_error();
            std::process::exit(2);
        }
    };
    if let Err(error) = client.send_hello(tab) {
        eprintln!("monitor-de-barra-ui: falha ao enviar Hello: {error}");
        show_connection_error();
        std::process::exit(2);
    }
    panel_app::run(tab, client);
}

fn connect_panel() -> Result<PanelClient, String> {
    let name =
        monitor_core::ui_transport::default_pipe_name().map_err(|error| error.to_string())?;
    PanelClient::connect(&name, CONNECT_TIMEOUT).map_err(|error| error.to_string())
}

fn parse_tab() -> Option<PanelTab> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--tab" {
            if let Some(value) = args.next()
                && let Some(tab) = PanelTab::from_arg(&value)
            {
                return Some(tab);
            }
        } else if let Some(value) = arg.strip_prefix("--tab=")
            && let Some(tab) = PanelTab::from_arg(value)
        {
            return Some(tab);
        }
    }
    None
}

fn show_connection_error() {
    unsafe {
        let _ = MessageBoxW(
            None,
            w!("Abra o Monitor de Barra pela bandeja"),
            w!("Monitor de Barra"),
            MESSAGEBOX_STYLE(MB_OK.0 | MB_ICONWARNING.0),
        );
    }
}
