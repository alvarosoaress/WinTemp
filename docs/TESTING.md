# Testes e verificação — Monitor de Barra

## Tarefa 12 — Painel de configurações em GPUI

Ambiente: Windows 11 26H2 (build 26300), Rust 1.101.0, painel `monitor-de-barra-ui` com GPUI 0.3.0 oficial.

### Comandos e resultados

- `cargo test -p monitor-de-barra-ui` — 18 testes passaram em `theme` e `view_model` (mais 0 no binário e 0 doc-tests).
- `cargo build -p monitor-de-barra-ui` — PASS.
- `cargo build --release -p monitor-de-barra-ui` — PASS (fxc encontrado, sem erro).
- `cargo fmt --all -- --check` — PASS.
- `cargo clippy --workspace --all-targets -- -D warnings` — PASS.
- `cargo test --workspace` — PASS:
  - `monitor-core` lib: 94 passaram, 1 ignorado;
  - `monitor-core` `sensors_service`: 23 passaram;
  - `monitor-core` `winhttp_local`: 6 passaram;
  - `monitor-cputemp`: 15 passaram;
  - `monitor-de-barra` lib: 176 passaram;
  - `monitor-de-barra` `probe_live`: 1 ignorado; `taskbar_live`: 2 ignorados;
  - `monitor-de-barra-ui` lib: 18 passaram.

Testes unitários da UI (nomes do plano):

- `initial_tab_is_climate_on_first_run_unless_overridden`
- `arrow_and_ctrl_tab_changes_cycle_all_tabs`
- `search_requires_three_chars_and_debounces`
- `search_results_ignore_stale_request_id`
- `save_toast_only_on_new_saved_timestamp`
- `save_failure_sets_banner_until_next_snapshot`
- `pending_command_disables_only_its_control`
- `refresh_result_sets_cooldown_and_counts_down`
- `clear_and_remove_need_confirmation`
- `helper_state_maps_to_expected_copy_and_action`
- `preview_empty_when_all_hidden`
- `accent_contrast_is_at_least_4_5_for_light_and_dark`
- `high_contrast_uses_system_colors`
- `palette_tokens_match_design_hex_values`

Extras: `weather_status_uses_freshness_and_age`, `resolve_honors_theme_and_window_appearance`, `embeds_every_icon_as_svg`.

Falha inicial (RED) antes da implementação de `theme`: `cargo test -p monitor-de-barra-ui` falhou com `E0425`/`E0599` (funções e campos de `Palette`/`accent_for_theme` ausentes). Depois da implementação: 16/16 passaram; um teste de busca foi ajustado para checar a pendência depois da segunda busca e os 17 testes atuais passam (GREEN).

### Revisão visual com dados falsos

Execução: `MONITOR_DE_BARRA_FAKE=1 MONITOR_DE_BARRA_CONFIG_DIR=<pasta temporária> target/debug/monitor-de-barra.exe --hidden`, abrindo o painel pela segunda instância (`target/debug/monitor-de-barra.exe --tab painel`).

Capturas finais em `docs/screenshots/` (600×680 DIP, `PrintWindow` com fallback de região em `scripts/capture-window.ps1`; o ponteiro é movido para fora da janela antes da captura):

- `panel-light.png` — aba Painel, tema Claro, com foco visível na aba.
- `panel-dark.png` — aba Painel, tema Escuro.
- `climate.png` — aba Clima, tema Claro, localização manual em São Paulo com clima atual e “Limpar localização”.
- `system.png` — aba Sistema, tema Claro, Aparência/Inicialização/CPU/Posição dos indicadores.

Revisão visual:

- Layout em 600×680 e 520×560 DIP: sem corte horizontal; em 520×560 o corpo rola (`overflow_y_scroll`), “Atualizar agora” aparece inteiro ao rolar; a aba Sistema também rola até o rodapé.
- Sem sobreposição de texto; cartões de prévia, indicadores, atualização, clima e sistema usam os tokens de cor e tipografia da seção 6.1; sem roxo, gradientes, emojis como ícone, Mica ou cartão dentro de cartão.
- Tema Claro/Escuro/Sistema: clicar “Claro” ou pressionar seta em Aparência troca a janela inteira (barra de título, abas, cartões e rodapé) e mostra o toast “Salvo”.
- Barra de título: arrastar com o mouse moveu a janela (+120,+64 px no teste); duplo clique não maximizou (`IsZoomed=false`).
- Redimensionamento mínimo: pedido de 300×300 resultou em 522×561 de moldura DWM (520×560 DIP de conteúdo).

