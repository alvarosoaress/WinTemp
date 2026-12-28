# Monitor de Barra — Plano de Implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Status:** plano revisado para a arquitetura A aprovada em 27/12/2026 (GPUI em processo separado, sem Tauri). A execução começa depois da revisão deste plano.

**Goal:** entregar um app Windows leve que mostra temperatura da GPU, temperatura da CPU e clima em uma faixa persistente na barra de tarefas, com fallback para a bandeja e um painel de configurações moderno em GPUI.

**Architecture:** workspace Rust com quatro crates: `monitor-core` (domínio, configuração, HTTP, clima, sensores, IPC da CPU e protocolo/pipe do painel), `monitor-de-barra` (app Win32 nativo: bandeja, faixa, coordenador, workers, bandeja e servidor do painel), `monitor-de-barra-ui` (painel GPUI 0.3.0 em processo sob demanda) e `monitor-cputemp` (serviço auxiliar opcional com PawnIO). O processo principal nunca carrega GPUI. O painel fala com o coordenador por named pipe do usuário atual e termina ao fechar a última janela. A faixa é uma janela filha em camadas de `Shell_TrayWnd`, posicionada com um snapshot de UI Automation produzido em worker separado.

**Tech Stack:** Rust 2024, `windows` 0.101, Direct2D/DirectWrite, WinHTTP, D3DKMT, NVML opcional (`nvml-wrapper = "=0.13.0"`), `serde`/`serde_json`, `windows-service` 0.8 no auxiliar, `gpui = "=0.3.0"`, `gpui_platform = "=0.3.0"`, `async-channel = "2.5"` e threads `std` no processo principal. Sem Tauri, WebView2, tokio, HTML, CSS, JavaScript ou npm.

**Spec:** `docs/superpowers/specs/2026-12-27-monitor-de-barra-design.md`

## Global Constraints

- Alvo primário: Windows 11 24H2, 25H2 e 26H2, x64. Windows 10 22H2 tem caminho de fallback, sem promessa de faixa e sem validação até existir teste em VM ou máquina real.
- Nada de telemetria, analytics, histórico de localização ou registro de IP/coordenadas exatas em log. A localização por IP só é consultada depois de escolha explícita (`LocationSetting::Ip`).
- Domínios externos permitidos: `api.open-meteo.com`, `geocoding-api.open-meteo.com`, `ipwho.is`, `ipdata.free`, `freeipapi.com`, `open-meteo.com`, `ipdata.co`, `pawnio.eu`, `github.com/namazso/PawnIO.Modules`. Qualquer outro link só abre por ação do usuário e está em allowlist no coordenador.
- O painel roda em `monitor-de-barra-ui.exe`, processo separado; nunca `hide()`. Fechar a última janela encerra o processo. O principal usa job object com `KILL_ON_JOB_CLOSE`, `Shutdown` gracioso e timeout de 1 s. Sem Tauri e sem WebView2. O painel não tem botão Minimizar (`is_minimizable: false`); se o shell minimizar à força, o painel trata como fechar e encerra o processo.
- Flags: sem argumentos, inicia em segundo plano e abre o painel; `--autostart` e `--hidden` iniciam sem painel; `--cpu-setup` e `--cpu-remove` rodam antes do mutex e saem sem iniciar a bandeja. O painel recebe `--tab painel|clima|sistema`. `--autostart` é o valor gravado no registro.
- GPUI: usar somente `gpui = "=0.3.0"` e `gpui_platform = "=0.3.0"` oficiais; proibidos `gpui-pre`, `gpui-component` e forks. Um `Application` por processo do painel. Build release exige `fxc.exe` do Windows SDK; falha cedo com mensagem clara se faltar.
- O processo principal não usa runtime assíncrono: threads dedicadas e canais `std::sync::mpsc`. O painel usa o executor do GPUI, `async-channel` e uma thread bloqueante para o pipe.
- Metas de consumo (orçamentos finais, revisados após a validação de 28/12/2026): processo principal ≤ 10 MB privados (alvo 8 MB), ≤ 35 MB de working set (alvo 32 MB) e ≤ 0,8% de um núcleo em repouso (alvo 0,6%, UIA a cada 2 s; ≈0,03–0,05% do total em 16 threads); painel ≤ 80 MB privados (alvo 75 MB; piso do GPUI 0.3.0 + D3D11 medido em 63,6–69,9 MB) e ≤ 60 MB de working set; abertura ≤ 600 ms no p95; painel ocioso ≤ 2% de um núcleo em 60 Hz; `monitor-de-barra-ui.exe` ausente em até 3 s depois de fechar; nenhum `monitor-de-barra-ui.exe` em repouso. Medido após a correção de desempenho (`e4e71dc`, D2D software + UIA em cache): núcleo 8,07–8,46 MB privados, 31,4–33,0 MB WS, 0,54–0,77% de um núcleo; painel 75,4–76,0 MB privados, 57,2–59,0 MB WS, 330 ms p95, 0,20–0,51% a 60 Hz. Se uma mudança futura furar estes orçamentos, parar e pedir decisão ao usuário (painel Win32 nativo, probe em processo separado, renderizador GDI ou cadência UIA maior); não fazer fork do GPUI.
- A thread da barra nunca chama UIA, rede, driver, disco ou `SendMessage`/chamada síncrona para janelas do Explorer. UIA roda em worker com apartamento COM próprio. Tempo de snapshot máximo aceito: 4 s.
- Protocolo do painel: named pipe `\\.\pipe\MonitorDeBarra.Ui.v1.<SID>`, SDDL só `SYSTEM` + usuário atual, `PIPE_REJECT_REMOTE_CLIENTS`, uma conexão, quadros JSON com prefixo `u32` e teto de 1 MiB, versão e PID conferidos. A UI não acessa disco, registro, rede nem Win32 além do pipe e da janela; links externos passam por `OpenExternal` com allowlist no coordenador.
- Sem código copiado do BatteryHub (GPL-3.0-or-later). Referências públicas de API e o projeto MIT GeodeForge podem ser consultados; qualquer trecho adaptado de terceiros (incluindo o exemplo `input.rs` do GPUI, Apache-2.0) entra com atribuição no cabeçalho e em `THIRD-PARTY-NOTICES.md`.
- Unidades: apenas °C na v1. Textos da interface em pt-BR. Nada de valor inventado: sem leitura, exibir `—` e motivo.
- Zonas ACPI/WMI nunca são exibidas como temperatura de CPU. A GPU só usa D3DKMT e, como reserva em NVIDIA, NVML. A CPU só usa o auxiliar PawnIO.
- Faixas válidas: sensores 2, 5 ou 10 s; clima 15, 30 ou 60 min; leitura de GPU/CPU 10,0–110,0 °C; CPU no auxiliar 1–125 °C; “Atualizar agora” do clima no máximo uma vez a cada 5 min. Leituras locais de GPU/CPU podem ser atualizadas na hora e pedidos repetidos são coalescidos pela thread de sensores.
- Colocação: `Hidden` entra após 3 s de candidato `Hidden`; a volta para `Full`/`Compact` exige 3 snapshots consecutivos do mesmo modo válido cobrindo pelo menos 10 s. `TrayOnly` manual força `Hidden` e não volta sozinho.
- Início com o Windows: `is_enabled` lê `Run` e `StartupApproved\\Run`; primeiro byte ímpar em `StartupApproved` significa desabilitado pelo Windows. Ligar grava `Run` e apaga `StartupApproved`; desligar apaga os dois.
- A escrita de configuração é atômica, versionada e acontece na thread de persistência. O coordenador só aplica a nova configuração depois de `SaveResult(Ok)`; falha mantém a anterior e informa a UI. Alterações de configuração são serializadas, com fila máxima de 16.
- O painel é Rust/GPUI com widgets próprios; sem HTML, CSS, JavaScript, WebView ou npm. Acessibilidade via AccessKit, teclado completo, foco visível e alto contraste do Windows.
- O auxiliar de CPU é opcional. O app precisa funcionar sem ele, mostrando GPU e clima e `CPU —`. Instalar auxiliar, PawnIO ou serviço exige UAC e consentimento; testes que alterem o sistema só rodam com autorização explícita.
- Todo commit usa Conventional Commits e inclui só os arquivos da tarefa. Rodar `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` e `cargo test --workspace` antes dos commits de fechamento de tarefa, quando o workspace já compilar.

## Review Focus

1. **Leitura ausente ou zero:** GPU dormindo, placa Intel, driver ausente ou CPU não suportada devem virar `Unavailable`/`—`, nunca `0 °C` nem último valor eternamente “atual”. Coberto nas Tarefas 4, 5 e 6.
2. **Snapshot UIA parcial, obsoleto ou ausente:** a faixa não pode usar geometria vencida, invadir botões ou ficar presa; após 3 s sem posição válida, ativar o fallback. Coberto nas Tarefas 7 e 8.
3. **Configuração corrompida, futura ou disco cheio:** não perder o arquivo original, não aplicar mudança que não foi salva e avisar sem travar. Coberto nas Tarefas 1 e 10.
4. **Clima instável ou hostil:** 429, `Retry-After`, JSON inválido, WMO desconhecido, offline com e sem cache, e nenhuma chamada de IP antes do consentimento. Coberto na Tarefa 3.
5. **Ciclo de vida do painel, do pipe e da bandeja:** abrir/fechar 20 vezes, matar o principal com o painel aberto, enviar quadro truncado, gigante ou de versão errada, segunda instância, Explorer recriando a barra e troca entre faixa e ícones não podem deixar processo órfão, janela duplicada ou ícone sobrando. Coberto nas Tarefas 2, 9, 10, 11 e 12.

---

### Task 1: Workspace, domínio e configuração

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`
- Create: `crates/core/Cargo.toml`, `crates/core/src/lib.rs`, `crates/core/src/domain.rs`, `crates/core/src/config.rs`, `crates/core/src/config_store.rs`
- Test: testes unitários `#[cfg(test)]` em `domain.rs`, `config.rs`, `config_store.rs`

**Interfaces:**
- Consumes: nada.
- Produces:
  - `IndicatorKind { Gpu, Cpu, Weather }` (serde `snake_case`, `Copy`, `Ord`).
  - `ReadingState { Loading, Ok { value_c: f32, at_unix_ms: i64 }, Stale { value_c: f32, at_unix_ms: i64 }, Unavailable(UnavailableReason), Error }`; `UnavailableReason { NeedsSetup, DriverMissing, UnsupportedHardware, NoReading, NeedsLocation, Offline }`.
  - `WmoCode::classify(code: u16, is_day: bool) -> WeatherCondition`; `WeatherCondition` com `label_pt_br()`, `icon()` retornando `WeatherIcon` (`ClearDay`, `ClearNight`, `PartlyCloudyDay`, `PartlyCloudyNight`, `Cloudy`, `Fog`, `Drizzle`, `Rain`, `FreezingRain`, `Snow`, `Thunderstorm`, `ThunderstormHail`, `Unknown`).
  - `IndicatorView { kind: IndicatorKind, icon: IconKind, text: String, detail: String, state: IndicatorState }`; `IndicatorState { Loading, Ok, Stale, Unavailable, Error }`; `IconKind { Gpu, Cpu, Weather(WeatherIcon) }`; `PlacementMode { Full, Compact, Hidden }`. Todos com `serde::{Serialize, Deserialize}` e `PartialEq`; `IndicatorView` e `ReadingState` também com `Clone` e `Debug`.
  - `format_temp_strip(f32) -> String` (`28.6` → `"29°"`, `-0.4` → `"0°"`), `format_temp_full(f32) -> String` (`"29 °C"`), `heat_level(f32) -> HeatLevel { Normal, Warm, Hot }` (≥80 Warm, ≥90 Hot), `format_unavailable() -> "—"`.
  - `Config`, `IndicatorConfig`, `RefreshConfig`, `WeatherConfig`, `LocationSetting { Unset, Ip, Manual { place: Place } }`, `TrayConfig`, `StartupConfig`; enums `Theme { Light, Dark, System }`, `TrayMode { TaskbarPreferred, TrayOnly }`, `FallbackIconMode { Numeric, Single }`, `RefreshKind { Sensors, Weather }` (serde `snake_case`); `Config::default()`, `Config::validate(&mut self) -> Result<(), ConfigError>`; `Place { name, admin1: Option<String>, country_code: Option<String>, latitude: f64, longitude: f64, timezone: Option<String>, source: PlaceSource }` com `PlaceSource { IpWhoIs, IpData, FreeIpApi, Manual }`.
  - `ConfigStore::new(dir: PathBuf)`, `load() -> ConfigLoad`, `save(&Config) -> Result<(), StoreError>`; `ConfigLoad { config, status: LoadStatus }`; `LoadStatus { Normal, FromBackup, DefaultsAfterCorruption { quarantined: PathBuf }, FutureVersion }`.

- [ ] **Step 1: Criar o workspace e os testes de domínio/configuração**

`Cargo.toml` raiz:

```toml
[workspace]
resolver = "3"
members = ["crates/core"]          # Task 2 acrescenta "crates/app" e "crates/ui"; Task 5 acrescenta "crates/cputemp"

[workspace.package]
edition = "2024"
license = "MIT"
rust-version = "1.101"

[workspace.dependencies]
serde = { version = "1.0.230", features = ["derive"] }
serde_json = "1.0.157"
windows = "0.101"
```

`rust-toolchain.toml` fixa `channel = "1.101.0"` (atualizado na Tarefa 2: `gpui-macros` 0.3.0 exige `trim_prefix` estável), componentes `rustfmt` e `clippy`. `.gitignore` ignora `/target`, `dist`, `*.log`, `.tsp/`, `.superpowers/` e `docs/screenshots/tmp/`.

Testes mínimos em `domain.rs`:

```rust
#[test]
fn formats_temperatures_for_strip_and_for_panel() {
    assert_eq!(format_temp_strip(28.6), "29°");
    assert_eq!(format_temp_strip(-0.4), "0°");
    assert_eq!(format_temp_full(29.0), "29 °C");
    assert_eq!(heat_level(79.9), HeatLevel::Normal);
    assert_eq!(heat_level(80.0), HeatLevel::Warm);
    assert_eq!(heat_level(90.0), HeatLevel::Hot);
}

#[test]
fn maps_every_documented_wmo_code() {
    // 0,1,2,3,45,48,51,53,55,56,57,61,63,65,66,67,71,73,75,77,80,81,82,85,86,95,96,97,99
    assert_eq!(WmoCode::classify(0, true).icon(), WeatherIcon::ClearDay);
    assert_eq!(WmoCode::classify(0, false).icon(), WeatherIcon::ClearNight);
    assert_eq!(WmoCode::classify(2, false).icon(), WeatherIcon::PartlyCloudyNight);
    assert_eq!(WmoCode::classify(57, true).icon(), WeatherIcon::FreezingRain);
    assert_eq!(WmoCode::classify(97, true).icon(), WeatherIcon::Thunderstorm);
    assert_eq!(WmoCode::classify(96, true).icon(), WeatherIcon::ThunderstormHail);
    assert_eq!(WmoCode::classify(1234, true).label_pt_br(), "Condição não identificada");
}
```

