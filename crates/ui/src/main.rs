#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Stub do painel GPUI 0.3.0 do Monitor de Barra.
//!
//! Conecta ao named pipe do usuário atual, manda `Hello`, espera `Welcome` e abre uma
//! janela de 600×680 com o nome da aba. `Focus` ativa a janela; `Shutdown`, fim do pipe
//! ou fechamento da janela encerram o processo. Nenhum `Application` é recriado.

use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use gpui::{
    App, AsyncApp, Bounds, Context, IntoElement, QuitMode, Render, SharedString, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use monitor_core::domain::{ReadingState, format_temp_full};
use monitor_core::ui_ipc::{
    AppSnapshot, PanelTab, UI_PROTOCOL_VERSION, UiClientMessage, UiHello, UiServerMessage,
};
use monitor_core::ui_transport::{PipeReader, UiClient};
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONWARNING, MB_OK, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::w;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const WINDOW_WIDTH: f32 = 600.0;
const WINDOW_HEIGHT: f32 = 680.0;
const WINDOW_TITLE: &str = "Monitor de Barra";
const BACKGROUND: u32 = 0xF3F3F3;
const TEXT_PRIMARY: u32 = 0x1B1B1B;
const TEXT_SECONDARY: u32 = 0x5D5D5D;

#[derive(Debug, Clone)]
enum UiEvent {
    Snapshot(Box<AppSnapshot>),
    Focus,
    Shutdown,
    Disconnected(String),
}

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
    let (reader, mut writer) = match client.split() {
        Ok(parts) => parts,
        Err(error) => {
            eprintln!("monitor-de-barra-ui: falha ao separar o pipe: {error}");
            show_connection_error();
            std::process::exit(2);
        }
    };

    let hello = UiClientMessage::Hello(UiHello {
        protocol_version: UI_PROTOCOL_VERSION,
        pid: std::process::id(),
        tab: Some(tab),
    });
    if let Err(error) = writer.write_frame(&hello) {
        eprintln!("monitor-de-barra-ui: falha ao enviar Hello: {error}");
        show_connection_error();
        std::process::exit(2);
    }

    let (event_tx, event_rx) = async_channel::unbounded::<UiEvent>();
    if let Err(error) = thread::Builder::new()
        .name("ui-pipe".to_owned())
        .spawn(move || reader_loop(reader, event_tx))
    {
        eprintln!("monitor-de-barra-ui: falha ao criar thread do pipe: {error}");
        show_connection_error();
        std::process::exit(2);
    }

    run_ui(tab, event_rx);
}

fn connect_panel() -> Result<UiClient, String> {
    let name = monitor_core::ui_transport::default_pipe_name().map_err(|e| e.to_string())?;
    UiClient::connect(&name, CONNECT_TIMEOUT).map_err(|e| e.to_string())
}

fn parse_tab() -> PanelTab {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--tab" {
            if let Some(value) = args.next()
                && let Some(tab) = PanelTab::from_arg(&value)
            {
                return tab;
            }
        } else if let Some(value) = arg.strip_prefix("--tab=")
            && let Some(tab) = PanelTab::from_arg(value)
        {
            return tab;
        }
    }
    PanelTab::Panel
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

fn reader_loop(mut reader: PipeReader, events: Sender<UiEvent>) {
    loop {
        match reader.read_frame::<UiServerMessage>() {
            Ok(UiServerMessage::Welcome { snapshot, .. })
            | Ok(UiServerMessage::Snapshot(snapshot)) => {
                if events
                    .send_blocking(UiEvent::Snapshot(Box::new(snapshot)))
                    .is_err()
                {
                    break;
                }
            }
            Ok(UiServerMessage::CommandResult { .. }) => {
                // O stub desta tarefa não envia comandos; a Task 12 trata os resultados.
            }
            Ok(UiServerMessage::Focus) => {
                if events.send_blocking(UiEvent::Focus).is_err() {
                    break;
                }
            }
            Ok(UiServerMessage::Shutdown) => {
                let _ = events.send_blocking(UiEvent::Shutdown);
                break;
            }
            Ok(UiServerMessage::ProtocolMismatch { supported }) => {
                let _ = events.send_blocking(UiEvent::Disconnected(format!(
                    "versão do protocolo incompatível; suportado: {supported}"
                )));
                break;
            }
            Err(error) => {
                let _ = events.send_blocking(UiEvent::Disconnected(error.to_string()));
                break;
            }
        }
    }
}