Estados e controles percorridos:

- Prévia e lista de indicadores na ordem configurada; alternar GPU/CPU/Clima atualiza a prévia e gera “Salvo”; setas ↑/↓ trocam a ordem, desabilitadas nas bordas (cinza, sem clique/foco).
- Intervalos de Sensores (2/5/10 s) e Clima (15/30/60 min) enviam `SetRefresh` e refletem o snapshot; setas esquerda/direita mudam a opção e o foco.
- “Atualizar agora” com localização: toast “Dados atualizados” e botão desabilitado com contagem regressiva (“Atualizar em 4:59” → “4:56”); F5 durante o descanso envia `RefreshNow { kind: None }`, atualiza os sensores e mostra “Sensores atualizados; clima em descanso” (o descanso do clima é preservado). Sem localização, o botão permanece habilitado e o toast é “Dados atualizados”.
- Foco que desaparece (botão desabilitado pela pendência ou troca de aba) volta à raiz via `on_focus_lost`; F5 e Ctrl+1/2/3 continuam funcionando depois de “Atualizar agora” entrar em descanso.
- Clima: “Detectar por IP” mostra o aviso e só então o botão “Detectar” (envia `UseIpLocation`); “Escolher cidade” mostra “Cidade” e o campo “Buscar cidade...”; busca falsa “sao” aguarda 500 ms e lista “São Paulo, São Paulo, BR”; setas/Enter selecionam; “Limpar localização” abre confirmação inline (“Limpar”/“Cancelar”) e limpa; links de atribuição com `Role::Link`.
- Sistema: Aparência Claro/Escuro/Sistema; switch “Iniciar com o Windows” com “Abre em segundo plano, sem janela.”; Temperatura da CPU com `NotInstalled`/`Active`/`Removing`/`Installing` etc. (copy e ações cobertas por teste; em fake o auxiliar aparece ativo, “Remover auxiliar” pede confirmação inline e “Tentar novamente”/“Ativar leitura da CPU” retornam `NotReady` inline em vermelho); Posição dos indicadores e fallback; rodapé com versão, Privacidade inline e “Abrir logs”; atribuições Open-Meteo/CC BY 4.0/GeoNames.

### Ciclo de vida, foco e minimização forçada

- Botão Fechar (canto superior direito): `monitor-de-barra-ui.exe` encerrou; processo principal permaneceu.
- `Esc`: mesmo efeito; processo principal permaneceu.
- Segunda instância com o painel aberto: continua apenas 1 `monitor-de-barra-ui.exe`; o evento `Focus` trouxe a janela existente para primeiro plano.
- Matar o processo principal: a UI recebeu desconexão do pipe, fechou a janela e saiu (nenhum processo órfão).
- `ShowWindow(SW_MINIMIZE)`: `IsIconic` ficou verdadeiro e a UI encerrou em até 1 s.
- `Win+D` (via `SendInput` com LWIN+D): neste Windows/GPUI a janela não recebe `WS_MINIMIZE` (`IsIconic=false`) porque `is_minimizable: false` remove `WS_MINIMIZEBOX`; o shell eleva a área de trabalho acima dela. O verificador de 1 s checa `IsIconic` primeiro e, se o primeiro plano for `Progman`/`WorkerW` e cobrir o centro da nossa janela (`WindowFromPoint`/`GetAncestor`), trata como minimização forçada. Resultado: UI encerrou em ~1,9 s; principal permaneceu. Clicar no desktop ao lado do painel não fecha (o centro da janela continua sendo o próprio painel).
- Primeira execução integrada (correção de revisão): `monitor-de-barra.exe` sem argumentos e sem localização abriu direto na aba Clima; com `config.json` já contendo localização manual, a abertura padrão seguinte abriu na aba Painel. `--tab` explícito continua vencendo (teste de linha de comando do painel + `PanelTab::resolve_initial`).
- Link do PawnIO (correção de revisão): o coordenador inclui `Instalar PawnIO` (`https://pawnio.eu/`) em `attribution_links` apenas para `DriverMissing`/`Error`/`Cancelled`; a UI só o exibe no cartão da CPU quando o estado é aplicável e o link vem do snapshot (testes em `state` e `view_model`), e o filtra dos blocos gerais de atribuição.