Testes em `config.rs`/`config_store.rs`: padrões (`order = [Gpu, Cpu, Weather]`, `sensors_secs = 5`, `weather_mins = 30`, `location = Unset`, `tray.mode = TaskbarPreferred`, `fallback_icon_mode = Numeric`, `theme = System`, `with_windows = false`); `validate` rejeita intervalo fora de {2,5,10} e {15,30,60}, duplicata/ausente em `order`; salvar e reler em pasta temporária; `.bak` recuperado quando o principal é truncado; JSON inválido vira `DefaultsAfterCorruption` e o original é movido para `config.corrompido-<timestamp>.json`; `schema_version = 99` vira `FutureVersion` e `save` se recusa a sobrescrever.

- [ ] **Step 2: Rodar os testes e ver falhar**

Run: `cargo test -p monitor-core`
Expected: FAIL de compilação porque os tipos ainda não existem.

- [ ] **Step 3: Implementar `domain`, `config`, `config_store`**

`config_store.rs` usa `std::fs`; não adiciona dependência de terceiros. Grava em `config.json.tmp`, chama `sync_all`, copia o atual para `config.json.bak`, e troca com `fs::rename` (no Windows, `MoveFileExW` com substituição via `std` quando o destino existe; se o rename falhar por destino existente, remover o destino só depois de o `.tmp` estar sincronizado). `schema_version` maior que `CURRENT_SCHEMA` nunca é sobrescrito. Timestamp do arquivo de quarentena vem de `SystemTime::now()` em milissegundos, sem dependência de data.

- [ ] **Step 4: Rodar testes e fmt**

Run: `cargo test -p monitor-core` → PASS. `cargo fmt --all` e `cargo clippy -p monitor-core --all-targets -- -D warnings` → sem avisos.

- [ ] **Step 5: Commit**

```bash
git init
git add Cargo.toml rust-toolchain.toml .gitignore crates/core
git commit -m "feat(core): add domain, validated config and atomic store"
```

---

### Task 2: Shell nativo, bandeja, instância única, pipe e spike do painel GPUI

**Files:**
- Modify: `Cargo.toml` (adicionar `"crates/app"` e `"crates/ui"` a `members`), `crates/core/src/lib.rs`
- Create: `crates/core/src/ui_ipc.rs`, `crates/core/src/ui_transport.rs`
- Create: `crates/app/Cargo.toml`, `crates/app/build.rs`, `crates/app/src/main.rs`, `crates/app/src/lib.rs`, `crates/app/src/control.rs`, `crates/app/src/tray.rs`
- Create: `crates/app/src/platform/mod.rs`, `single_instance.rs`, `panel.rs`
- Create: `crates/ui/Cargo.toml`, `crates/ui/build.rs`, `crates/ui/src/main.rs`
- Create: `scripts/make-icons.ps1`, `scripts/measure-perf.ps1`, `docs/PERF.md`

**Interfaces:**
- Consumes: `monitor_core::domain::IndicatorKind`.
- Produces:
  - `ui_ipc`: `UI_PROTOCOL_VERSION = 1`, `MAX_FRAME_BYTES = 1024 * 1024`, `PanelTab { Panel, Climate, System }` com `from_arg(&str)`/`as_arg()`, `UiHello { protocol_version: u32, pid: u32, tab: Option<PanelTab> }`, `UiWelcome { protocol_version: u32 }`, `UiClientMessage { Hello(UiHello) }` e `UiServerMessage { Welcome(UiWelcome), ProtocolMismatch { supported: u32 }, Focus, Shutdown }` (a Tarefa 10 amplia esses enums), `FrameError { Io, TooLarge, InvalidJson }`, `encode_frame`, `decode_frame`, `write_frame`, `read_frame`.
  - `ui_transport`: `UiServer::bind_default()`, `UiServer::bind_named(name: &str)` (testes), `UiServer::accept_timeout(Duration) -> Result<PipeConnection, UiTransportError>`, `UiClient::connect(name, timeout)`, `PipeConnection::split() -> Result<(PipeReader, PipeWriter), UiTransportError>`, `PipeReader::read_frame::<T>()`, `PipeWriter::write_frame(&T)`, `default_pipe_name() -> Result<String, UiTransportError>`. O servidor usa o SID do usuário atual, SDDL só `SYSTEM` + usuário, `PIPE_REJECT_REMOTE_CLIENTS`, uma instância e buffers de 64 KiB.
  - `monitor_de_barra::run() -> Result<(), AppError>`; `single_instance::ensure_primary(silent: bool) -> Result<PrimaryGuard, SecondaryHandled>`; `tray::Tray` nativo com `Shell_NotifyIconW`; `panel::PanelController::start(ui_exe: &Path) -> Result<PanelController, PanelError>` com `open(&self, tab: PanelTab)` e `shutdown(&self)`. `PanelController` cria o job object com `KILL_ON_JOB_CLOSE`, inicia o filho suspenso, atribui ao job e retoma; se o painel já está aberto, envia `Focus`.
  - `ui` (stub): `monitor-de-barra-ui.exe --tab <painel|clima|sistema>` conecta ao pipe com timeout de 2 s, manda `Hello`, espera `Welcome`, abre janela GPUI 600×680 com “Monitor de Barra” e texto da aba, trata `Focus`/`Shutdown` e sai ao fechar a última janela ou perder o pipe.
  - `scripts/measure-perf.ps1 [-Seconds 20] [-OpenAttempts 5]` devolve JSON com `core_private_mb_idle`, `core_working_set_mb_idle`, `core_cpu_percent_idle`, `ui_processes_idle`, `panel_open_ms`, `panel_open_p95_ms`, `ui_private_mb_open`, `ui_working_set_mb_open`, `ui_cpu_percent_open_idle`, `panel_close_ms_max`, `ui_processes_after_close`, `core_private_mb_after_close`.

- [ ] **Step 1: Escrever os testes de protocolo e transporte**

Em `ui_ipc.rs`: `frame_roundtrip_hello`, `frame_rejects_oversized_length` (declarar 1 MiB + 1 sem alocar o corpo), `frame_rejects_truncated_body`, `frame_rejects_invalid_json`, `panel_tab_args_roundtrip`.