fn tab_label(tab: PanelTab) -> &'static str {
    match tab {
        PanelTab::Panel => "Painel",
        PanelTab::Climate => "Clima",
        PanelTab::System => "Sistema",
    }
}

struct PanelView {
    tab: PanelTab,
    connected: bool,
    snapshot: Option<AppSnapshot>,
}

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let status = if self.connected {
            format!("Conectado: {}", tab_label(self.tab))
        } else {
            "Conectando ao Monitor de Barra…".to_owned()
        };
        let mut root = div()
            .size_full()
            .bg(rgb(BACKGROUND))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .child(
                div()
                    .text_xl()
                    .text_color(rgb(TEXT_PRIMARY))
                    .child(SharedString::from(status)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(SharedString::from(format!(
                        "Monitor de Barra — {}",
                        tab_label(self.tab)
                    ))),
            );
        if let Some(snapshot) = &self.snapshot {
            root = root
                .child(
                    div()
                        .text_base()
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(SharedString::from(indicators_line(snapshot))),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(SharedString::from(temps_line(snapshot))),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(SharedString::from(place_line(snapshot))),
                );
        }
        root
    }
}

fn indicators_line(snapshot: &AppSnapshot) -> String {
    if snapshot.indicators.is_empty() {
        return "Nenhum indicador visível".to_owned();
    }
    snapshot
        .indicators
        .iter()
        .map(|view| view.text.as_str())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn reading_value(state: &ReadingState) -> String {
    match state {
        ReadingState::Ok { value_c, .. } | ReadingState::Stale { value_c, .. } => {
            format_temp_full(*value_c)
        }
        ReadingState::Loading | ReadingState::Unavailable(_) | ReadingState::Error => {
            "—".to_owned()
        }
    }
}

fn temps_line(snapshot: &AppSnapshot) -> String {
    let weather = snapshot
        .weather
        .temp_c
        .map(format_temp_full)
        .unwrap_or_else(|| "—".to_owned());
    format!(
        "GPU {} · CPU {} · Clima {}",
        reading_value(&snapshot.readings.gpu),
        reading_value(&snapshot.readings.cpu),
        weather
    )
}

fn place_line(snapshot: &AppSnapshot) -> String {
    match &snapshot.weather.place {
        Some(place) => format!("Localização: {}", place.name),
        None => "Localização: —".to_owned(),
    }
}

fn run_ui(tab: PanelTab, events: Receiver<UiEvent>) {
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(WINDOW_TITLE.into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                is_minimizable: false,
                ..Default::default()
            };
            let opening = cx.open_window(options, move |_window, cx| {
                cx.new(|_cx| PanelView {
                    tab,
                    connected: false,
                    snapshot: None,
                })
            });

            cx.spawn(async move |cx: &mut AsyncApp| {
                let window = match opening.await {
                    Ok(window) => window,
                    Err(_) => {
                        cx.update(|cx| cx.quit());
                        return;
                    }
                };

                while let Ok(event) = events.recv().await {
                    match event {
                        UiEvent::Snapshot(snapshot) => {
                            let _ = cx.update(|cx| {
                                window.update(cx, |view, _window, cx| {
                                    view.connected = true;
                                    view.snapshot = Some(*snapshot);
                                    cx.notify();
                                })
                            });
                        }
                        UiEvent::Focus => {
                            let _ = cx.update(|cx| {
                                window.update(cx, |_view, window, _cx| window.activate_window())
                            });
                        }
                        UiEvent::Shutdown => {
                            let _ = cx.update(|cx| {
                                window.update(cx, |_view, window, _cx| window.remove_window())
                            });
                            break;
                        }
                        UiEvent::Disconnected(reason) => {
                            eprintln!("monitor-de-barra-ui: pipe encerrado: {reason}");
                            let _ = cx.update(|cx| {
                                window.update(cx, |_view, window, _cx| window.remove_window())
                            });
                            break;
                        }
                    }
                }
            })
            .detach();
        });
}