### Teclado e acessibilidade

Navegação só com teclado (repetida em dados falsos e reais):

- Tab/Shift+Tab percorrem abas → controles da aba ativa na ordem visual, com anel de foco de 2 DIP na cor de destaque ajustada (contraste ≥ 4,5:1 também sobre o fundo); controles desabilitados ficam fora da ordem de tabulação.
- Setas esquerda/direita nas abas trocam a aba e movem o foco; Enter/Espaço ativam abas, botões, switches e opções; Ctrl+1/2/3 trocam de aba; F5 chama `RefreshNow { kind: None }`; Esc fecha; Enter no campo de busca confirma a cidade selecionada.
- TextInput: digitação, acentos, colagem (Ctrl+V com “São Paulo”), Ctrl+A, Ctrl+C (clipboard conferido), Ctrl+X, Ctrl+V, Home/End/Delete/Backspace. IME/acentos usam `EntityInputHandler` (UTF-16, seleção marcada, `replace_and_mark_text_in_range`).

Narrador / AccessKit:

- `Narrator.exe` foi iniciado e ficou em execução durante a inspeção (o áudio não é capturável nesta sessão automatizada; o processo foi encerrado com Win+Ctrl+Enter no fim). Para evidência objetiva, a árvore UIA exposta pelo AccessKit foi inspecionada com `UIAutomationClient` (`AutomationElement.FromHandle`) aba por aba.
- Árvore observada:
  - Janela `ControlType.Window`, nome “Monitor de Barra”; botão “Fechar” com AutomationId `titlebar-close`.
  - `TabList` (“Seções”) com `TabItem` “Painel” (`tab-panel`), “Clima” (`tab-climate`), “Sistema” (`tab-system`), `Selected=True/False` acompanhando a aba ativa; conteúdo em `TabPanel` (`tab-content`) com o nome da aba.
  - Painel: grupo de prévia com leitura completa (“Prévia na barra de tarefas: GPU 45 °C; CPU 52 °C; Céu limpo · 28 °C.”), linhas como grupos (“GPU: 45 °C. Temperatura da GPU. Visível”), botões “Mover GPU para cima/baixo” (`move-gpu-up/down`…), switches “Mostrar GPU/CPU/Clima” (`switch-*`) com `Toggle=On/Off`, grupos “Intervalo dos sensores”/“Intervalo do clima” com `RadioButton` “2 s/5 s/10 s” e “15/30/60 min” (`sensors-*`, `weather-*`, `Selected=True/False` via SelectionItem), botão “Atualizar agora” (`refresh-now`).
  - Clima: grupo “Agora…” com condição/temperatura/horário, grupo “Localização” (`seg-location`) com opções “Detectar por IP”/“Escolher cidade” (`Selected`), grupo de consentimento IP com o texto do aviso, botão “Detectar cidade pelo IP” (`detect-ip`), campo `Edit` “Cidade” (`city-search-input`, `Value` acompanha o texto), resultados como botões “Escolher São Paulo, São Paulo, BR” com id estável por dados (`place-…-lat-long`), `Hyperlink` de atribuição com id por URL (`climate-link-…`).
  - Sistema: grupos “Aparência”, “Posição dos indicadores”, “Ícones de fallback”, grupo da CPU (“Temperatura da CPU: 52 °C. Auxiliar de CPU em execução.”), botões “Remover auxiliar”/“Ativar leitura da CPU”, switch “Iniciar com o Windows” (`Toggle=Off/On`), “Privacidade” (`privacy-toggle`), “Abrir logs” (`open-logs`) e links de atribuição.
  - Regiões vivas: o toast “Salvo” aparece como `StatusBar` de nome “Salvo” (`panel-toast`) uma vez por salvamento; o erro de CPU indisponível aparece como `Text`/`Role::Alert` (“O auxiliar de CPU estará disponível em breve”) sem duplicar em banner global; leituras periódicas não criam regiões vivas nem são reanunciadas.
- Observação: o GPUI 0.3.0 não expõe `aria-disabled`; controles desabilitados visualmente (setas nas bordas, botões durante pendência/descanso) não recebem clique/foco/teclado, mas a UIA os reporta com `enabled=True`. Registrado como limitação da pilha oficial.