Em `ui_transport.rs` (teste de integração com nome único `MonitorDeBarra.Test.<pid>`): `server_accepts_client_hello_and_welcome`, `server_rejects_second_client_until_first_disconnects`, `reconnect_after_disconnect_works_twice`. O cliente roda em thread; o servidor chama `accept_timeout(Duration::from_secs(2))`. Use `#[cfg(windows)]`.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-core ui_` → FAIL de compilação.

- [ ] **Step 3: Implementar `ui_ipc` e `ui_transport`**

Enquadramento: `u32` little-endian com o tamanho do JSON UTF-8, depois o corpo. `read_frame` lê os 4 bytes, recusa tamanho maior que `MAX_FRAME_BYTES` antes de alocar, lê o corpo completo e desserializa. `PipeConnection::split` duplica o handle com `DuplicateHandle` para leitura e escrita bloqueantes em threads separadas. `bind_default` obtém o SID do token atual (`OpenProcessToken` + `GetTokenInformation(TokenUser)` + `ConvertSidToStringSidW`), monta o SDDL `D:P(A;;GA;;;SY)(A;;GA;;;<SID>)` e passa em `SECURITY_ATTRIBUTES`. `accept_timeout` usa `ConnectNamedPipe` em overlapped com evento e timeout; ao estourar, `CancelIoEx` e fecha o handle. Rodar `cargo test -p monitor-core ui_` → PASS.

- [ ] **Step 4: Criar o shell nativo e o stub GPUI**

`crates/app`:
- `main.rs`: `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`; chama `monitor_de_barra::run()`.
- `lib.rs`: parseia `--hidden` e `--autostart`; `single_instance::ensure_primary(silent)`; registra a classe `MonitorDeBarra.Control`, cria a janela oculta (0×0, `SW_HIDE`) e roda o laço de mensagens.
- `control.rs`: `WM_APP_OPEN_PANEL` (segunda instância) chama `PanelController::open(PanelTab::Panel)`; `WM_APP_TRAY` trata bandeja; `WM_DESTROY` pede `PanelController::shutdown()` e `PostQuitMessage(0)`. Sem argumentos, abre o painel depois de criar a janela; com `--hidden`/`--autostart`, não abre.
- `single_instance.rs`: `CreateMutexW("Local\\MonitorDeBarra.Instance")`; se `ERROR_ALREADY_EXISTS`, procura `MonitorDeBarra.Control` por até 2 s, obtém o PID da janela, chama `AllowSetForegroundWindow(pid)` e `PostMessageW(hwnd, WM_APP_OPEN_PANEL, 0, 0)`; com `silent=true` só sai. `PrimaryGuard` fecha o mutex no drop.
- `tray.rs`: `Shell_NotifyIconW(NIM_ADD)` com ícone `LoadIconW` do recurso embutido, tooltip “Monitor de Barra” e menu nativo com “Abrir configurações”, “Atualizar agora” (por enquanto só loga) e “Sair”; clique esquerdo abre o painel; clique direito chama `TrackPopupMenuEx` (com `SetForegroundWindow` antes e `PostMessageW(WM_NULL)` depois).
- `platform/panel.rs`: thread própria; ao receber `Open(tab)`, se não há filho, cria `UiServer::bind_default()`, abre `monitor-de-barra-ui.exe --tab <tab>` com `CreateProcessW` (`CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT`, `bInheritHandles=false`), atribui ao job object, retoma a thread, aceita conexão em até 2 s, lê `Hello` (versão e PID iguais aos do filho) e, no stub desta tarefa, envia `Welcome` (a Tarefa 10 passa o `Welcome` para o coordenador); depois lê até desconexão (`Shutdown`/`Focus` vão pelo writer). Se o filho já existe, envia `Focus`. Em `shutdown`, envia `Shutdown`, espera 1 s e encerra o job. `ui_exe` é `current_exe().parent().join("monitor-de-barra-ui.exe")`.

`crates/ui`:
- `Cargo.toml`: `gpui = "=0.3.0"`, `gpui_platform = "=0.3.0"`, `monitor-core`, `serde_json`, `async-channel = "2.5"`.
- `main.rs`: parseia `--tab`; conecta ao pipe (timeout 2 s); em falha mostra `MessageBoxW` “Abra o Monitor de Barra pela bandeja” e sai com código 2; envia `Hello`; inicia thread leitora que converte `Welcome`/`Focus`/`Shutdown`/erro em eventos de um `async_channel`; `gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(...)` abre janela 600×680 com `is_minimizable: false`, intitulada “Monitor de Barra” e com o texto “Conectado: <aba>”; `Focus` chama `window.activate_window()`; `Shutdown` ou fim do pipe chama `window.remove_window()`; fechar a janela encerra o processo.

`crates/app/build.rs` e `crates/ui/build.rs` usam `embed-resource` para embutir `assets/app.ico` e versão; `scripts/make-icons.ps1` gera `assets/app-icon.png` e `assets/app.ico` (32×32) com `System.Drawing` se não existirem.

- [ ] **Step 5: Compilar em release e medir o spike**

Run: `powershell -ExecutionPolicy Bypass -File scripts/make-icons.ps1`
Run: `cargo test -p monitor-core ui_` → PASS.
Run: `cargo build --release -p monitor-de-barra -p monitor-de-barra-ui` (o release do GPUI exige `fxc.exe`; se faltar, achar o Windows SDK e definir `GPUI_FXC_PATH`, sem trocar de stack).
Run: `powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5`.

Critérios de aceite, registrados em `docs/PERF.md` com número da build, taxa de atualização do monitor e data:
- núcleo em repouso: ≤ 10 MB privados (alvo 8 MB), ≤ 35 MB de working set (alvo 32 MB), ≤ 0,8% de um núcleo (alvo 0,6%, UIA a 2 s); `ui_processes_idle = 0`; orçamentos finais pós-validação (ver Global Constraints);
- abertura do painel: `panel_open_p95_ms ≤ 600`;
- painel aberto: ≤ 80 MB privados (alvo 75 MB; orçamento final após a validação medir 75,4–76,0 MB, piso do GPUI 0.3.0) e ≤ 60 MB de working set; CPU ocioso ≤ 2% de um núcleo em 60 Hz (registrar também a taxa real);
- fechar: `panel_close_ms_max ≤ 3000`, `ui_processes_after_close = 0`, `core_private_mb_after_close ≤ 10 MB` privados (alvo 8 MB; orçamento final após a validação, ver `docs/PERF.md`; medido 8,03–8,52 MB).

Se qualquer critério falhar, **não continuar** para a Tarefa 3. Registrar os números, parar e pedir decisão ao usuário entre painel Win32 nativo no processo principal ou outro caminho. Não fazer fork do GPUI.

- [ ] **Step 6: Testar o ciclo de vida**

Run: iniciar com `--hidden`; abrir e fechar o painel pela segunda instância 20 vezes; conferir que cada abertura cria um PID novo de `monitor-de-barra-ui.exe`, que nenhum sobrevive ao fechamento e que o processo principal continua o mesmo. Matar o principal com o painel aberto via `Stop-Process -Force` e conferir que o job object levou a UI junto. Validar que `--autostart` e `--hidden` não abrem painel.

- [ ] **Step 7: Commit**

```bash
git add Cargo.toml crates/core crates/app crates/ui assets scripts/make-icons.ps1 scripts/measure-perf.ps1 docs/PERF.md
git commit -m "feat(app): add native shell, user pipe and lazy gpui panel spike"
```

---

### Task 3: HTTP, clima, localização, geocodificação e cache

**Files:**
- Create: `crates/core/src/net.rs`
- Create: `crates/core/src/weather/mod.rs`, `open_meteo.rs`, `geolocate.rs`, `geocode.rs`, `cache.rs`
- Create: `crates/core/tests/fixtures/open_meteo.json`, `ipwho.json`, `ipdata.json`, `freeipapi.json`, `geocode.json`
- Modify: `crates/core/src/lib.rs`, `crates/core/Cargo.toml` (features do `windows` para WinHTTP)

**Interfaces:**
- Consumes: `domain::{Place, WeatherCondition, WmoCode}` e `config::{LocationSetting, RefreshConfig}`.
- Produces:
  - `HttpResponse { status: u16, headers: Vec<(String, String)>, body: Vec<u8> }`; `HttpError { Timeout, Network(String), Tls(String), TooLarge, Protocol(String) }`; `trait HttpClient: Send + Sync { fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, HttpError>; }`; `WinHttpClient::new(connect_timeout: Duration, total_timeout: Duration)`.
  - `WeatherNow { temp_c: f32, code: u16, is_day: bool, observed_at_unix: i64, utc_offset_seconds: i32, timezone: String, provider: WeatherProviderId, attribution: &'static str }`; `WeatherCache { schema_version: u32, place: Place, located_at_unix: i64, weather: Option<WeatherNow>, fetched_at_unix: Option<i64> }`.
  - `WeatherEngine::new(client: Arc<dyn HttpClient>, cache_path: PathBuf)` com `load_cache() -> Option<WeatherCache>`, `resolve_ip_location(&mut self, now_unix: i64, force: bool) -> Result<Place, WeatherError>`, `fetch_weather(&self, place: &Place) -> Result<WeatherNow, WeatherError>`, `search_places(&self, query: &str) -> Result<Vec<Place>, WeatherError>`, `save_cache(&self, cache: &WeatherCache) -> Result<(), StoreError>`, `age_state(fetched_at_unix: Option<i64>, now_unix: i64) -> Freshness { Fresh, Stale, VeryOld, Missing }`.
  - `backoff_delay(failures: u32, jitter_factor: f64) -> Duration`: fatores 1, 2, 5, 15, 30, 30 min; `jitter_factor` em `[0.8, 1.2]` injetado nos testes; código de produção usa `0.8 + 0.4 * rand_like()` derivado de `SystemTime` nanos (sem crate `rand`).
  - `parse_retry_after(headers: &[(String, String)], now_unix: i64) -> Option<i64>` para segundos ou data HTTP; usado antes do backoff.

- [ ] **Step 1: Escrever fixtures e testes de parser/backoff/cache**

Fixtures capturadas em 27/12/2026, sem IP pessoal (substituir `ip` por `203.0.113.10`):
- Open-Meteo: `current.temperature_2m = 29.3`, `weather_code = 0`, `is_day = 0`, `utc_offset_seconds = -10800`, `timezone = "America/Sao_Paulo"`, `current.time = 1798413300`.
- `ipwho.is`: `success=true`, `city="Belo Horizonte"`, `region="Minas Gerais"`, `country_code="BR"`, `latitude=-19.9208347`, `longitude=-43.9377809`, `timezone.id="America/Sao_Paulo"`.
- `ipdata.free`: `city`, `region`, `country="BR"`, `latitude`, `longitude`, `timezone`.
- `freeipapi`: `cityName`, `regionName`, `countryCode`, `latitude`, `longitude`, `timeZones[0]`; sem fuso único confiável, usar `None` e deixar a Open-Meteo informar.

Testes obrigatórios:
- `open_meteo_url_uses_unixtime_and_current_fields` contém `current=temperature_2m,weather_code,is_day`, `timeformat=unixtime`, `timezone=auto`.
- `parses_open_meteo_current` e rejeita `temperature_2m` fora de -90..=60, código > 99, `is_day` fora de 0/1 e JSON truncado.
- `ip_geolocation_falls_back_in_order`: `ipwho` 500 → `ipdata` 429 com `Retry-After` → `freeipapi` 200; coordenadas arredondadas para 2 casas; nenhuma chamada ao próximo provedor quando o anterior responde.
- `geocoding_uses_pt_br_and_limits_to_five`; consulta vazia ou < 3 caracteres retorna erro de validação sem HTTP.
- `backoff_sequence_has_cap_and_jitter`; `freshness_marks_stale_after_two_hours_and_very_old_after_24h`; cache TTL de 30 min.
- `retry_after_seconds_and_http_date_are_parsed`.
- `load_cache_missing_or_invalid_returns_none`; `save_cache_writes_atomically`.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-core weather` → FAIL de compilação.

- [ ] **Step 3: Implementar WinHTTP e os módulos de clima**

`WinHttpClient`: `WinHttpOpen` com `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` (se indisponível, `DEFAULT_PROXY`), timeouts por `WinHttpSetTimeouts(3000, 3000, 8000, 8000)`, `WinHttpOpenRequest(GET)`, cabeçalhos `User-Agent: MonitorDeBarra/0.1 (Windows)`, `Accept: application/json`. Ler status, cabeçalhos de resposta com `WinHttpQueryHeaders`, corpo em laço com `WinHttpQueryDataAvailable`/`WinHttpReadData` e teto de 512 KB. Nenhum redirecionamento é seguido (`WINHTTP_OPTION_REDIRECT_POLICY_NEVER`), para não sair da allowlist de hosts; 3xx vira erro. Sem logar URL com coordenadas ou corpo.

URLs:
- clima: `https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,weather_code,is_day&timezone=auto&timeformat=unixtime`
- geolocalização: `https://ipwho.is/`, `https://ipdata.free/`, `https://freeipapi.com/api/json`
- geocodificação: `https://geocoding-api.open-meteo.com/v1/search?name={urlencoded}&count=5&language=pt&format=json`

Geolocalização só roda quando `LocationSetting::Ip`. Manual nunca chama IP. A geocodificação devolve no máximo 5 lugares; `Place.name`, `admin1`, `country_code`, coordenadas e `timezone`; falha de rede vira `WeatherError::Network`; zero resultados vira `Ok(vec![])`.

- [ ] **Step 4: Teste de integração WinHTTP local**

Adicionar em `crates/core/tests/winhttp_local.rs` um `TcpListener` em `127.0.0.1:0` que responde `HTTP/1.1 200 OK` com JSON, 429 com `Retry-After: 7`, e um caso que dorme além do timeout total de 1 s. Rodar `cargo test -p monitor-core winhttp_local` → PASS. O cliente deve funcionar com `http://` local e `https://` real.

- [ ] **Step 5: Rodar testes e commit**

Run: `cargo test -p monitor-core` → PASS. `cargo clippy -p monitor-core --all-targets -- -D warnings`.

```bash
git add crates/core
git commit -m "feat(weather): add winhttp client, keyless weather and ip geolocation"
```

---

### Task 4: GPU por D3DKMT com reserva NVML

**Files:**
- Create: `crates/core/src/sensors/mod.rs`, `gpu_d3dkmt.rs`, `gpu_nvml.rs`
- Modify: `crates/core/src/lib.rs`, `crates/core/Cargo.toml` (features `Wdk_Graphics_Direct3D`; dependência opcional `nvml-wrapper = "=0.13.0"`)

**Interfaces:**
- Consumes: nada de tarefas anteriores além do workspace.
- Produces:
  - `GpuReading { temp_c: f32, adapter_name: Option<String>, source: GpuSource }`; `GpuSource { D3dkmt, Nvml }`; `SensorError { Unavailable, NotSupported, Driver(String), Io(String) }`.
  - `trait GpuProvider: Send { fn sample(&mut self) -> Result<GpuReading, SensorError>; }`.
  - `D3dkmtGpu::new()`, `NvmlGpu::new() -> Result<Self, SensorError>`, `GpuChain::new()`, `GpuChain::sample(&mut self) -> Result<GpuReading, SensorError>`.
  - Funções puras: `deci_celsius_to_c(value: u32) -> Option<f32>` (válido 100..=1100, `(value + 5) / 10`); `pick_gpu_reading(readings: &[GpuReading]) -> Option<GpuReading>` (maior temperatura plausível; ignora adaptadores “Microsoft Basic Render Driver”).
  - `async` não entra no core; tudo é síncrono e roda depois em `spawn_blocking`.

- [ ] **Step 1: Escrever testes das regras puras**

Testes: `0`, `9`, `1110`, `u32::MAX` → `None`; `100` → `Some(10.0)`; `455` → `Some(46.0)`; `1100` → `Some(110.0)`; `pick_gpu_reading` escolhe a maior leitura válida e ignora nome “Microsoft Basic Render Driver”; `GpuChain` com provedor D3DKMT falso que falha duas vezes e um provedor NVML falso que retorna 44 °C → primeira chamada tenta D3DKMT, segunda tenta D3DKMT, terceira em diante devolve `source = Nvml`. Se D3DKMT responde, o provedor NVML falso nunca é inicializado.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-core gpu` → FAIL de compilação.

- [ ] **Step 3: Implementar D3DKMT**

Enumerar adaptadores com `D3DKMTEnumAdapters2`; para cada um, consultar `KMTQAITYPE_ADAPTERPERFDATA` com `D3DKMTQueryAdapterInfo`; ler `Data.Temperature` em décimos de grau. Fechar cada adaptador com `D3DKMTCloseAdapter`. Aceitar apenas adaptadores cujo nome/nome de registro não seja o renderizador básico da Microsoft. Não exigir trabalho recente da GPU. Se nenhum adaptador tiver leitura plausível, devolver `Err(SensorError::Unavailable)`.

- [ ] **Step 4: Implementar NVML sob demanda**

`NvmlGpu` usa `nvml_wrapper::Nvml::init()` e `device_by_index(0)?.temperature(TemperatureSensor::Gpu)`. A inicialização só acontece em `GpuChain` depois de duas falhas seguidas de D3DKMT e somente se houver adaptador NVIDIA presente (detectar por `Win32_VideoController` não; usar enumeração de adaptadores D3DKMT com vendor/registro ou `nvml` tenta e falha). `Drop` chama `shutdown()`. Se a NVML não carregar, registrar o motivo e continuar com `Unavailable`; o app não pode cair.

- [ ] **Step 5: Teste manual no PC atual**

Adicionar `#[test] #[ignore] fn gpu_live_probe()` que imprime `GpuChain::sample()` e roda com `cargo test -p monitor-core gpu_live_probe -- --ignored --nocapture`. No PC atual (RTX 5070), registrar o valor e a fonte. Se D3DKMT retornar 0, registrar o comportamento; a NVML deve cobrir a reserva.

- [ ] **Step 6: Rodar testes e commit**

Run: `cargo test -p monitor-core gpu` → PASS. `cargo clippy`.

```bash
git add crates/core
git commit -m "feat(sensors): read gpu temperature via d3dkmt with nvml fallback"
```

---

### Task 5: Protocolo IPC da CPU e serviço auxiliar PawnIO

**Files:**
- Modify: `Cargo.toml` (adicionar `"crates/cputemp"` a `members`)
- Create: `crates/core/src/cpu_ipc.rs` (e export em `lib.rs`)
- Create: `crates/cputemp/Cargo.toml`, `crates/cputemp/src/main.rs`, `service.rs`, `pawnio.rs`
- Create: `helper/pawnio/AMDFamily17.bin`, `helper/pawnio/IntelMSR.bin`, `helper/pawnio/COPYING`, `helper/pawnio/NOTICE.md`
- Modify: `crates/core/Cargo.toml` se precisar de features de `Win32_System_Memory`/`Security`

**Interfaces:**
- Consumes: `monitor_core::cpu_ipc`.
- Produces:
  - `cpu_ipc`: `pub const SHARED_NAME: &str = "Global\\MonitorDeBarraCpuTemp_v1"`; `#[repr(C)] pub struct CpuTempShared { pub magic: u32, pub version: u32, pub seq: u32, pub status: u32, pub temp_c_x10: i32, pub reserved: u32, pub updated_unix_ms: i64 }`; `pub const CPU_SHARED_MAGIC: u32 = 0x4D42_4350`; `pub const CPU_SHARED_VERSION: u32 = 1`; `CpuStatus { Ok, DriverMissing, UnsupportedCpu, ReadError }`; `CpuReading { temp_c: f32, at_unix_ms: i64 }`; `CpuIpcError { NotCreated, BadMagic, BadVersion, DriverMissing, UnsupportedCpu, ReadError, Stale, Torn }`.
  - `encode_status(status: CpuStatus) -> u32`, `decode_status(u32) -> Option<CpuStatus>`; `publish_reading(bytes: &mut [u8], temp_c_x10: i32, now_unix_ms: i64)`, `publish_status(bytes: &mut [u8], status: CpuStatus, now_unix_ms: i64)`, `decode_shared(bytes: &[u8], now_unix_ms: i64, max_age_ms: i64) -> Result<CpuReading, CpuIpcError>`.
  - `cputemp` binário `monitor-cputemp` com `--once` (diagnóstico, imprime `OK <temp> <fonte>` ou `ERRO <motivo>`) e modo serviço sem argumentos, nome SCM `MonitorDeBarraCpu`.
  - `PawnIo` com `load(module: &[u8])`, `call(function: &str, arg: u64) -> Result<u64>`; `read_cpu_temp() -> Result<(f32, CpuVendor), CpuReadError>`.

- [ ] **Step 1: Escrever testes do protocolo e das fórmulas**

Testes em `cpu_ipc.rs`: `publish_reading` seguido de `decode_shared` devolve `25.0 °C`; magia errada → `BadMagic`; versão errada → `BadVersion`; status `DriverMissing`, `UnsupportedCpu`, `ReadError`; idade acima de 15000 ms → `Stale`; simular `seq` ímpar → `Torn`; seqlock com escritor concorrente em thread não produz valor rasgado (1000 iterações).

Testes em `pawnio.rs` (funções puras):
- `zen_celsius(0x00059800 >> 21?)` — usar vetores calculados pela fórmula pública: para `register = 0x0000_0000` e nome “AMD Ryzen 7 5700X” o resultado é 0,125 °C (fora da faixa, descartado); para um registro com bits altos que gere 45,0 °C o teste confere o valor; aplicar descontos de 20 °C em “AMD Ryzen 7 1700X” e 10 °C em “AMD Ryzen 7 2700X”.
- `intel_celsius(target = 100 << 16, status = 20 << 16)` → `Some(80.0)`; `tj_max = 0` → `None`.
- Faixa plausível 1..=125 °C.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-core cpu_ipc` e `cargo test -p monitor-cputemp` → FAIL.

- [ ] **Step 3: Implementar `cpu_ipc` e o auxiliar PawnIO**

Estrutura compartilhada de 32 bytes, alinhada a 8. Escrita com seqlock: `seq` ímpar, barreira, campos, barreira, `seq` par. Leitura copia os bytes, lê `seq` antes e depois; se ímpar ou diferente, tenta de novo até 3 vezes e devolve `Torn`.

Obter os módulos do release oficial `namazso/PawnIO.Modules` 0.2.12 (`release_0_2_12.zip`, SHA-256 `09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d`), manter os `.bin` sem alteração e copiar `COPYING` com aviso de origem e versão em `NOTICE.md`. Não baixar do BatteryHub.

`pawnio.rs`: abrir `\\?\GLOBALROOT\Device\PawnIO` com `CreateFileW`, `LOAD_BINARY` = `DEVICE_TYPE | (0x821 << 2)` com `DEVICE_TYPE = 41394 << 16`; `EXECUTE` = `DEVICE_TYPE | (0x841 << 2)`; entrada de 40 bytes com o nome da função em ASCII nos primeiros bytes e argumento `u64` little-endian em `[32..40]`; saída `u64`. Abrir módulo AMD primeiro (em CPU AMD) e Intel depois (em CPU Intel). Em AMD, criar/abrir mutex `Global\Access_PCI` com DACL que permite uso por outros monitores, esperar até 100 ms, chamar `ioctl_read_smn` com `0x0005_9800`, liberar. Em Intel, chamar `ioctl_read_msr` com `0x1A2` e `0x1B1`.

`service.rs`: `define_windows_service!`, registrar controle `Stop`/`Interrogate`, criar evento de parada, publicar status `Running`, criar a seção `Global\MonitorDeBarraCpuTemp_v1` com SDDL `D:P(A;;GA;;;SY)(A;;GR;;;IU)` e tamanho 32; a cada 3 s ler a temperatura e publicar `Ok` ou status de erro; acordar por `WaitForSingleObject` com timeout de 3 s; no stop publicar status final e sair. `main.rs` decide `--once` ou `service_dispatcher::start`. O auxiliar é console subsystem para permitir `--once`; o SCM não mostra console.

- [ ] **Step 4: Testar o auxiliar sem instalar serviço**

Run: `cargo test -p monitor-cputemp` → PASS. `cargo run -p monitor-cputemp -- --once` sem elevação deve terminar com código diferente de 0 e mensagem de driver/acesso, sem pânico. O teste elevado real (`--once` com PawnIO instalado) fica para a Tarefa 13 e só roda com autorização.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml crates/core/src/cpu_ipc.rs crates/core/src/lib.rs crates/core/Cargo.toml crates/cputemp helper/pawnio
git commit -m "feat(cputemp): add shared-memory protocol and optional pawnio service"
```

---

### Task 6: Cliente de CPU e serviço de sensores

**Files:**
- Create: `crates/core/src/sensors/cpu_client.rs`, `service.rs`
- Modify: `crates/core/src/sensors/mod.rs`, `crates/core/src/lib.rs`
- Test: `crates/core/tests/sensors_service.rs` ou testes no módulo

**Interfaces:**
- Consumes: `GpuChain`, `cpu_ipc`, `domain::{ReadingState, UnavailableReason}`.
- Produces:
  - `CpuClient::open() -> Result<Self, CpuIpcError>`; `CpuClient::read(&self, now_unix_ms: i64) -> Result<CpuReading, CpuIpcError>` usando `OpenFileMappingW(FILE_MAP_READ)` e cópia de 32 bytes; `CpuSource` trait e `FakeCpu`.
  - `SensorUpdate { gpu: ReadingState, gpu_adapter: Option<String>, gpu_source: Option<GpuSource>, cpu: ReadingState, changed: bool }`; `SensorService { gpu: Box<dyn GpuProvider>, cpu: Box<dyn CpuSource>, ... }` com `new`, `poll(&mut self, now_unix_ms: i64) -> SensorUpdate`, `next_interval(&self, configured: Duration) -> Duration`.
  - Regras: duas falhas seguidas → `Unavailable`; antes disso, `Stale` com o último valor; sucesso zera falhas; deduplicar updates idênticos (`changed=false`); backoff de falha persistente: 5 s, 15 s, 60 s, limitado ao intervalo configurado? Usar `max(configured, backoff)` até 60 s; sucesso volta ao configurado. O `SensorService` não conhece relógio global; recebe `now_unix_ms`.

- [ ] **Step 1: Escrever testes com provedores falsos**

Cenários: GPU ok 45 °C + CPU `Ok 52 °C` → `changed=true`; segundo poll igual → `changed=false`; GPU falha 1 vez → `Stale` com 45 °C e `changed=true`; GPU falha 2 vezes → `Unavailable(NoReading)`; GPU volta 46 °C → `Ok` e `changed=true`; CPU sem auxiliar (`NotCreated`) → `Unavailable(NeedsSetup)`; CPU com `DriverMissing` → `Unavailable(DriverMissing)`; CPU `UnsupportedCpu` → `Unavailable(UnsupportedHardware)`; `next_interval` com 2 falhas e config 5 s → 15 s; 4 falhas → 60 s; sucesso → 5 s. Teste de `CpuClient` lendo memória real criada com `CreateFileMappingW` em nome único de teste (feature `Win32_System_Memory`).

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-core sensors` → FAIL.

- [ ] **Step 3: Implementar e passar**

Implementar `CpuClient` com `Send` (o handle mapeado pode ser usado na thread de sensores; não compartilhar entre threads sem sincronização) e `SensorService` sem `unsafe` novo além do cliente. Rodar `cargo test -p monitor-core sensors` → PASS.

- [ ] **Step 4: Commit**

```bash
git add crates/core/src/sensors crates/core/tests
git commit -m "feat(sensors): add cpu client and deduplicating sensor service"
```

---

### Task 7: Colocação pura da faixa

**Files:**
- Create: `crates/app/src/platform/mod.rs`, `crates/app/src/platform/taskbar/mod.rs`, `crates/app/src/platform/taskbar/placement.rs`
- Modify: `crates/app/src/lib.rs` para declarar os módulos

**Interfaces:**
- Consumes: `monitor_core::domain::PlacementMode { Full, Compact, Hidden }`.
- Produces:
  - `Rect { left, top, right, bottom }`; `Size { width, height }`; `Orientation { HorizontalBottom, HorizontalTop, VerticalLeft, VerticalRight, Unsupported }`.
  - `PlacementInput { bar: Rect, tray_left: i32, buttons_right: i32, occupied: Vec<(i32, i32)>, orientation: Orientation, snapshot_age_ms: u64 }`.
  - `Placement { x: i32, y: i32, width: i32, height: i32, mode: PlacementMode }`.
  - `place(input: &PlacementInput, full: Size, compact: Size, bar_height: i32, scale: f32) -> Placement`.
  - `PlacementStabilizer` puro: `new(initial: PlacementMode)`, `update(now_ms: u64, candidate: PlacementMode) -> PlacementMode`, `force(mode: PlacementMode)`; constantes `HIDDEN_AFTER_MS = 3000`, `RECOVER_SNAPSHOTS = 3`, `RECOVER_AFTER_MS = 10_000`. Regras: ocultar exige `Hidden` contínuo por 3 s; voltar de `Hidden` exige 3 snapshots do mesmo modo visível cobrindo pelo menos 10 s (qualquer quebra zera); entre `Full` e `Compact` a troca é imediata; `TrayOnly` usa `force(Hidden)` e não recupera sozinho.

- [ ] **Step 1: Escrever testes de geometria**

Casos (coordenadas em pixels físicos, barra `0..2560`, bandeja em `2142`, botões até `1413`):
- faixa completa 210×44 com 60 px de folga: `x = 2142 - 2 - 210`, `mode=Full`, `y = (48 - 44) / 2`;
- se `full.width = 300` não cabe entre 1413 e 2142, mas compacta 180 cabe → `Compact`;
- se compacta também não cabe → `Hidden` com `width=0`;
- widget de terceiro em `[1900, 1960)` empurra a faixa para a esquerda dele; se isso cruzar `buttons_right + 6`, tenta compacto e depois `Hidden`;
- `snapshot_age_ms > 4000` → `Hidden`;
- orientação `HorizontalTop` mantém o mesmo `y` centralizado dentro da barra; `VerticalLeft`/`VerticalRight`/`Unsupported` → `Hidden`;
- `scale = 1.5` aplica margem e folga multiplicadas por `1.5` (arredondadas para cima).

Testes de `PlacementStabilizer`:
- `stabilizer_hides_only_after_3000ms_of_hidden_candidate`: em `Full`, candidato `Hidden` em t=0, 1000, 2999 continua `Full`; em t=3000 vira `Hidden`;
- `stabilizer_recovers_only_after_three_good_snapshots_spanning_10000ms`: em `Hidden` (via `force`), `Full` em t=0, 5000 e 9999 continua `Hidden`; com o terceiro `Full` em 10000 (contagem 3 e intervalo ≥10000) vira `Full`;
- `stabilizer_resets_on_any_break`: `Hidden` → `Full` (0), `Compact` (4000) reseta a sequência; só volta depois de 3 `Compact` em ≥10 s; `Hidden` no meio zera a recuperação e reinicia os 3 s;
- `stabilizer_force_hidden_is_immediate_and_does_not_recover`; troca direta `Full` ↔ `Compact` sem espera.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-de-barra placement` → FAIL.

- [ ] **Step 3: Implementar e passar**

Algoritmo de `place`: começar com `right = tray_left - ceil(2 * scale)`; para cada tamanho (completo, depois compacto): `left = right - width`; enquanto `[left, right)` cruzar algum `occupied` ou `buttons_right + ceil(6 * scale)` for maior que `left`, mover `right` para o início do bloco conflitante menos `ceil(4 * scale)` e recalcular; se faltar, próximo tamanho. Nunca devolver posição que cruze `occupied`.

`PlacementStabilizer`: guardar `current`, `hidden_since`, `good_mode`, `good_since`, `good_count`. Candidato `Hidden` com atual visível inicia/continua `hidden_since`; ao atingir 3000 ms, muda para `Hidden`. Candidato visível com atual `Hidden`: se for o mesmo `good_mode`, incrementa `good_count`; se mudar de modo, reinicia com contagem 1 e `good_since = now`; com `good_count >= 3` e `now - good_since >= 10_000`, muda para o modo bom. Candidato visível com atual visível: aplica direto. `force` define `current` e limpa os acumuladores. Rodar testes → PASS.

- [ ] **Step 4: Commit**

```bash
git add crates/app/src/platform crates/app/src/lib.rs
git commit -m "feat(taskbar): add tested pure placement geometry"
```

---

### Task 8: Worker UIA e snapshot de geometria

**Files:**
- Create: `crates/app/src/platform/taskbar/probe.rs`
- Create: `crates/app/tests/probe_live.rs` (teste `#[ignore]` que imprime o snapshot real)
- Modify: `crates/app/Cargo.toml` (features `Win32_UI_Accessibility`, `Win32_System_Com`, `Win32_UI_WindowsAndMessaging`, `Win32_Graphics_Gdi`)

**Interfaces:**
- Consumes: `placement::{Rect, Orientation}`.
- Produces:
  - `RawElement { name: String, class_name: String, automation_id: String, control_type: i32, rect: Rect }`.
  - `GeometrySnapshot { taskbar: isize, orientation: Orientation, bar: Rect, tray_left: i32, buttons_right: i32, occupied: Vec<(i32, i32)>, captured_at: Instant }`; todas as coordenadas são relativas ao cliente da barra (não à tela).
  - `classify_elements(bar: Rect, elements: &[RawElement], foreign_children: &[(String, Rect)]) -> Option<GeometrySnapshot>` (pura).
  - `spawn_probe(sink: impl Fn(GeometrySnapshot) + Send + 'static) -> ProbeHandle`; `ProbeHandle::wake()`; intervalo de 2 s com faixa ativa e 5 s em fallback, configurável por `ProbeConfig`.
  - Constantes de classes conhecidas da barra: `Start`, `TrayNotifyWnd`, `ReBarWindow32`, `MSTaskSwWClass`, `MSTaskListWClass`, `TrayDummySearchControl`, `Windows.UI.Composition.DesktopWindowContentBridge`, `Windows.UI.Core.CoreWindow`, `Windows.UI.Input.InputSite.WindowClass`, `WorkerW`, `ClockButton`, `TrayClockWClass`, `TrayButton`, `TrayShowDesktopButtonWClass`, `MonitorDeBarra.Strip`.

- [ ] **Step 1: Testar a classificação pura**

Com elementos sintéticos: `StartButton` em `[0, 48)`, botões de app até `1413`, `WidgetsButton` em `[2000, 2060)`, `SystemTrayIcon`/tray em `[2142, 2560)` e uma janela filha `WirelessBatteryWidget` em `[2085, 2142)`: o snapshot tem `tray_left <= 2142`, `buttons_right >= 1413`, `occupied` contém os botões e o widget, orientação horizontal. Elementos dentro da área da bandeja não entram em `occupied` de botões. Lista vazia ou sem elementos de barra → `None`. Janela filha com classe desconhecida e largura < metade da barra entra em `occupied`; classes conhecidas e invisíveis não entram.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-de-barra probe` → FAIL.

- [ ] **Step 3: Implementar o worker**

A thread do probe: `CoInitializeEx(None, COINIT_MULTITHREADED)`, cria `IUIAutomation` via `CoCreateInstance(&CUIAutomation, ...)`; localiza a barra principal com `FindWindowW("Shell_TrayWnd")` que tenha `TrayNotifyWnd`; obtém `ElementFromHandle(taskbar)` e percorre descendentes com `FindAll(TreeScope_Descendants, TrueCondition)`; converte cada elemento em `RawElement` lendo `CurrentName`, `CurrentClassName`, `CurrentAutomationId`, `CurrentControlType`, `CurrentBoundingRectangle`; `CurrentBoundingRectangle` pode falhar por elemento e é ignorado. Chamar `CoUninitialize` no fim. Enumerar janelas filhas diretas de `Shell_TrayWnd` via `EnumChildWindows`, pegar classe e retângulo; ignorar as classes conhecidas. Nunca chamar esse código na thread da barra. O worker publica o snapshot por callback; o callback real só faz `PostMessageW`/canal para a thread da barra.

UIA pode variar por build; a classificação deve aceitar tanto `SystemTrayIcon` quanto elementos com `control_type == UIA_ButtonControlTypeId` dentro da região direita. O teste real `#[ignore] fn live_probe_prints_snapshot()` roda com `cargo test -p monitor-de-barra live_probe_prints_snapshot -- --ignored --nocapture`; no PC atual deve mostrar `tray_left` próximo de 2142, `buttons_right` ≤ 1413 e o widget do BatteryHub como ocupado, se visível.

- [ ] **Step 4: Commit**

```bash
git add crates/app/src/platform/taskbar/probe.rs crates/app/tests/probe_live.rs crates/app/Cargo.toml
git commit -m "feat(taskbar): add isolated uia probe and geometry snapshot"
```

---

### Task 9: Janela da faixa, renderização Direct2D e interação

**Files:**
- Create: `crates/app/src/platform/taskbar/host.rs`, `strip.rs`
- Create: `crates/app/src/render/mod.rs`, `d2d.rs`, `icons.rs`, `strip_view.rs`
- Create: `crates/app/examples/strip_demo.rs`
- Create: `scripts/inspect-taskbar.ps1`
- Modify: `crates/app/src/platform/taskbar/mod.rs`, `crates/app/src/lib.rs`, `crates/app/Cargo.toml` (features Direct2D, DirectWrite, Gdi, Dwm)

**Interfaces:**
- Consumes: `placement::{place, PlacementStabilizer, ...}`, `probe::{GeometrySnapshot, spawn_probe}`, `domain::{IndicatorView, IndicatorState, IconKind, WeatherIcon, PlacementMode}` (definidos na Tarefa 1).
- Produces:
  - `StripModel { segments: Vec<IndicatorView> }`; `StripRender` com `measure(&mut self, model, scale) -> (Size, Size)` (completo e compacto); `render(&mut self, model, mode, theme, scale) -> &[u8]` (BGRA pré-multiplicado).
  - `TaskbarHandle::spawn(backend_tx: Sender<TaskbarEvent>) -> TaskbarHandle`; `TaskbarHandle::set_model(StripModel)`, `set_theme_bar(light: bool)`, `refresh_probe()`, `shutdown()`.
  - `TaskbarEvent { PlacementChanged(PlacementMode), SegmentClicked(IndicatorKind), OpenSettingsRequested, RefreshRequested, QuitRequested, HoverChanged(Option<IndicatorKind>) }`; o menu de contexto é nativo, desenhado com `TrackPopupMenuEx`, e cada item emite o evento correspondente.
  - `TaskbarEvent::PlacementChanged` é emitido só quando o modo muda; o backend usa isso para trocar para ícones da bandeja.

- [ ] **Step 1: Escrever testes de modelo e script de inspeção**

Testes puros: `StripRender`/`strip_view` montam texto de cada segmento (`GPU 45°`, `CPU 52°`, `28°`); `measure` devolve largura completa > compacta; modelo vazio é válido; largura não muda quando só o estado muda de Ok para Stale? (o texto muda para `—` em Unavailable e a largura mínima é estável). Testes de `tray_icon` só entram na Tarefa 11.

`scripts/inspect-taskbar.ps1`: P/Invoke `FindWindow("Shell_TrayWnd")`, enumera filhos, encontra `MonitorDeBarra.Strip`, imprime JSON `{found, visible, parent_ok, rect, tray_rect, buttons_right, overlaps_batteryhub}` e sai com código 0 apenas se `found && visible && parent_ok`. Usar também para o demo.

- [ ] **Step 2: Implementar a renderização**

`d2d.rs`: inicializar COM (`CoInitializeEx` com `COINIT_APARTMENTTHREADED`) na thread da barra e criar `ID2D1Factory` e `IDWriteFactory` uma vez. Para a faixa, criar um DIB de 32 bits top-down com `CreateDIBSection`, um `ID2D1DCRenderTarget`, `BindDC` no HDC do DIB, `SetDpi(96 * scale, 96 * scale)` e dimensões físicas; limpar com `Clear(transparent)`. Desenhar cada segmento: ícone vetorial 16 DIP, texto `Segoe UI Variable Text` (fallback `Segoe UI`) 13 DIP, cores conforme tema da barra; pílula de hover com raio 6 DIP; separadores de 1 px com 35% de opacidade; `heat_level` escolhe cor de atenção/perigo; `Unavailable` usa 55% de opacidade. Atualizar a janela com `UpdateLayeredWindow` usando `ULW_ALPHA`, `AC_SRC_OVER`, `AC_SRC_ALPHA`. Criar `IDWriteTextLayout` com largura e medir; usar `DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES` se disponível pela API de tipografia.

`icons.rs`: desenhar com `ID2D1PathGeometry` os ícones `Gpu` (retângulo com ventoinha), `Cpu` (quadrado com pinos), sol, lua, nuvem, sol/lua entre nuvens, nevoeiro, garoa, chuva, chuva congelante, neve, tempestade e tempestade com granizo. Nada de emoji.

- [ ] **Step 3: Implementar a thread da barra e a janela**

`host.rs` cria uma janela oculta de topo (`WS_OVERLAPPED`, 0×0, `SW_HIDE`) com classe `MonitorDeBarra.Host`; registra `TaskbarCreated` com `RegisterWindowMessageW("TaskbarCreated")`; cria timer de 1 s; cria o worker de probe e recebe snapshots por canal + `PostMessageW(WM_APP_SNAPSHOT)`. Cada snapshot vira candidato de `place()` e passa por `PlacementStabilizer` antes de mover a faixa; `TaskbarEvent::PlacementChanged` só é emitido quando o modo estabilizado muda. Enquanto o modo é `Hidden`, o probe roda a cada 5 s; ao voltar para `Full`/`Compact`, volta a 2 s. `TrayOnly` (Tarefa 11) chama `force(Hidden)` e mantém o probe em 5 s. Canais de comandos usam `PostMessageW(WM_APP_COMMAND)`. Nunca chamar `SendMessageW` para janelas de outro processo.

`strip.rs` registra `MonitorDeBarra.Strip`; `create_strip(taskbar)` com `CreateWindowExW(WS_EX_LAYERED | WS_EX_NOACTIVATE, classe, ..., WS_CHILD | WS_CLIPSIBLINGS, ..., Some(taskbar), ...)`. Guardar o HWND e o HWND da barra; a cada tick confirmar `IsWindow(strip)`, `GetParent(strip) == taskbar` e `IsWindow(taskbar)`; se inválido, destruir se ainda for nosso e recriar. Em `TaskbarCreated`, destruir órfãos `MonitorDeBarra.Strip` filhos da barra e recriar. Em `WM_SETTINGCHANGE`/`WM_THEMECHANGED`, reler `SystemUsesLightTheme` (`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`) e redesenhar. Em `WM_POWERBROADCAST` de retomada, pedir atualização ao backend e forçar probe.

Posicionar com `place()` a partir do último snapshot; se `Hidden`, `ShowWindow(SW_HIDE)` e não mover; se `Full`/`Compact`, `SetWindowPos(..., SWP_NOACTIVATE | SWP_SHOWWINDOW)` com coordenadas relativas ao cliente da barra, e chamar `UpdateLayeredWindow`. Se o snapshot sumir por 3 s, alternar para `Hidden` e emitir `PlacementChanged(Hidden)`. Não usar `SetWindowRgn` nem `SetParent` em janela de outro processo; criar direto com `parent = taskbar`.

Mouse: `WM_MOUSEMOVE` calcula o segmento sob o cursor, atualiza hover e redesenha só se mudou; `WM_MOUSELEAVE` limpa hover; `WM_LBUTTONUP` emite `SegmentClicked(kind)`; `WM_RBUTTONUP` abre menu nativo com “Abrir configurações”, “Atualizar agora”, “Sair”. Tooltip própria `MonitorDeBarra.Tip`: janela em camadas topmost, `WS_EX_NOACTIVATE`, posicionada acima da faixa, mostra `detail` do segmento; esconder em mouse leave, clique, perda de posição ou antes de menu. Em `PlacementMode::Hidden`, esconder tooltip e faixa.

- [ ] **Step 4: Rodar o demo visual e inspecionar**

`crates/app/examples/strip_demo.rs` sobe a thread da barra com modelo falso (`GPU 45°`, `CPU 52°`, `Weather 28°`) e fica vivo até Ctrl+C. Rodar `cargo run -p monitor-de-barra --example strip_demo`. Em outro terminal: `powershell -ExecutionPolicy Bypass -File scripts/inspect-taskbar.ps1` → `found=true`, `visible=true`, `parent_ok=true`, sem sobreposição. Capturar screenshot da barra com `System.Drawing` e conferir visualmente em tema claro e escuro (o tema do Windows desta máquina pode ser alternado nas Configurações; se não for autorizado, registrar a limitação). Matar o demo; confirmar que não sobrou janela `MonitorDeBarra.Strip` nem classe órfã.

- [ ] **Step 5: Testes, clippy e commit**

Run: `cargo test -p monitor-de-barra placement probe strip` → PASS. Se a extração de DIB/Alpha se mostrar instável, registrar o sintoma e ajustar antes do commit; não trocar de técnica sem registrar.

```bash
git add crates/app/src/platform/taskbar crates/app/src/render crates/app/examples crates/app/Cargo.toml scripts/inspect-taskbar.ps1
git commit -m "feat(taskbar): render layered strip with d2d and add host thread"
```

---

### Task 10: Backend, IPC completo do painel, workers e persistência

**Files:**
- Modify: `crates/core/src/ui_ipc.rs`, `crates/core/src/ui_transport.rs`, `crates/core/src/lib.rs`
- Create: `crates/app/src/state.rs`, `crates/app/src/backend.rs`, `crates/app/src/workers/mod.rs`, `workers/sensors.rs`, `workers/weather.rs`, `workers/persistence.rs`
- Modify: `crates/app/src/lib.rs`, `crates/app/src/control.rs`, `crates/app/src/platform/panel.rs`, `crates/app/src/tray.rs`
- Modify: `crates/ui/src/main.rs` (stub mínimo para consumir o snapshot; a UI completa é a Tarefa 12)
- Ensure: `crates/core/src/weather/cache.rs` e `config_store.rs` tenham as APIs usadas

**Interfaces:**
- Consumes: `monitor_core::{config::*, domain::*, weather::*, sensors::*, cpu_ipc::*, ui_ipc::*, ui_transport::*}`, `TaskbarHandle`/`TaskbarEvent`, `PanelController`.
- Produces:
  - `ui_ipc` completo:
    - `UiClientMessage { Hello(UiHello), Command { id: u64, command: UiCommand } }`; `UiServerMessage { Welcome { protocol_version: u32, snapshot: AppSnapshot }, Snapshot(AppSnapshot), CommandResult { id: u64, result: Result<UiValue, UiError> }, ProtocolMismatch { supported: u32 }, Focus, Shutdown }`.
    - `UiCommand` com as variantes do design: `SetIndicatorVisible { kind, visible }`, `MoveIndicator { kind, delta: i8 }`, `SetRefresh { kind: RefreshKind, value: u32 }`, `SetTheme { theme }`, `SetTrayMode { mode }`, `SetFallbackIconMode { mode }`, `SetStartup { enabled }`, `UseIpLocation`, `SetManualLocation { place }`, `ClearLocation`, `SearchPlaces { query }`, `RefreshNow { kind: Option<IndicatorKind> }`, `OpenExternal { url }`, `OpenLogs`, `ActivateCpuHelper`, `RemoveCpuHelper`; serde com tag `type` em `snake_case`.
    - `UiValue { None, Places(Vec<Place>), Refreshed { sensors_updated: bool, weather_updated: bool, weather_retry_after_secs: Option<u64> } }`; `UiError { code: UiErrorCode, message: String, retry_after_secs: Option<u64> }`; `UiErrorCode { InvalidInput, SaveFailed, NoLocation, NotReady, Busy, UnsupportedUrl, Internal, Protocol }`.
    - `AppSnapshot { version: String, save_status: SaveStatus, config_load_status: ConfigLoadStatus, config: Config, indicators: Vec<IndicatorView>, readings: ReadingsView, weather: WeatherView, helper: HelperStatus, placement_mode: PlacementMode, first_run: bool, attribution_links: Vec<AttributionLink> }`; a Tarefa 11 acrescenta `startup_effective: bool`.
    - `ReadingsView { gpu: ReadingState, cpu: ReadingState }`; `WeatherView { state: IndicatorState, temp_c: Option<f32>, label: String, icon: WeatherIcon, place: Option<Place>, updated_at_unix: Option<i64>, freshness: Freshness, description: String }`; `HelperStatus { NotInstalled, Installing, Active { temp_c: f32, at_unix_ms: i64 }, Removing, DriverMissing, UnsupportedCpu, Error { code: i32, message: String }, Cancelled }`; `SaveStatus { Idle, Saved { at_unix_ms: i64 }, Failed { message: String } }`; `ConfigLoadStatus { Normal, FromBackup, DefaultsAfterCorruption { quarantined_path: String }, FutureVersion }`; `AttributionLink { label: String, url: String }`.
  - `platform/panel.rs` ampliado: `UiSink` clonável com `send(&self, UiServerMessage) -> bool`; `PanelEvent { Connected { conn_id: u64, pid: u32, sink: UiSink }, Message { conn_id: u64, message: UiClientMessage }, Disconnected { conn_id: u64 } }`; `PanelController::start(ui_exe: &Path, events: Sender<PanelEvent>)`; `open(tab)`, `focus()`, `shutdown()`. A thread do painel valida `Hello` (versão e PID do filho), emite `Connected` e bombeia quadros; o coordenador envia `Welcome`. O writer é uma thread própria.
  - `state.rs` (regras puras): `build_snapshot(&AppSnapshotInput) -> AppSnapshot`; `validate_command(&Config, &UiCommand, now_unix, last_manual_refresh) -> Result<ConfigChange, UiError>`; `apply_change(Config, ConfigChange) -> Config`; `refresh_allowed(last: Option<i64>, now: i64) -> Result<(), u64>`; testes não usam Win32.
  - `backend.rs`: `BackendHandle { tx: Sender<BackendEvent> }`; `BackendEvent { Panel(PanelEvent), Sensors(SensorUpdate), Weather(WeatherView), PlacesResult { conn_id, request_id, result }, SaveResult { request_id, result }, PlacementChanged(PlacementMode), Taskbar(TaskbarEvent), Resumed, Shutdown }`. O coordenador é dono de `Config`, leituras, clima, helper, placement, save/load status e `Option<UiSink>`.
  - `workers`: `sensors::spawn(...) -> SensorWorker { refresh(), set_interval(Duration), shutdown() }` (emite `SensorUpdate`); `weather::spawn(client, cache_path, updates: Sender<WeatherView>) -> WeatherWorker { configure(LocationSetting, RefreshConfig), refresh_now(), search(query, reply: Sender<Result<Vec<Place>, WeatherError>>), shutdown() }`; `persistence::spawn(config_dir) -> PersistenceWorker { save(Config, reply: Sender<Result<(), StoreError>>) }`.

- [ ] **Step 1: Escrever os testes de estado e protocolo**

Testes em `state.rs`: `build_snapshot` preenche `indicators` na ordem, com `—` e motivo quando indisponível; `set_indicator_visible` / `move_indicator` / `set_refresh` validam (valor fora da faixa e ordem duplicada → `InvalidInput`); `move_indicator` nas bordas não muda a ordem; `use_ip_location` só muda para `Ip` quando chamado explicitamente; `set_manual_location` rejeita nome vazio, lat fora de -90..=90, lon fora de -180..=180 ou NaN; `set_startup`, `activate_cpu_helper` e `remove_cpu_helper` devolvem `NotReady` nesta tarefa; `validate_command` rejeita URL fora da allowlist.

Testes de `RefreshNow` (relógio injetado): `refresh_gpu_or_cpu_is_never_cooldown_limited` → `Refreshed { sensors_updated: true, weather_updated: false, weather_retry_after_secs: None }`; `refresh_weather_is_limited_to_five_minutes` → dentro do descanso `weather_updated: false` com `weather_retry_after_secs > 0`, depois de 5 min `weather_updated: true`; `refresh_all_within_cooldown_still_updates_sensors` → `Some(None)` devolve `sensors_updated: true`, `weather_updated: false`, `Some(restante)`; `refresh_weather_without_location_returns_no_location`; `repeated_sensor_refresh_requests_are_coalesced` (sem erro).

Testes em `ui_ipc.rs`: roundtrip de cada variante de `UiClientMessage`/`UiServerMessage`, tag `type` esperada para dois comandos, `UiErrorCode` roundtrip. Testes de transporte: `server_delivers_command_and_result`, `server_rejects_wrong_pid`, `server_rejects_wrong_protocol_version`.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-core ui_` e `cargo test -p monitor-de-barra state` → FAIL.

- [ ] **Step 3: Implementar o protocolo completo e o servidor do painel**

Ampliar `ui_ipc` e `ui_transport`. Em `platform/panel.rs`, após `Hello` válido (versão e PID do filho), o servidor cria o canal de saída, entrega o `UiSink` ao coordenador em `PanelEvent::Connected { conn_id, pid, sink }` e não envia `Welcome`: o coordenador responde `Welcome { protocol_version, snapshot }` ao receber `Connected`. Cada `Command` vira `PanelEvent::Message`; `Hello` inválido, erro de enquadramento ou queda do pipe viram `Disconnected`. O writer thread termina com `Shutdown` ou queda do pipe. O `PanelController` continua cuidando só do processo, job object, pipe e foco.

- [ ] **Step 4: Implementar estado, coordenador e workers**

Coordenação:
- No boot, carrega `ConfigStore` e cache do clima; cria `SensorService` (GPU real e `CpuClient` opcional) e `WeatherEngine`; sobe as threads de sensores, clima e persistência, a thread da barra e o painel; registra o tratamento de `TaskbarEvent` e de retomada de energia.
- `publish()` monta `AppSnapshot`, envia `UiServerMessage::Snapshot` ao `UiSink` conectado, envia `ControlMsg::Snapshot(Box<AppSnapshot>)` para a bandeja e `TaskbarHandle::set_model(StripModel { segments: snapshot.indicators.clone() })` quando o modelo muda.
- Comandos de configuração: validar, enfileirar (máximo 16; acima disso responder `Busy`), enviar `SaveRequest` à thread de persistência e só aplicar o candidato em `SaveResult(Ok)`. Em sucesso: atualizar `save_status = Saved { at_unix_ms }`, reconfigurar workers/barra, publicar e responder `Ok`. Em erro: manter o config anterior, `save_status = Failed`, responder `SaveFailed` ao comando e a todos os que estavam na fila, limpar a fila e publicar.
- `SearchPlaces`: validar consulta (trim com pelo menos 3 caracteres) e repassar ao worker de clima com `conn_id`/`request_id`; o resultado volta como `PlacesResult` e vira `CommandResult` `Places` ou `UiError`. `OpenExternal`: allowlist exata de URLs https (Open-Meteo, licença CC BY 4.0, GeoNames, ipdata.co, PawnIO, módulos PawnIO) e `ShellExecuteW("open")`. `OpenLogs`: cria `%LOCALAPPDATA%\MonitorDeBarra\logs` se preciso e abre a pasta com `ShellExecuteW("explore")`; usa o diretório configurado, nunca uma URL. `RefreshNow`: `Some(Gpu)`/`Some(Cpu)` acorda o worker de sensores na hora; `Some(Weather)` chama o worker de clima e obedece ao descanso de 5 min, devolvendo `UiValue::Refreshed` mesmo em descanso (nunca `RateLimited`); `None` sempre acorda os sensores e tenta o clima, devolvendo `sensors_updated: true` e `weather_updated`/`weather_retry_after_secs` conforme o descanso e a localização. O limite de 5 min é um único timestamp do clima; leituras de GPU/CPU não entram nele. `weather_updated` indica que a tentativa de clima foi iniciada, não que a rede respondeu. `Some(Weather)` sem localização devolve `UiErrorCode::NoLocation`.
- `SetStartup`, `ActivateCpuHelper` e `RemoveCpuHelper` devolvem `NotReady` até as Tarefas 11 e 13.

Workers `std::thread`:
- Sensores: laço com `Condvar`/timeout; lê `SensorService::poll`, envia `SensorUpdate` só quando muda; acorda em `refresh()`.
- Clima: laço com timeout até o próximo fetch; em `LocationSetting::Unset` nunca chama rede; em `Ip`, respeita cache de localização de 24 h; em `Manual`, usa o lugar; `configure` cancela a espera e recalcula; `search` roda na própria thread de clima, em linha, com timeout de 8 s (não há busca concorrente); ao falhar, usa `backoff_delay` e `Retry-After`.
- Persistência: recebe `SaveRequest`, chama `ConfigStore::save`, responde pelo canal; nenhum `std::fs` na thread de controle, na barra ou no painel.
- Sob `MONITOR_DE_BARRA_FAKE=1`, usar provedores falsos de GPU/CPU/clima, lista fixa de cidades e, a partir da Tarefa 11, `RegistryOps` falso; sem rede e sem tocar no registro real.

- [ ] **Step 5: Testar o fluxo com dados falsos**

Run: `MONITOR_DE_BARRA_FAKE=1 cargo run -p monitor-de-barra -- --hidden`; abrir pela segunda instância; conferir que o stub do painel recebe e mostra o snapshot (GPU 45 °C, CPU 52 °C, clima 28 °C, localização sem IP) e que a faixa mostra `GPU 45° CPU 52° 28°`. Trocar um comando via teste do coordenador ou pelo stub e conferir `Snapshot` novo. Rodar `cargo test -p monitor-core` e `cargo test -p monitor-de-barra` → PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/core/src/ui_ipc.rs crates/core/src/ui_transport.rs crates/core/src/lib.rs crates/app/src crates/ui/src/main.rs
git commit -m "feat(app): wire state, workers, persistence and typed panel ipc"
```

---

### Task 11: Bandeja nativa — fallback numérico, ícone único, autostart e energia

**Files:**
- Modify: `crates/core/src/ui_ipc.rs` (campo `startup_effective` em `AppSnapshot`), `crates/app/src/state.rs` (novo campo no snapshot)
- Create: `crates/app/src/render/tray_icon.rs`, `crates/app/src/platform/autostart.rs`
- Modify: `crates/app/src/render/mod.rs`, `crates/app/src/state.rs`, `crates/app/src/backend.rs`, `crates/app/src/control.rs`, `crates/app/src/tray.rs`, `crates/app/src/lib.rs` (config dir via `MONITOR_DE_BARRA_CONFIG_DIR`), `crates/app/src/platform/taskbar/host.rs`, `crates/app/src/platform/taskbar/mod.rs`

**Interfaces:**
- Consumes: `AppSnapshot`, `PlacementMode`, `IndicatorView`, `Config`, `UiCommand::SetStartup`, `TaskbarHandle`.
- Produces:
  - `TrayPlan { icons: Vec<TrayIconSpec> }`; `TrayIconSpec { id: TrayIconId, kind: TrayIconKind, tooltip: String }`; `TrayIconId { Main, Gpu, Cpu, Weather, Single }`; `TrayIconKind { Main, Numeric(IndicatorKind), Single }`; `reconcile_plan(config: &Config, placement: PlacementMode, indicators: &[IndicatorView]) -> TrayPlan` pura.
  - `render::tray_icon::render_numeric_icon(view: &IndicatorView, size: u32) -> Vec<u8>` (BGRA 32×32/48×48) e `render_single_icon(indicators: &[IndicatorView], size: u32) -> Vec<u8>`; `hicon_from_bgra(pixels: &[u8], size: u32) -> Result<OwnedIcon, TrayIconError>` via `CreateDIBSection` + `CreateIconIndirect`.
  - `autostart::is_enabled(exe_path: &Path) -> bool`; `autostart::set(enabled: bool, exe_path: &Path) -> Result<(), AutostartError>`; `trait RegistryOps { read_run_value(&self, name) -> Option<String>; write_run_value(&self, name, value); delete_run_value(&self, name); read_startup_approved(&self, name) -> Option<Vec<u8>>; delete_startup_approved(&self, name); }` com `WinRegistryOps`; `startup_approved_is_disabled(bytes: Option<&[u8]>) -> bool` (primeiro byte ímpar, ex. `0x03`/`0x07`, significa desabilitado pelo Windows). `is_enabled` é verdadeiro só se o valor em `Run` aponta para este executável com ` --autostart` e `StartupApproved\Run\MonitorDeBarra` não está desabilitado. `set(true)` grava `Run` e apaga o valor em `StartupApproved`; `set(false)` apaga os dois. `reconcile_startup(config: &mut Config, effective: bool) -> bool` pura.
  - `TrayCommand { OpenSettings(PanelTab), RefreshNow, SetIndicatorVisible(IndicatorKind, bool), Quit }`; clique esquerdo no principal/`single` abre Painel; nos numéricos, abre `Climate` para clima e `Panel` para GPU/CPU; direito abre menu nativo. `BackendEvent::TrayCommand` e `TaskbarEvent::Resumed` adicionados. Novo `TaskbarHandle::set_tray_only(bool)`: `true` chama `stabilizer.force(Hidden)` e esconde a faixa; `false` remove o forçamento e deixa a histerese recuperar com os próximos snapshots. `TrayCommand::RefreshNow` envia `RefreshNow { kind: None }` ao coordenador.
  - Menu nativo: “Abrir configurações”, itens marcáveis “GPU”, “CPU”, “Clima”, separador, “Atualizar agora”, “Sair”. `Tray` (na thread de controle) aplica o plano via `Shell_NotifyIconW(NIM_ADD/NIM_MODIFY/NIM_DELETE)` com IDs estáveis 1..5 e guarda os `HICON`; nunca sobra ícone antigo.
  - `SetStartup`: chama `autostart::set` com o executável atual; se falhar, responde `UiErrorCode::SaveFailed` com a mensagem do erro, sem alterar `config.startup.with_windows`; se der certo, segue o fluxo de save da Tarefa 10. `startup_effective` é lido do registro em cada snapshot. No boot, `reconcile_startup` ajusta `config.startup.with_windows` para `false` quando o registro não aponta para este executável.

- [ ] **Step 1: Escrever testes de ícones, plano e autostart**

`numeric_icon_has_expected_size_and_nonempty_pixels`: 32×32 → 4096 bytes e pelo menos um pixel com alfa > 0; idem `single_icon`; `hicon_from_bgra` devolve handle não nulo e é destruído no drop (teste Windows). `reconcile_plan` cobre todas as combinações: `TaskbarPreferred` + `Full`/`Compact` → só `Main`; `TaskbarPreferred` + `Hidden` → numéricos dos visíveis; fallback `Single` → só `Single`; nenhum indicador visível → `Main`; `TrayOnly` → fallback sempre; tooltip com ≤ 120 caracteres e `—` para indisponível.

Autostart com `FakeRegistryOps`: caminho com espaços vira `"C:\...\monitor-de-barra.exe" --autostart`; `is_enabled` aceita só o caminho efetivo + flag; caminho diferente ou valor ausente → `false`; `startup_approved_is_disabled` trata `[0x03, ...]` e `[0x07, ...]` como desabilitado e `None`/`[0x02, ...]`/`[0x06, ...]` como habilitado; com `Run` correto mas `StartupApproved` ímpar, `is_enabled` → `false`; `set(true)` grava `Run` e apaga `StartupApproved`; `set(false)` apaga os dois; `reconcile_startup` ajusta o campo. Testar que `SetStartup` com `RegistryOps` que falha não envia save e não muda o snapshot.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-de-barra tray autostart` → FAIL.

- [ ] **Step 3: Implementar ícones, bandeja nativa e autostart**

`render/tray_icon.rs`: desenhar o glifo do indicador e o número com `ID2D1DCRenderTarget` no mesmo DIB 32×32/48×48 (fundo transparente, cor conforme tema da barra), devolver BGRA e converter em `HICON`; `render_single_icon` desenha um termômetro/medidor com o valor mais quente ou “—”. `tray.rs`: `Shell_NotifyIconW` com `NIF_MESSAGE | NIF_ICON | NIF_TIP`, callback `WM_APP_TRAY`; `TrackPopupMenuEx` com `SetForegroundWindow` antes e `PostMessageW(WM_NULL)` depois; `CheckMenuItem` para os indicadores; aplicar `TrayPlan` remove primeiro os IDs que saíram do plano e depois adiciona/modifica os atuais.

`control.rs`: ao receber `ControlMsg::Snapshot`, guarda o último snapshot, aplica `Tray::apply(&snapshot)` e atualiza o menu. `backend.rs`: `PlacementChanged` atualiza `placement`, publica snapshot e a bandeja reconcilia; `TrayOnly` chama `TaskbarHandle::set_tray_only(true)` e a bandeja usa fallback sempre; `TaskbarPreferred` chama `set_tray_only(false)` e usa faixa em `Full`/`Compact`; a volta de `Hidden` para visível é automática pela histerese da Tarefa 7. `SetStartup` passa por `autostart::set` antes do save. `host.rs` emite `TaskbarEvent::Resumed`; o coordenador espera 2 s e chama refresh dos workers de sensores e clima.

- [ ] **Step 4: Testar no Windows real**

Com `MONITOR_DE_BARRA_CONFIG_DIR` apontando para uma pasta temporária e `MONITOR_DE_BARRA_FAKE=1`, gerar configs com `tray.mode = tray_only` e conferir na bandeja 3 ícones numéricos com valores, depois `fallback_icon_mode = single` e por fim `tray.mode = taskbar_preferred`; confirmar que nunca sobram ícones. Guardar capturas em `docs/screenshots/tray-*.png`. Testar o registro real só na Tarefa 12/14 pela UI; os testes unitários usam `FakeRegistryOps`.

- [ ] **Step 5: Commit**

```bash
git add crates/core/src/ui_ipc.rs crates/app/src/render/tray_icon.rs crates/app/src/render/mod.rs crates/app/src/platform/autostart.rs crates/app/src/tray.rs crates/app/src/state.rs crates/app/src/backend.rs crates/app/src/control.rs crates/app/src/lib.rs crates/app/src/platform/taskbar/host.rs crates/app/src/platform/taskbar/mod.rs
git commit -m "feat(tray): add native numeric and single fallbacks with autostart"
```

---

### Task 12: Painel de configurações em GPUI

**Files:**
- Create: `crates/ui/assets/icons/{gpu,cpu,clear-day,clear-night,partly-cloudy-day,partly-cloudy-night,cloudy,fog,drizzle,rain,freezing-rain,snow,thunderstorm,thunderstorm-hail,unknown,close,chevron-up,chevron-down,check,search}.svg` (ícones próprios, MIT)
- Create: `crates/ui/src/lib.rs`, `assets.rs`, `panel_app.rs`, `pipe_client.rs`, `theme.rs`, `view_model.rs`
- Create: `crates/ui/src/widgets/mod.rs`, `titlebar.rs`, `button.rs`, `switch.rs`, `segmented.rs`, `tabs.rs`, `text_input.rs`, `toast.rs`
- Create: `crates/ui/src/views/mod.rs`, `panel.rs`, `climate.rs`, `system.rs`
- Modify: `crates/ui/src/main.rs`, `crates/ui/Cargo.toml` (adicionar `windows = "0.101"` com features de Dwm e WindowsAndMessaging para tema, destaque, alto contraste e `IsIconic`; `raw-window-handle = "0.6"` para obter o HWND)
- Create: `scripts/capture-window.ps1`; capturas finais em `docs/screenshots/`

**Interfaces:**
- Consome `monitor_core::{config::*, domain::*, ui_ipc::*, ui_transport::*}` e `gpui`/`gpui_platform` 0.3.0.
- Produz:
  - `PanelClient::connect(pipe_name, timeout) -> Result<PanelClient, ClientError>`; `send(&self, UiCommand) -> u64`; `events() -> async_channel::Receiver<ClientEvent>`; `ClientEvent { Snapshot(AppSnapshot), Result { id: u64, result: Result<UiValue, UiError> }, Disconnected }`. Thread leitora e escritora próprias; o foreground do GPUI nunca bloqueia no pipe.
  - `PanelApp` (entidade raiz): `snapshot: Option<AppSnapshot>`, `active_tab: PanelTab`, `view: ViewModel`, `client: PanelClient`, `window_active: bool`; implementa `Render` e trata eventos do cliente via `cx.spawn`.
  - `theme::Palette` com tokens da seção 6.1 (claro/escuro), `accent_for_theme(system_argb, mode) -> Rgba` (ajusta contraste ≥ 4,5:1 com o texto do botão), `Palette::high_contrast()` a partir de `GetSysColor` quando `SPI_GETHIGHCONTRAST` está ativo; `Palette::resolve(theme: Theme, window_appearance: WindowAppearance, high_contrast: bool)`.
  - `view_model::ViewModel` puro: aba ativa, seleção de localização, busca (texto, resultados, índice, `searching`), `pending: HashMap<u64, PendingControl>`, `toast`, `last_save_seen`, `refresh_cooldown_until`, confirmação de remoção/limpeza; sem chamadas de rede, disco ou Win32.

**Requisitos visuais e de comportamento:**
- Paleta e tipografia da seção 6.1: Segoe UI Variable Text/Display com fallback Segoe UI; corpo 14 DIP, secundário 12,5 DIP, título de seção 16 DIP semibold, título da página 20 DIP semibold, título da janela 12,5 DIP. Sem roxo, gradientes, emojis como ícone, cartão dentro de cartão ou texto de marketing. Alvos ≥ 32×32 DIP, ações principais 44 DIP, foco 2 DIP, raio 6–8 DIP.
- Janela 600×680 DIP, mínimo 520×560 DIP, centralizada, altura limitada à área útil menos 48 DIP, redimensionável, sem botão maximizar nem minimizar (`is_minimizable: false`; o GPUI 0.3.0 não tem `is_maximizable` em `WindowOptions`, então não cite esse campo). `TitlebarOptions { title: "Monitor de Barra", appears_transparent: true }`, `window_background: Opaque`. Barra de título própria de 40 DIP: arrastar com `start_window_move`, apenas botão Fechar (`window.remove_window()`), `insert_window_control_hitbox` para `Close`; sem botões Minimizar/Maximizar. Fechar e `Esc` chamam `remove_window`; o processo sai com `QuitMode::LastWindowClosed`.
- Minimização forçada pelo shell: enquanto a janela existir, um timer de 1 s obtém o HWND via `HasWindowHandle` (`raw-window-handle`) e chama `IsIconic`; se estiver minimizada, chama `window.remove_window()` e encerra o processo (fechar para a bandeja). Isso cobre Win+D e impede janela minimizada viva com o redesenho extra do GPUI 0.3.0.
- Tema: `Config.theme` controla a janela inteira; `System` usa `window.appearance()` e `cx.observe_window_appearance`. Quando `theme` muda no snapshot, a janela atual redesenha com a nova paleta. Alto contraste verificado na abertura.
- Widgets:
  - `Button`: primário, secundário, fantasma e perigo; foco, hover, pressionado, desabilitado; clique, Enter/Espaço quando focado e ação acessível; `Role::Button` e `aria_label`.
  - `Switch`: `Role::Switch`, `aria_toggled(gpui::Toggled::True/False)`, clique e Espaço.
  - `Segmented`: grupo de `Role::RadioButton` com `aria_selected`; setas esquerda/direita mudam a opção; callbacks disparam o comando.
  - `Tabs`: `Role::TabList` com três `Role::Tab` (`aria_selected`, ids estáveis `tab-panel`, `tab-climate`, `tab-system`), setas esquerda/direita trocam a aba; conteúdo em `Role::TabPanel`.
  - `TextInput`: entidade com `FocusHandle`, `EntityInputHandler`, seleção, cursor, Backspace/Delete, setas, Home/End, Ctrl+A/C/V/X, colagem, IME e acentos; `Role::TextInput`, `aria_label`; emite `Changed(String)` e `Submitted`. Base no exemplo `input.rs` do GPUI com atribuição Apache-2.0 no cabeçalho e em `THIRD-PARTY-NOTICES.md`.
  - `Titlebar` e `Toast`: a barra de título tem só o botão Fechar (nome acessível “Fechar”), arrasto e duplo clique sem efeito; o toast de “Salvo”/erro usa `Role::Status`/`Role::Alert` e só é atualizado em mudança de estado; sem animação obrigatória.
  - Rolagem vertical do corpo com `overflow_y_scroll`; nada é cortado em 520×560.
- **Painel:** cartão de prévia com os indicadores visíveis na ordem, usando os ícones SVG e os textos de `snapshot.indicators` (estado vazio “Nenhum indicador visível”); lista “Indicadores” com uma linha por `IndicatorKind` (ícone, nome, valor/estado de `readings`/`indicators`, switch, botões ↑/↓ com `aria_label` “Mover GPU para cima” etc., desabilitados nas bordas). Toggles enviam `SetIndicatorVisible`; setas enviam `MoveIndicator`. “Atualização”: Sensores (2/5/10 s) e Clima (15/30/60 min) com `SetRefresh`; “Atualizar agora” envia `RefreshNow { kind: None }` e interpreta `UiValue::Refreshed`: se `weather_retry_after_secs` vier, inicia a contagem regressiva com esse valor; se `weather_updated` for true, inicia 300 s; se não houve clima (sem localização), mantém o botão habilitado. Durante o descanso do clima os sensores continuam sendo atualizados; o toast diz “Dados atualizados” ou “Sensores atualizados; clima em descanso”.
- **Clima:** cartão “Agora em {cidade, estado}” com ícone, condição, temperatura grande e “Atualizado às HH:mm” ou “Desatualizado há …” calculado de `updated_at_unix`/`freshness`; sem localização, oferecer “Detectar por IP” e “Escolher cidade”; escolher IP mostra o aviso “A detecção usa seu IP para estimar a cidade. O provedor vê seu IP; a localização é aproximada.” e só então habilita “Detectar”, que envia `UseIpLocation`. No modo manual, campo `TextInput` com rótulo “Cidade”, debounce de 500 ms e mínimo de 3 caracteres, enviando `SearchPlaces`; resultados em lista navegável por setas/Enter, seleção envia `SetManualLocation { place }`; estado sem resultados e estado buscando; “Limpar localização” pede confirmação inline e envia `ClearLocation`. Links de `attribution_links` enviam `OpenExternal`; incluir “IP geolocation by ipdata.co” quando o provedor ativo for ipdata.
- **Sistema:** Aparência (Claro/Escuro/Sistema) com `SetTheme`; “Iniciar com o Windows” com switch ligado a `startup_effective` e `SetStartup` (texto “Abre em segundo plano, sem janela.”); Posição dos indicadores (Na barra / Ícones da bandeja) com `SetTrayMode`; fallback (Ícones numéricos / Ícone único) com `SetFallbackIconMode`; cartão “Temperatura da CPU” com estados de `HelperStatus`: `NotInstalled` (explicação + “Ativar leitura da CPU”), `Installing` (texto “Instalando…” + indicador de progresso sem bloquear), `Active` (temperatura + “Remover auxiliar” com confirmação), `Removing` (texto “Removendo…” + indicador de progresso), `DriverMissing`/`UnsupportedCpu`/`Error`/`Cancelled` (mensagem amigável + “Tentar novamente”; link PawnIO via `OpenExternal` só se aplicável). `ActivateCpuHelper`/`RemoveCpuHelper` enviam os comandos; `NotReady` da Tarefa 10 aparece como erro inline discreto e some quando a Tarefa 13 ligar o fluxo. Rodapé com versão, “Privacidade” (texto inline curto), “Abrir logs” (`OpenLogs`) e atribuições Open-Meteo/CC BY 4.0/GeoNames.
- **Estados e erro:** primeira leitura “Lendo…”, indisponível “Sem leitura” com motivo, offline com hora do último dado, modo alternativo “Modo alternativo: ícones da bandeja” quando `placement_mode == Hidden` e `tray.mode == TaskbarPreferred`; erro de comando aparece em banner inline com a mensagem do `UiError` e o controle volta ao valor do último snapshot; “Salvo” aparece quando `SaveStatus::Saved { at_unix_ms }` muda; `SaveStatus::Failed` fica em banner até o próximo save. Indicadores pendentes ficam desabilitados enquanto o comando correspondente não responde.
- **Teclado e acessibilidade:** Tab/Shift+Tab com `.tab_stop(true)` e ações próprias no root; Ctrl+1/2/3, F5 e Esc; setas em abas/segmentados; Enter/Espaço em botões/switch. Anel de foco 2 DIP visível em todos os controles. IDs AccessKit estáveis por chave de dados, nunca por posição. `Role::Status`/`Role::Alert` só em “Salvo”, erros e mudanças de estado, nunca a cada leitura.
- **Pipe:** ao abrir, `main.rs` conecta com timeout de 2 s, envia `Hello` com `--tab`; se falhar, `MessageBoxW` “Abra o Monitor de Barra pela bandeja” e sai com 2. O `PanelApp` só renderiza depois do `Welcome`; até lá mostra “Conectando…”. `Disconnected` ou `Shutdown` fecham a janela e o processo.

- [ ] **Step 1: Escrever testes de `view_model` e `theme`**

Testes: `initial_tab_is_climate_on_first_run_unless_overridden`; `arrow_and_ctrl_tab_changes_cycle_all_tabs`; `search_requires_three_chars_and_debounces`; `search_results_ignore_stale_request_id`; `save_toast_only_on_new_saved_timestamp`; `save_failure_sets_banner_until_next_snapshot`; `pending_command_disables_only_its_control`; `refresh_result_sets_cooldown_and_counts_down` (`weather_retry_after_secs`, `weather_updated` e ausência de localização); `clear_and_remove_need_confirmation`; `helper_state_maps_to_expected_copy_and_action`; `preview_empty_when_all_hidden`; `accent_contrast_is_at_least_4_5_for_light_and_dark`; `high_contrast_uses_system_colors`; `palette_tokens_match_design_hex_values`.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-de-barra-ui` → FAIL de compilação.

- [ ] **Step 3: Implementar `pipe_client`, `view_model`, `theme` e ícones SVG**

`pipe_client.rs`: connect + Hello; writer thread recebe comandos por `std::sync::mpsc` e incrementa `id`; reader thread converte `UiServerMessage` em `ClientEvent` e envia por `async_channel::unbounded`; em `Disconnected`, encerra os dois threads. `theme.rs`: ler `DwmGetColorizationColor`/registro de destaque uma vez na abertura, aplicar `accent_for_theme`, ler `SPI_GETHIGHCONTRAST`/`GetSysColor`; tokens exatos do design. `assets.rs`: `AssetSource` embute os SVGs com `include_str!` em um mapa estático, sem dependência nova. Ícones próprios em SVG simples (viewBox 16×16, `currentColor`).

- [ ] **Step 4: Implementar widgets, janela e as três abas**

Ordem: `Button`, `Switch`, `Segmented`, `Tabs`, `Toast`, `Titlebar`, `TextInput`; `PanelApp` com `WindowOptions` (`is_minimizable: false`; sem `is_maximizable`, que não existe no GPUI 0.3.0) e barra de título sem botão maximizar; `views/panel.rs`, `views/climate.rs`, `views/system.rs`. O `PanelApp` processa `ClientEvent` num `cx.spawn` que faz `this.update(cx, ...)` e `cx.notify()`; ao receber `Snapshot`, chama `view.note_snapshot` e limpa pendências cujo `CommandResult` já chegou. Em `CommandResult(Err)`, mostra banner e remove a pendência. O timer de minimização forçada roda em `cx.spawn_in(window, ...)` com `background_executor().timer(Duration::from_secs(1))`, consulta `IsIconic` pelo HWND obtido com `HasWindowHandle` e fecha a janela se minimizada. `TextInput` segue o exemplo oficial `input.rs` (Apache-2.0) com atribuição.

- [ ] **Step 5: Testes, build e revisão visual com dados falsos**

Run: `cargo test -p monitor-de-barra-ui` → PASS; `cargo build -p monitor-de-barra-ui` → PASS.
Run com dados falsos: `MONITOR_DE_BARRA_FAKE=1 MONITOR_DE_BARRA_CONFIG_DIR=<pasta temporária> cargo run -p monitor-de-barra -- --hidden`, abrir pela segunda instância. Percorrer as três abas, alternar todos os controles, reordenar, trocar tema (Claro/Escuro/Sistema), testar busca de cidade falsa e estados de localização, confirmar que “Salvo” aparece e erros simulados ficam inline. Capturar `docs/screenshots/panel-light.png`, `panel-dark.png`, `climate.png`, `system.png` com `scripts/capture-window.ps1` (PrintWindow; se sair preto, capturar a região visível da janela em primeiro plano). Revisar: sem corte em 600×680 e 520×560, sem sobreposição, sem aparência de painel técnico. Pressionar Win+D com o painel aberto e confirmar que o painel fecha e o `monitor-de-barra-ui.exe` encerra (não fica minimizado vivo).
Run: `cargo build --release -p monitor-de-barra-ui` (fxc/GPUI) → PASS.

- [ ] **Step 6: Testar com dados reais e teclado**

Run: `MONITOR_DE_BARRA_CONFIG_DIR=<pasta temporária> cargo run -p monitor-de-barra -- --hidden` (rede ligada), abrir pela segunda instância. Conferir clima real, consentimento de IP (nenhuma chamada a `ipwho.is` antes de clicar em “Detectar” — observar logs), busca de cidade real, GPU real; CPU deve mostrar `—` e “Ativar leitura da CPU”. Percorrer todas as abas só com Tab/Shift+Tab/setas/Enter/Espaço/Esc; capturar uma tela com foco visível. Passar pelo Narrador em uma aba de cada vez e anotar em `docs/TESTING.md` o que foi verificado (criar o arquivo com a seção de acessibilidade se ainda não existir; a Tarefa 14 completa). Testar `SetStartup` pelo switch (registro real) e desligar ao fim.

- [ ] **Step 7: Commit**

```bash
git add crates/ui scripts/capture-window.ps1 docs/screenshots docs/TESTING.md
git commit -m "feat(ui): add gpui settings panel with native widgets and states"
```

---

### Task 13: Ativação e remoção do auxiliar de CPU com UAC

**Files:**
- Create: `crates/app/src/setup_cpu.rs`
- Modify: `crates/app/src/main.rs` (detectar `--cpu-setup`/`--cpu-remove` antes do mutex), `crates/app/src/backend.rs`, `crates/app/src/state.rs`, `crates/app/src/lib.rs`, `crates/core/src/ui_ipc.rs` (variante `HelperStatus::Removing`)
- Create: `docs/UNINSTALL.md`

**Interfaces:**
- Consome: `monitor_core::cpu_ipc`, `monitor_core::sensors::CpuClient`, `monitor_core::ui_ipc::HelperStatus`, `cputemp` binário e módulos em `helper/pawnio` (copiados para o lado do `monitor-de-barra.exe` no pacote).
- Produz:
  - CLI: `monitor-de-barra.exe --cpu-setup` e `--cpu-remove`; executam antes do mutex, sem bandeja e sem painel, e saem com código:
    - `0` serviço instalado e iniciado; `2` PawnIO ausente ou winget falhou; `3` falha ao copiar; `4` falha no serviço; `5` serviço iniciou mas não publicou leitura em 15 s; `6` precisa de administrador; `10` remoção ok; `11` remoção parcial.
  - `setup_cpu::install(progress: &dyn Fn(SetupStage)) -> Result<(), SetupError>`; `SetupStage { Checking, InstallingPawnIo, Copying, CreatingService, Starting, WaitingReading }`; `setup_cpu::remove(progress) -> Result<(), SetupError>`; `setup_cpu::run_cli(mode: SetupMode) -> i32`; `exit_code_to_status(code: i32) -> HelperStatus`.
  - `HelperStatus` ganha `Removing`. Backend trata `UiCommand::ActivateCpuHelper` e `RemoveCpuHelper`: impede operação concorrente (`Busy`), marca `Installing`/`Removing` e publica snapshot; dispara `ShellExecuteExW(verb="runas", file=current_exe, params="--cpu-setup|--cpu-remove", SEE_MASK_NOCLOSEPROCESS)` em thread de espera, com timeout de 240 s; `ERROR_CANCELLED` (1223) vira `Cancelled`; ao terminar, emite `BackendEvent::HelperFinished { action, exit_code }`.
  - Ao fim de instalação com código 0, o coordenador lê `CpuClient::open()?.read(now)` uma vez e mapeia `Ok`/`UnsupportedCpu`/`DriverMissing`/`ReadError` para `Active`/`UnsupportedCpu`/`DriverMissing`/`Error`; acorda o worker de sensores. Em código 10, define `NotInstalled` e acorda o worker. Em código de erro, `exit_code_to_status` define `DriverMissing` (2), `Error { code, message }` (3, 4, 5, 6, 11) ou `Cancelled`. O serviço não mantém arquivo de log próprio: o diagnóstico vem do status compartilhado, do `--once` e do log de Serviços do Windows; `OpenLogs` continua mostrando só `%LOCALAPPDATA%\MonitorDeBarra\logs`.

- [ ] **Step 1: Testes de funções puras**

`setup_cpu` deve ter funções puras testáveis: `service_bin_path(program_files, exe_dir)` → `%ProgramFiles%\Monitor de Barra\cpu-helper\monitor-cputemp.exe`; `required_files(exe_dir)` inclui `monitor-cputemp.exe`, `pawnio\AMDFamily17.bin`, `pawnio\IntelMSR.bin`, `pawnio\COPYING`; `exit_code_to_status(code)` para todos os códigos e `ERROR_CANCELLED`; `setup_command_args(mode)` devolve `--cpu-setup`/`--cpu-remove`; `is_admin()` via token. Testes de existência de arquivos em diretório temporário com arquivos falsos; não tocar em Program Files nem SCM. Teste de `SetupError` → código de saída.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p monitor-de-barra setup_cpu` → FAIL.

- [ ] **Step 3: Implementar instalação e remoção**

`main.rs` detecta `--cpu-setup`/`--cpu-remove` antes de qualquer mutex ou janela e chama `setup_cpu::run_cli`, saindo com o código retornado. `setup_cpu.rs`:
1. Exigir token elevado (`CheckTokenMembership` com `BUILTIN\Administrators`); se não, código 6.
2. Verificar `\\?\GLOBALROOT\Device\PawnIO` abrível. Se não, executar `winget.exe` (procurar em `PATH` e em `%LOCALAPPDATA%\Microsoft\WindowsApps`) com `install --id namazso.PawnIO --exact --silent --accept-package-agreements --accept-source-agreements --disable-interactivity`, sem janela (`CREATE_NO_WINDOW`), timeout de 180 s. Reabrir o dispositivo; se ainda faltar, devolver 2. Não tentar baixar executável de terceiros.
3. Criar `%ProgramFiles%\Monitor de Barra\cpu-helper\pawnio`; copiar o auxiliar e os quatro arquivos exigidos; se já existir serviço, parar antes de sobrescrever; falha de cópia → 3.
4. Abrir SCM com `SC_MANAGER_ALL_ACCESS`; criar ou atualizar serviço `MonitorDeBarraCpu` com `binPath` entre aspas, tipo `SERVICE_WIN32_OWN_PROCESS`, início `SERVICE_AUTO_START`, conta `LocalSystem`, display name “Monitor de Barra - temperatura da CPU”; dependência `PawnIO` só se o serviço existir. Iniciar e esperar `SERVICE_RUNNING`; falha → 4.
5. Aguardar até 15 s a seção `Global\MonitorDeBarraCpuTemp_v1` publicar um status válido: `Ok` ou `UnsupportedCpu` → devolver 0 (o coordenador lê o status real pelo IPC e a UI mostra “Ativo” ou “CPU não suportada”); `DriverMissing`, `ReadError` ou nenhuma seção após 15 s → devolver 5, tratado na UI como “Reinicie o Windows e verifique”; nunca declarar sucesso sem uma leitura publicada.
6. Remoção: abrir serviço, enviar `SERVICE_CONTROL_STOP`, esperar `SERVICE_STOPPED` até 15 s, `DeleteService`, fechar; remover `%ProgramFiles%\Monitor de Barra\cpu-helper` (somente se contiver nossos arquivos; apagar recursivamente; ignorar `NotFound`); não remover PawnIO; código 10/11.

O binário principal usa `windows_subsystem` em release; sem console, não imprimir; diagnosticar por código de saída e por `logs/setup.log` (sem dados sensíveis).

- [ ] **Step 4: Integração no backend**

No coordenador, tratar `ActivateCpuHelper` e `RemoveCpuHelper`: se `helper` já for `Installing`/`Removing`, responder `Busy`; se `Active` e comando for ativar, responder `Ok`; se `NotInstalled` e comando for remover, responder `Ok`. Marcar `HelperStatus::Installing`/`Removing`, publicar snapshot, disparar a thread de `ShellExecuteExW` e responder ao comando só quando `HelperFinished` chegar (com `Ok` ou `UiErrorCode::Internal`/`Cancelled`). O worker de sensores expõe `refresh()` e é acordado ao terminar. Ao abrir o app, se o auxiliar já estiver ativo, `CpuClient` mostra `Active` naturalmente. A UI já renderiza `Installing` e `Removing`.

- [ ] **Step 5: Teste manual com UAC (requer autorização do usuário)**

Só com o usuário presente e autorizando:
1. Clicar “Ativar leitura da CPU”; aceitar o UAC; confirmar instalação do PawnIO via winget e criação do serviço (`sc query MonitorDeBarraCpu`).
2. Rodar `monitor-cputemp.exe --once` elevado e comparar a leitura com o Windows/HWiNFO/BatteryHub.
3. Confirmar que a faixa mostra a temperatura da CPU em ±2 °C do valor de referência e atualiza a cada 5 s.
4. Clicar “Remover auxiliar”; confirmar que o serviço sumiu, a pasta do auxiliar sumiu, o PawnIO permaneceu e a UI voltou para “Ativar leitura da CPU”.
Se o UAC não for autorizado, registrar como pendência e manter os testes sintéticos; não simular sucesso.

- [ ] **Step 6: Commit**

```bash
git add crates/app/src/setup_cpu.rs crates/app/src/main.rs crates/app/src/backend.rs crates/app/src/state.rs crates/app/src/lib.rs crates/core/src/ui_ipc.rs docs/UNINSTALL.md
git commit -m "feat(cpu): add elevated helper install and removal flow"
```

---

### Task 14: Empacotamento, documentação e validação final

**Files:**
- Create: `README.md`, `THIRD-PARTY-NOTICES.md`, `LICENSE`, `docs/PRIVACY.md`, `docs/ARCHITECTURE.md`, `docs/TESTING.md`, `docs/PERF.md` (resultados reais)
- Create: `scripts/build.ps1`, `scripts/package.ps1`, `scripts/smoke.ps1`
- Modify: `scripts/measure-perf.ps1`, `scripts/inspect-taskbar.ps1` se necessário

**Interfaces:**
- Consome: tudo das tarefas anteriores.
- Produz: `dist/monitor-de-barra-v0.1.0-win-x64.zip` com:
  - `monitor-de-barra.exe` (release, Win32 nativo)
  - `monitor-de-barra-ui.exe` (release, GPUI)
  - `monitor-cputemp.exe` (release)
  - `pawnio\AMDFamily17.bin`, `pawnio\IntelMSR.bin`, `pawnio\COPYING`, `pawnio\NOTICE.md`
  - `README.md`, `LICENSE`, `THIRD-PARTY-NOTICES.md`
  - scripts de smoke/remoção manual, se útil
- `scripts/build.ps1`: verifica `fxc.exe` no `PATH` ou em `GPUI_FXC_PATH` (falha com instrução se ausente), roda `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo build --release --workspace`; o pacote oficial é o zip.
- `scripts/smoke.ps1` automatiza o que for seguro: usa `MONITOR_DE_BARRA_FAKE=1` e pasta de config temporária; inicia o principal com `--hidden`; confere strip via `inspect-taskbar.ps1`; confere `ui_processes_idle = 0`; abre o painel pela segunda instância; espera `monitor-de-barra-ui.exe` com janela; fecha via `CloseMainWindow`; confere UI ausente em até 3 s e core de volta ao patamar; encerra o principal e confere que não sobra UI; nunca instala driver/serviço, nunca altera o registro real, nunca reinicia o Explorer.

- [ ] **Step 1: Documentação**

`README.md`: o que faz, screenshots reais da faixa e do painel, requisitos (Windows 10 22H2/11 x64 com Direct3D 11; sem WebView2), como usar o zip (os três executáveis ficam juntos), primeira execução, consentimento de localização, auxiliar de CPU e PawnIO, privacidade, limitações conhecidas (Intel GPU não suportada, Win10 não confirmado, barra vertical/monitores secundários fora da v1), build release exige `fxc.exe`/Windows SDK, licença.

`docs/PRIVACY.md`: dados locais, chamadas de rede e o que cada uma vê (IP, coordenadas arredondadas), retenção (cache local), como limpar localização/cache/logs, atribuições Open-Meteo/GeoNames/ipdata, ausência de telemetria. `THIRD-PARTY-NOTICES.md`: PawnIO modules (LGPL-2.1-or-later, origem e hash), GPUI e gpui_platform (Apache-2.0), trecho adaptado de `input.rs` do GPUI (Apache-2.0), `windows`, `serde`, `nvml-wrapper`, `windows-service`, `async-channel`, Open-Meteo CC BY 4.0, ipdata attribution, eventuais trechos MIT do GeodeForge. `LICENSE`: MIT para o código próprio.

- [ ] **Step 2: Scripts de build e pacote**

Implementar e rodar `powershell -ExecutionPolicy Bypass -File scripts/build.ps1` → todos os testes passam, release compila os três executáveis. Rodar `scripts/package.ps1` → zip gerado; listar conteúdo e conferir os arquivos obrigatórios, inclusive os três executáveis lado a lado.

- [ ] **Step 3: Smoke e desempenho finais**

Rodar `scripts/smoke.ps1` e `scripts/measure-perf.ps1` no build release; registrar números reais em `docs/PERF.md` (principal em repouso antes/depois do painel, painel aberto, pico, tempo de abertura p95, CPU ocioso do painel, taxa de atualização, tempo de saída do painel, contagem de processos `monitor-de-barra-ui.exe`). Conferir que as metas da seção 9 do design foram cumpridas ou registrar desvios com evidência.

- [ ] **Step 4: Validação manual final**

Checklist:
- faixa no PC atual com GPU/CPU/clima reais (CPU só se UAC autorizado); conferir queda para bandeja após 3 s sem vão e volta automática após 3 snapshots válidos em ≥10 s (simular com config/janela ocupando o vão); `TrayOnly` não volta sozinho;
- painel GPUI: barra de título própria (arrastar, fechar; sem botão minimizar; Win+D fecha o painel e encerra o processo), redimensionar, rolagem em 520×560, campo de busca com acentos/colagem/IME, três abas, atalhos, foco visível;
- abrir/fechar painel 20 vezes com PID novo a cada vez, matar o principal com o painel aberto, segunda instância, autostart ligado/desligado;
- tema claro/escuro/sistema do painel (inclusive barra de título) e tema da barra; DPI 150% se puder ser autorizado;
- offline simulado (desligar rede só com autorização) e localização manual;
- troca para ícones numéricos e ícone único; reinstalar sobre instalação existente;
- Narrador em uma passagem por aba;
- revisar capturas finais contra o design: sem corte, sem sobreposição, sem aparência técnica.

Itens que dependerem de autorização ou de ambiente ausente (reiniciar Explorer, UAC, Win10, barra vertical, 150% DPI, GPU não NVIDIA/AMD) ficam listados em `docs/TESTING.md` como pendências explícitas, não como aprovados.

- [ ] **Step 5: Commit final**

```bash
git add README.md THIRD-PARTY-NOTICES.md LICENSE docs scripts
git commit -m "docs: add packaging, privacy notes and release validation"
```

---

## Verificação final do plano

Evidências registradas em `docs/TESTING.md` (build, testes, smoke 20/20, zip com
`licenses/` e hash SHA-256, orçamentos finais em `docs/PERF.md`); validação concluída em
28/12/2026 na v0.1.0.

- [x] `cargo test --workspace` passa.
- [x] `cargo clippy --workspace --all-targets -- -D warnings` passa.
- [x] `scripts/build.ps1` e `scripts/package.ps1` geram o zip com os três executáveis, módulos PawnIO e licenças.
- [x] `scripts/smoke.ps1` confirma faixa filha de `Shell_TrayWnd`, zero `monitor-de-barra-ui.exe` em repouso, painel abre/fecha sem vazar processo e nenhum órfão após matar o principal.
- [x] `docs/PERF.md` contém números reais dentro das metas ou desvios justificados.
- [x] `docs/TESTING.md` lista o que foi verificado e o que ficou pendente de autorização ou ambiente.
- [x] Nenhuma chamada de rede fora da allowlist; nenhum log com IP ou coordenadas; nenhum código GPL do BatteryHub.
- [x] `cargo tree -p monitor-de-barra-ui | Select-String "gpui"` mostra `gpui 0.3.0` e `gpui_platform 0.3.0` oficiais, sem `gpui-pre`.