### Dados reais

Execução: `MONITOR_DE_BARRA_CONFIG_DIR=<pasta temporária> target/debug/monitor-de-barra.exe --hidden` (sem `MONITOR_DE_BARRA_FAKE`) e abertura pela segunda instância.

- GPU real: 41 °C (D3DKMT) exibido na prévia e na linha GPU.
- CPU: `Sem leitura` / “Auxiliar não instalado” na linha; na aba Sistema, “O Windows não expõe a temperatura da CPU. O auxiliar usa o driver assinado PawnIO.” e “Ativar leitura da CPU”. O clique não abriu UAC e retornou `NotReady`, mostrado inline: “O auxiliar de CPU estará disponível em breve”.
- Clima real (Open-Meteo): busca manual “São Paulo” retornou 5 resultados; seta ↓↓ selecionou “São Paulo, Distrito de Coimbra, PT” e Enter mostrou “Agora em São Paulo, Distrito de Coimbra”, ícone de noite, “Céu limpo”, 5 °C, “Atualizado às 03:31” e toast “Salvo”. Configuração gravada em `config.json` com location `manual`; `weather-cache.json` criado.
- Consentimento de IP: antes de escolher “Detectar por IP” não houve chamada a `ipwho.is` (o clima permaneceu “Localização não definida”, sem cache de IP; o worker já testado em `unset_location_emits_needs_location_without_http`). Só após clicar em “Detectar por IP” e depois em “Detectar” o clima passou a “Agora em Belo Horizonte, Minas Gerais”, 23 °C, “Localização aproximada: Belo Horizonte, Minas Gerais”; `config.json` passou a `location.type = "ip"`.
- Início com o Windows (registro real): switch ligado gravou `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MonitorDeBarra = "C:\...\target\debug\monitor-de-barra.exe --autostart"` e o snapshot confirmou o switch ligado com “Salvo”; em seguida o switch foi desligado e tanto `Run\MonitorDeBarra` quanto `StartupApproved\Run\MonitorDeBarra` foram removidos (consultados com `reg query`).
- “Abrir logs” criou a pasta `logs`, o botão saiu da pendência sem banner de erro (comando `OpenLogs` respondido com `Ok`; o coordenador executa `explore` na pasta); “Privacidade” exibiu o texto inline.
- TextInput real: colagem de “São Paulo” com acentos, Ctrl+A/C/X/V, setas, Home/End/Delete/Backspace; “Nenhuma cidade encontrada.” apareceu para “ao paul”.

## Tarefa 13 — Ativação e remoção do auxiliar de CPU com UAC

Status: implementação e testes sintéticos concluídos. A validação manual com UAC, `winget`, SCM e `%ProgramFiles%` reais está pendente de autorização explícita do usuário e não foi executada nem simulada como sucesso.

### Comandos e resultados

- `cargo fmt --all -- --check` — PASS.
- `cargo clippy --workspace --all-targets -- -D warnings` — PASS.
- `cargo test --workspace` — PASS:
  - `monitor-core` lib: 94 passaram, 1 ignorado;
  - `monitor-core` `sensors_service`: 23 passaram; `winhttp_local`: 6 passaram;
  - `monitor-cputemp`: 16 passaram (1 novo);
  - `monitor-de-barra` lib: 200 passaram (16 de `setup_cpu`, 6 novos de backend, 3 de estado);
  - `monitor-de-barra` bin: 0; `probe_live`: 1 ignorado; `taskbar_live`: 2 ignorados;
  - `monitor-de-barra-ui` lib: 18 passaram; doc-tests: 0.
- `cargo build -p monitor-de-barra` — PASS.
- Verificação real do caminho não elevado: `target/debug/monitor-de-barra.exe --cpu-setup` e `--cpu-remove` com `MONITOR_DE_BARRA_CONFIG_DIR` temporário e sessão sem privilégio de administrador retornaram `6`, sem criar janela, bandeja, painel ou processo residual, e gravaram em `logs\setup.log` apenas `mode`, `stage=checking`, `error=not_admin` e `code=6` (nada tocou PawnIO, winget, SCM ou Program Files).

### TDD (RED/GREEN)

- RED 1: `crates/app/src/setup_cpu.rs` criado só com os testes de funções puras e `pub mod setup_cpu;` em `lib.rs`; `cargo test -p monitor-de-barra --lib setup_cpu` falhou na compilação com `E0425`/`E0433` (funções e tipos de `setup_cpu` ausentes), 67 erros.
- GREEN 1: implementação de `setup_cpu.rs`; 16/16 testes de `setup_cpu` passaram (uma expectativa de relógio virtual foi corrigida no teste).
- RED 2: testes novos de estado e backend adicionados antes da implementação; `cargo test -p monitor-de-barra --lib` falhou com `E0432` (`state::HelperAction`), `E0407` (`launch_helper_setup`/`sample_cpu_reading` fora de `BackendPorts`), `E0422`/`E0599`/`E0609` (`CpuReading`, `HelperFinished`, `pending_helper`, `ConfigChange::Helper` ausentes).
- GREEN 2: implementação em `state.rs`, `backend.rs`, `main.rs` e ajuste de módulos do `cputemp`; 200/200 testes da lib passaram.

### Cobertura sintética (sem UAC, winget, SCM ou Program Files)

- `setup_cpu` (16): `service_bin_path_uses_program_files_cpu_helper`, `required_files_lists_helper_and_three_pawnio_files`, `missing_required_files_detects_complete_and_incomplete_package_layout`, `resolve_source_file_falls_back_to_repo_helper_pawnio_in_dev_layout`, `copy_helper_files_copies_required_and_optional_notice`, `remove_helper_dir_only_deletes_folders_with_our_files`, `exit_code_to_status_maps_all_documented_codes`, `setup_error_maps_to_cli_exit_codes`, `setup_command_args_and_mode_parsing`, `setup_stage_labels_are_stable`, `winget_arguments_match_plan`, `find_winget_searches_path_then_local_appdata`, `wait_for_condition_uses_virtual_clock_until_timeout`, `reading_poll_accepts_ok_and_unsupported_and_times_out_on_publisher_errors`, `is_admin_returns_bool_without_panicking`, `setup_log_appends_stage_and_exit_lines_inside_config_dir`.
- `state` (3): `cpu_helper_commands_validate_to_helper_actions` (substitui o antigo `cpu_helper_commands_return_not_ready`), `plan_helper_request_handles_busy_noop_and_start`, `helper_status_from_reading_maps_ipc_results`.
- `backend` (6, com `MockPorts`): `activate_helper_marks_installing_launches_and_completes_after_finish` (inclui atualização de sensores durante `Installing` sem sobrescrever o estado e outro comando atendido durante o setup), `helper_exit_zero_maps_ipc_reading_to_status_and_keeps_ok`, `helper_exit_errors_publish_status_and_reply_internal_or_cancelled` (códigos 2, 3, 4, 5, 6, 11, 1223, -1, -2, 1), `remove_helper_marks_removing_and_sets_not_installed_on_code_10`, `helper_requests_are_busy_while_pending_and_noop_when_already_in_target_state`, `helper_finish_after_disconnect_updates_state_and_stale_events_are_ignored`.
- `monitor-cputemp` (1): `module_candidates_prefer_installed_pawnio_subfolder` (o serviço instalado em `cpu-helper` procura os módulos em `cpu-helper\pawnio`).

### Pendente de autorização do usuário (teste manual com UAC)

Nada abaixo foi executado; os testes automatizados usam portas falsas e não abrem UAC.

1. Clicar “Ativar leitura da CPU”; aceitar o UAC; confirmar instalação do PawnIO via winget e criação do serviço (`sc query MonitorDeBarraCpu`), com a UI passando por “Instalando…” até “Auxiliar de CPU em execução”.
2. Rodar `monitor-cputemp.exe --once` elevado e comparar a leitura com Windows/HWiNFO/BatteryHub.
3. Confirmar que a faixa mostra a temperatura da CPU em ±2 °C do valor de referência e atualiza a cada 5 s.
4. Testar o cancelamento do UAC (deve mostrar “A instalação foi cancelada.” e permitir “Tentar novamente”).
5. Clicar “Remover auxiliar”; confirmar que o serviço sumiu, a pasta `%ProgramFiles%\Monitor de Barra\cpu-helper` sumiu, o PawnIO permaneceu e a UI voltou para “Ativar leitura da CPU”.
6. Conferir `setup.log` e o log de Serviços do Windows após cada operação.

Passos de remoção manual e códigos de saída: `docs/UNINSTALL.md`.
