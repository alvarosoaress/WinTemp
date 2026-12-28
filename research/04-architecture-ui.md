# 04 — Arquitetura desktop e UI/UX (Rust, Windows 10/11)

Pesquisa em 27/12/2026. Escopo: UI, arquitetura, contratos, testes e UX. Sem código de produção.
Convenções: **[F]** fonte primária ou medição publicada; **[E]** inferência/estimativa; **n/d** sem dado público; fontes `[S#]` na seção 8.

**Resumo.** Tauri 2.13.x com zero janelas no boot e destruição ao fechar: 1,5–5 MB privados e um processo em repouso; 95–130 MB enquanto o painel está aberto. Se o teto com o painel aberto for ~70 MB, usar Slint 1.19.1.

## 1. Frameworks para UI desktop em Rust no Windows

| Opção (12/2026) | Licença e runtime | Binário | Memória: sem janela / com janela | Bandeja, janela, tema, efeitos, acessibilidade | Esforço / visual |
|---|---|---|---|---|---|
| **Tauri 2.13.1** [F] | MIT/Apache; WebView2 (Win11 incluso; Win10 via SO/bootstrapper de ~2 MB) [S4] | exe 3–8,4 MB; instalador 1–7 MB [F] | 1,5–5 MB privados sem janela [F]; 95–130 MB aberta; 150–300 MB em apps maiores [E] | Tray nativo; janela sob demanda e destruída; tema do sistema; Mica Win11/Acrylic Win10–11; HTML/UIA [F][S2][S3] | Médio (Rust+web); visual muito alto [E] |
| **Slint 1.19.1** [F][S9] | GPLv3, Royalty-free 2.0 com atribuição ou comercial [S10]; sem runtime | 9,8 MB (probe 1.16) [F][S8] | 5–15 MB sem janela [E]; 33–61 MB em probe de 2 janelas, 1 processo [F][S8] | Tray nativo desde 1.17, inclusive só-tray [S11]; `MainWindow` sob demanda; Fluent padrão [S12]; Mica via DWM manual; AccessKit padrão [S9] | Médio; Fluent alto, menos livre que CSS [E] |
| **egui/eframe 0.38.1** [F][S13] | MIT/Apache; sem runtime | 14,2 MB (WGPU) [F][S8] | 5–15 MB sem janela [E]; 185–189 MB em 2 viewports WGPU, VRAM 282 MB [F][S8] | Tray de terceiros; visual manual; sem Mica; AccessKit padrão; não busca aparência nativa [S14] | Baixo/médio; visual de ferramenta [E] |
| **Iced 0.14.0** [F][S15] | MIT; sem runtime | n/d | 5–15 MB sem janela [E]; 133–152 MB em probe [F][S8] | Sem tray embutido; sem acessibilidade no 0.14 [S16]; tema manual; Mica não embutido | Médio; visual autoral alto [E] |
| **Dioxus Desktop 0.7.12** [F][S17] | MIT/Apache; WebView2 | 5,0 MB (probe 0.7.10) [F][S8] | 2–15 MB sem janela [E]; 97–123 MB em probe [F][S8] | Tray embutido; CSS; a11y via WebView2. Native/Blitz alpha: 190 MB [F][S8] | Médio; visual alto [E] |
| **GPUI 0.3.0** [F][S18] | Apache-2.0; sem runtime | 22,8 MB (gpui-ce) [F][S8] | 19–24 MB em forks `gpui-kit`/`gpui-ce` [F][S8]; oficial n/d | Sem tray embutido; AccessKit em exemplo; pré-1.0, API instável [S18] | Alto; visual alto (Zed) [E] |
| **Freya 0.5** [F][S19] | MIT; sem runtime (Skia) | n/d | n/d; 50–150 MB [E] | Tray via feature; transparência; AccessKit por elemento [E]; Mica via DWM; 0.6 alpha [S19] | Médio; visual autoral alto [E] |
| **WinUI 3 via `windows-reactor` 0.101** [F][S20] | Bindings MIT/Apache; Windows App Runtime 2.6.4; self-contained [S20] | n/d; self-contained com dezenas de MB [E] | 5–20 MB sem janela; 40–100 MB aberta [E] | WinUI/Fluent/Mica Win11/UIA nativos; tray via `Shell_NotifyIcon`; janela sob demanda | Médio/alto; visual máximo; biblioteca em **preview** |
| **Win32 nativo** (`windows-rs` + Direct2D/DirectWrite) [F][S21] | MIT/Apache; sem runtime | 2–5 MB [E] | 2–8 MB sem janela; 15–45 MB aberta [E] | Tray nativo; DWM para tema/Mica; UIA manual | Alto; visual máximo com muito trabalho |

**Outros.** `windows-ui` (preview no `windows-rs`) desenha controles Direct2D, exige Win10 1703+, expõe UIA e tem harness sem janela [S21], sem medição pública. Makepad 1.0: 125/134 MB; FerroUI 0.4 preview: 46/54 MB [F][S8].

**Benchmark [S8].** 29/10/2026, Win11, Ryzen 9 7945HX, duas janelas (700×480 e 1200×760), 400 atualizações em 8 s, Private Working Set da árvore; Tauri 2.12.5, Slint 1.16.1, egui 0.37 WGPU, Iced 0.14, Dioxus 0.7.10, forks GPUI. Valores absolutos não transferem ao painel 480×600; a ordem de grandeza, sim. Tauri sem janela vem de dois projetos independentes [S6][S7].

**Licenças e SO.** Slint Royalty-free exige atribuição; senão, comercial [S10]. Mica é Win11 22000+, com fallback sólido; Acrylic é para superfícies transitórias [S23]. O WebView2 já vem na maioria do Win10 [S5] e recebe atualizações no Win10 22H2 até pelo menos outubro de 2028 [S4].

## 2. Recomendação principal

**Tauri 2.13.x** (série 2; a 3 está em alpha) [S1], com quatro regras: `app.windows` vazio; abrir o painel cria a janela em comando assíncrono/thread separada e fechar a destrói [S2][S3][S7]; estado de negócio só no backend; nunca usar `hide()` em segundo plano, pois WebView2 escondido continua vivo [S6][S7].

**Por quê.** "Extremamente leve" pesa no estado em que o app passa 99% do tempo: sem janela, 1,5–4,6 MB privados e um processo, voltando a esse patamar em até 3 s após fechar; o host retém ~13 MB de working set após a primeira janela [F][S6][S7]. O painel abre em 0,29–0,35 s e ocupa 93–101 MB na página mínima [F][S7]. Em troca, o time ganha o caminho mais curto para Fluent, Mica no Win11, fallback no Win10, HTML acessível e tray maduro.

**Teto e troca [E].** Repouso ≤ 8 MB privados antes do 1º painel e ≤ 25 MB de working set depois; pico aberto ≤ 130 MB; abrir ≤ 600 ms p95; ócio ≤ 0,1% CPU. Se o spike furar esses limites ou o requisito for ≤ 70 MB com painel aberto, usar **Slint 1.19.1**: um processo, 33–61 MB no probe, só-tray, Fluent e AccessKit [S8][S9][S11], ao custo de licença com atribuição/comercial, Mica manual e ecossistema menor.

**Comparações.** *vs egui:* 185–189 MB no probe WGPU, tray de terceiros, sem aparência nativa e APIs em mudança [S8][S14]; não recomendo para público comum. *vs Win32:* tende a 2–4× menos memória aberta e dispensa runtime, mas exige controles Fluent, foco, IME e UIA manuais [E]; só com time forte. *vs WinUI 3:* Fluent, Mica e UIA nativos, mas em Rust depende do `windows-reactor` em preview e do Windows App Runtime [S20]; deixar para depois do MVP. *vs Slint:* Slint ganha em memória aberta e simplicidade; Tauri ganha em liberdade visual, shell maduro e gente de frontend.

## 3. Arquitetura de processo e módulos

**Ciclo de vida.** Um processo do app; o WebView2 gera filhos enquanto a janela existe. Boot: instância única → logs → config → tray/barra → scheduler, sem janela; `--hidden` nunca abre janela. `ui_aberta` tem dono único e flag single-flight; janela existente só recebe foco. Criar janela em comando síncrono trava no Windows; usar async/thread [S3][S7]. Fechar destrói a janela e o host volta à base [S6][S7]. Tray criado uma vez: esquerdo abre o painel, direito abre o menu. Instância única: mutex `Local\` com id do usuário; a 2ª instância sinaliza a 1ª e sai; com `--hidden`, sai em silêncio (plugin oficial em Tauri [S3]).

| Iniciar com Windows | Admin / packaging | Prós | Contras | Uso |
|---|---|---|---|---|
| **HKCU\...\Run** | Sem admin; sem packaging | Simples, por usuário, visível em Configurações/Gerenciador de Tarefas | Limite de 260 caracteres; ordem indeterminada; pode atrasar; quebra se mover; `StartupApproved` diverge da config | **Padrão** para exe clássico/portátil |
| **Task Scheduler** | Tarefa de logon do usuário atual, em geral sem admin | Atraso, repetição, política de falha | Mais peças, política corporativa, limpeza e diagnóstico pior | Só se atraso configurável for requisito |
| **StartupTask** | Exige MSIX/esparso e extensão `windows.startup` | Controle pelo usuário em Configurações; API informa estado | Não serve para exe solto | Se o app for empacotado |

Fontes: Run/RunOnce e atraso [S24]; StartupTask só empacotado [S26]; logon task roda no contexto do usuário [S25]. Gravar `"C:\...\app.exe" --hidden`, ler o estado efetivo do SO e remover no desinstalador; o plugin de autostart cobre o Run [S3].

**Configuração.** JSON UTF-8 com `schema_version` em `%LOCALAPPDATA%\<App>\config.json`; cache do último clima em arquivo separado. Campos: indicadores/ordem, intervalos, unidade, tema, localização, autostart, janela, log; validar faixas. Escrita atômica: `config.json.tmp` + `sync_all` + rename com substituição (`MoveFileExW`; `std::fs::rename` usa essa via) [S27][S28]; manter `.bak`. Migrações sequenciais com backup; versão futura abre em somente leitura, sem sobrescrever. Em corrupção: tentar `.bak`; se falhar, renomear para `config.corrupt-<timestamp>.json`, usar defaults e avisar sem bloquear, sem apagar nada.

**Agendamento e energia.** Em Tauri, reutilizar tokio; em Slint/Win32, uma thread com `Condvar`/canal e `Instant` basta [E]. Jobs: CPU/GPU a cada 2 s (1/2/5/10 s), clima a cada 30 min (10/15/30/60 min). `próximo = último_início + intervalo`; sem sobreposição; tick atrasado é pulado. Backoff só em falha: sensores 5 s→15 s→60 s→120 s; clima 1→2→5→15→30 min com jitter ±20%, respeitando `Retry-After`; sucesso zera. Geração/token cancela só jobs afetados. Em `PBT_APMSUSPEND`, pausar; ao retomar (`PBT_APMRESUMEAUTOMATIC`/`PBT_APMRESUMESUSPEND`), descartar atrasos, esperar ~2 s e fazer um refresh único [S29]. Coalescer: barra ≤ 1 Hz; UI ~100–250 ms. Threads: scheduler, rede/clima, plataforma/UI; sensores em worker com timeout.

**Barra, eventos, erros, logs, update.** A barra mantém slots, fontes e buffers. `sync_layout` só muda com ordem/visibilidade; `apply` faz diff do texto formatado e redesenha apenas slots alterados; valor igual não gera repaint. Em `TaskbarCreated`, recria o registro uma vez, espera a barra ficar pronta com retry curto e reaplica o snapshot; em DPI, recria só recursos de escala [S30]. `platform::system` escuta energia, tema, DPI, `TaskbarCreated` e sessão; em Tauri, por notificação de energia ou janela message-only, sem WebView. Erros são por fonte: sensor não derruba clima; falha ao salvar mantém a config anterior. Panic hook registra e libera tray/barra; após 3 falhas, degradar para tray com tooltip. Logs: `tracing` + `tracing-appender` com rotação diária [S31]; retenção de 7 dias e teto de 10 MB; sem coordenadas, cidade, IP, serial ou config. Update: manual na v1; se houver, `tauri-plugin-updater` com HTTPS, assinatura e confirmação [S3].

## 4. Contratos de módulos e fluxo de dados

- **`app`:** composição, ciclo de vida, `AppState` (fonte única) e comandos; não desenha nem acessa rede.
- **`config`:** `ConfigStore.load/current/apply/save`; valida, migra, grava atomicamente e informa origem (normal, backup, defaults).
- **`domain`:** tipos e regras puras. `IndicatorId` (Cpu/Gpu/Weather); `Reading { estado, valor_celsius?, observado_em?, motivo? }`; `IndicatorView { id, texto, estado, rotulo_acessivel }`; tema, unidade e ordem. WMO [S22] → condição/ícone/rótulo; desconhecido vira "Tempo indeterminado"; °C/°F sem inventar valor.
- **`sensors`:** `SensorProvider.id/amostrar() -> Result<Reading, SensorError>`; `Indisponivel` (hardware ausente) difere de `Erro` (falha temporária).
- **`weather`:** `WeatherProvider.atual(local, unidade) -> Result<WeatherNow, WeatherError>`; `WeatherNow { temp_c, wmo, observado_em, validade }`; erros offline, timeout, limite, resposta inválida.
- **`geolocation`:** `LocationResolver.resolver_automatico()/buscar(texto)/definir_manual(lugar)`; erros permissão, indisponível, timeout, não encontrado; coordenadas nunca em log.
- **`scheduler`:** `agendar/cancelar/disparar_agora/pausar_tudo/retomar_tudo/reconfigurar`; `JobSpec` com intervalo, timeout, backoff e geração; emite `JobDue`.
- **`platform::taskbar`:** `instalar/sincronizar_layout/aplicar/definir_visivel/reparar/encerrar`; eventos `SuperficiePronta/Perdida/SlotAtivado`; thread de plataforma; `aplicar` idempotente com diff; UIA quando possível [E].
- **`platform::tray`:** `instalar/atualizar_estado/encerrar`; emite `AbrirPainel/AlternarIndicadores/AtualizarTudo/Sair`.
- **`platform::startup`:** `estado()` efetivo e `definir(bool)`; detecta desativação do SO e caminho inválido.
- **`platform::system`:** instância única, energia, tema, DPI, `TaskbarCreated`, sessão; emite `SystemEvent`.
- **`ipc`:** consultas `snapshot`, `buscar_locais`; comandos `atualizar_config`, `atualizar_agora`, `usar_minha_localizacao`, `definir_local`, `abrir_logs`, `sair`; eventos `snapshot_mudou` (coalescido), `aviso`, `resultado_busca`; valida faixas e permissões.
- **`ui`:** cria/destrói a janela, renderiza view models e mantém só estado efêmero (seção, busca, foco). **`logging`:** rotação, redaction e pasta local.

**Fluxo.** Scheduler vence CPU → `SensorProvider` → `Reading` em °C → `AppState` deriva `IndicatorView` por layout/unidade → `platform::taskbar` aplica só o diff. Clima: job vence → localização (cache ou provedor) → `WeatherProvider` → `domain` mapeia WMO e formata → `AppState` → barra. A UI aberta recebe `snapshot_mudou`; um toggle de ordem chama `atualizar_config` → `ConfigStore` valida e persiste → `app` aplica, reagenda jobs afetados e chama `sincronizar_layout`; se persistir falhar, nada muda e a UI recebe erro.

## 5. Estratégia de testes

**Unitários.** Mapeamento WMO completo (0–99, incluindo 56/57, 66/67, 77, 85/86, 96/99 e fallback); formatação °C/°F, negativos, zero, arredondamento, "—"; config round-trip, defaults, migração, versão futura, `.bak`, JSON truncado; backoff com relógio virtual e limites de jitter; permutação de ordem; supressão de repaint com texto igual; geração/cancelamento de jobs.

**Integração e contrato.** HTTP mockado, sem rede real: clima OK, 429 com `Retry-After`, 500, timeout, JSON inválido, WMO desconhecido; geocoding com zero/um/vários resultados; localização negada. Sensores falsos cobrindo `Ok`, `Indisponivel`, `Erro` e lentidão. Adaptador de barra gravador: `instalar` uma vez, `sync_layout` só em mudança de layout, `aplicar` só com diff, replay completo após `TaskbarCreated`, um rebuild após DPI, limpeza no fim. A mesma suíte roda contra o adaptador real em modo de teste.

**Barra com segurança.** Sem injetar em `explorer.exe`, hook global ou substituir a barra do sistema. Usar executável de teste com janela própria e IDs únicos, em VM descartável ou perfil de teste; limpar ícones mesmo em panic; validar por captura de tela e UIA quando houver. Reiniciar o Explorer só em VM, pelo Gerenciador de Tarefas; `taskkill /f /im explorer.exe` fecha janelas do Explorer e não deve rodar na máquina de trabalho.

**Matriz manual e aceite.** Windows 10 22H2 e Windows 11 atual; VM sem GPU dedicada; Win10 sem WebView2; offline; localização negada e manual; DPI 100/150/200% e misto; tema claro/escuro, alto contraste, transparência desligada, economia de bateria; Explorer reiniciado; suspender/retomar, bloquear, RDP; autostart nos dois lados; 2ª instância com/sem `--hidden`; 20 ciclos; 24 h em repouso; upgrade e config corrompida. Orçamentos da seção 2, medindo a árvore inteira como em [S8].

## 6. Proposta de UI/UX

**Direção.** Painel "Temperatura", 480×600 DIP, mínimo 380×320, máximo 640×760; altura inicial ≤ área útil − 48 DIP (a 200% em 1366×768, encolhe e rola). Título nativo (Snap, acessibilidade). Mica só no Win11; sólido `#F3F3F3`/`#202020` no Win10 ou sem transparência. Segoe UI Variable com fallback Segoe UI; corpo 14, título 20, raio 8, grade de 4; um acento do sistema; sem gráficos ou aparência técnica. Navegação lateral: **Indicadores**, **Clima**, **Preferências**; "Sobre" e "Abrir logs" no rodapé.

```
┌──────────────────────────────────────────────┐
│  Temperatura                      —  □  ×    │
├───────────────┬──────────────────────────────┤
│ Indicadores   │ Indicadores na barra         │
│ Clima         │ [✓] CPU     62 °C   ↑  ↓     │
│ Preferências  │ [✓] GPU     —       ↑  ↓     │
│               │ [✓] Clima   24 °C   ↑  ↓     │
│               │ Atualizar CPU e GPU: [2 s ▾] │
│               │ Unidade: (•) °C  ( ) °F      │
│               │ Salvo automaticamente        │
└───────────────┴──────────────────────────────┘
```

- **Indicadores:** caixa de seleção, valor, estado e botões ↑/↓ (arrastar é opcional, nunca a única forma); intervalo dos sensores e unidade; alterações aplicam na hora.
- **Clima:** "Usar minha localização" ou busca "Cidade ou CEP" com resultados; modo manual mostra "Usando São Paulo, SP" e "Alterar"; intervalo e "Atualizar agora".
- **Preferências:** Tema (Claro/Escuro/Sistema); "Iniciar com o Windows" ("Abre em segundo plano, sem janela"); "Abrir pasta de logs"; "Sobre" com versão e créditos; update se existir.

Na primeira execução interativa, abrir Indicadores uma vez; autostart e execuções seguintes nunca abrem janela. Sem sensores, mostrar "Nenhum indicador disponível neste PC" e sugerir o clima.

| Situação | Na barra | No painel |
|---|---|---|
| Carregando | `—` ou "…" | Esqueleto e "Carregando...", sem número falso |
| Sem sensor | `—`; slot oculto se o usuário preferir | "Indisponível neste PC", sem vermelho |
| Erro temporário | último valor desatualizado ou `—` | "Não foi possível ler agora. Tentando de novo em 15 s." + "Tentar agora" |
| Offline com cache | valor + marca de desatualizado | "Sem conexão. Última leitura às 14:20." |
| Offline sem cache | `—` | "Sem conexão. O clima volta quando a internet voltar." |
| Localização negada | inalterado | "Não foi possível usar sua localização. Escolha uma cidade." |
| Local manual | valor normal | "Usando São Paulo, SP" + "Alterar" |

**Tom de voz.** Dizer o que aconteceu e o que fazer; sem "timeout", "HTTP 429", "WMI" ou códigos na tela principal. Estados nunca dependem só de cor. WMO desconhecido vira "Tempo indeterminado", não condição inventada.

**Acessibilidade e atalhos.** HTML semântico (ou AccessKit no Slint), nomes acessíveis, foco visível, tabulação lógica, alvos ≥ 32×32 DIP, contraste ≥ 4,5:1, alto contraste e movimento reduzido. Não anunciar temperatura a cada 2 s; `aria-live` só em transições de estado. Atalhos: `Ctrl+1/2/3`, `Esc` (fecha o painel), `F5`, `Alt+←/→`; sem atalho global na v1. Tray: menu curto da seção 3; duplo clique abre o painel.

## 7. Riscos e mitigações

| Risco | Mitigação |
|---|---|
| Tauri virar ~100 MB em repouso por janela escondida | Zero janelas, destruir ao fechar, teste de contagem de processos/WebView2 no CI; fallback Slint |
| WebView2 ausente/desatualizado no Win10 | Detectar no instalador, bootstrapper online, mensagem clara e teste em VM sem runtime |
| Visual "quase Fluent" ou técnico demais, ou sem Mica no Win10 | Tokens Fluent, fonte do sistema, título nativo, Mica só Win11 com fallback sólido testado, sem gráficos; revisão com usuários leigos |
| Barra frágil (Explorer, DPI, tela cheia, shell de terceiros) | Contrato `taskbar`, `TaskbarCreated`, replay de snapshot, fallback para tray; matriz em VM |
| Acessibilidade incompleta | Controles padrão, UIA/Narrator, teclado, zoom 200%; barra expõe valor via UIA quando possível |
| Autostart divergente do configurado | Ler estado efetivo do SO, caminho entre aspas, remover no desinstalador, `--hidden` silencioso |
| Config corrompida ou queda de energia | Escrita atômica, `.bak`, quarentena, schema versionado, testes de falha |
| Clima lento, offline ou com limite de API | Worker separado, cache com horário, backoff+jitter, `Retry-After`; conferir licença do provedor |
| APIs em preview (WinUI Reactor, `windows-ui`) | Fora da v1; isolar atrás de interface se houver aposta futura |
| Superfície do WebView e distribuição sem certificado | Capabilities mínimas, CSP, sem conteúdo remoto, IPC validado, sem telemetria; certificado de código antes de distribuir |

## 8. Fontes (acesso em 27/12/2026)

**Tauri** — https://github.com/tauri-apps/tauri ; https://github.com/tauri-apps/tauri/releases ; https://crates.io/crates/tauri ; https://tauri.app/release/core . Configuração: https://v2.tauri.app/reference/config/ . Tray/janela/plugins: https://v2.tauri.app/learn/system-tray/ ; https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html ; https://v2.tauri.app/plugin/single-instance/ ; https://v2.tauri.app/plugin/autostart/ ; https://v2.tauri.app/plugin/updater/ . [S1][S2][S3]

**Microsoft** — [S4] https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution ; https://learn.microsoft.com/en-us/microsoft-edge/webview2/ ; https://learn.microsoft.com/en-us/deployedge/microsoft-edge-support-lifecycle ; https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/performance ; [S5] https://blogs.windows.com/msedgedev/2022/06/27/delivering-the-microsoft-edge-webview2-runtime-to-windows-10-consumers ; https://blogs.windows.com/msedgedev/2022/12/14/delivering-microsoft-edge-webview2-runtime-to-managed-windows-10-devices . [S23] https://learn.microsoft.com/en-us/windows/apps/design/style/mica ; https://learn.microsoft.com/en-us/windows/apps/design/style/acrylic ; https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/materials . [S20] https://learn.microsoft.com/en-us/windows/apps/winui/winui3/ ; https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/ ; https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/deploy-unpackaged-apps ; https://crates.io/crates/windows-reactor ; https://devblogs.microsoft.com/ifdef-windows/microsoft-ui-reactor-a-c-first-way-to-build-winui-apps ; https://github.com/microsoft/windows-rs/issues/4867 . [S21] https://github.com/microsoft/windows-rs ; https://github.com/microsoft/windows-rs/blob/master/crates/libs/ui/readme.md . [S24] https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys ; https://learn.microsoft.com/en-us/windows/win32/w8cookbook/startup-apps ; https://support.microsoft.com/windows/configure-startup-applications-in-windows-115a420a-0bff-4a6f-90e0-1934c844e473 . [S25] https://learn.microsoft.com/en-us/windows/win32/taskschd/task-scheduler-start-page ; https://learn.microsoft.com/en-us/windows/win32/taskschd/starting-an-executable-when-a-user-logs-on ; https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/schtasks-create . [S26] https://learn.microsoft.com/en-us/uwp/api/windows.applicationmodel.startuptask . [S27] https://doc.rust-lang.org/std/fs/fn.rename.html . [S28] https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw . [S29] https://learn.microsoft.com/en-us/windows/win32/power/wm-powerbroadcast . [S30] https://learn.microsoft.com/en-us/windows/win32/shell/taskbar ; https://learn.microsoft.com/en-us/windows/win32/api/shellscalingapi/ne-shellscalingapi-process_dpi_awareness ; https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-settingchange . [S31] https://docs.rs/tracing-appender/latest/tracing_appender/rolling/index.html

**Medições de terceiros** — [S6][S8] https://github.com/kkRelation/rust-ui-benchmark-windows ; https://raw.githubusercontent.com/kkRelation/rust-ui-benchmark-windows/main/docs/assets/comparison/comparison-data.json ; https://lleg.dev/posts/electron-vs-tauri-empty-window-memory . [S7] https://tauri.ninja/recipe.php?id=menu-014 ; https://github.com/kalanadidulanga/project-mouse/blob/main/docs/M0-RESULTS.md

**Outros frameworks** — [S9] https://crates.io/crates/slint ; https://github.com/slint-ui/slint/blob/master/CHANGELOG.md ; [S10] https://github.com/slint-ui/slint/blob/master/LICENSE.md ; [S11] https://docs.slint.dev/latest/docs/slint/reference/window/systemtrayicon ; [S12] https://slint.dev/blog/default-native-style-change ; https://docs.slint.dev/latest/docs/slint/reference/std-widgets/style ; [S13] https://crates.io/crates/egui ; https://github.com/emilk/egui ; [S14] https://github.com/emilk/egui/blob/main/docs/accessibility.md ; [S15] https://crates.io/crates/iced ; https://github.com/iced-rs/iced/releases/tag/0.14.0 ; [S16] https://github.com/iced-rs/iced/issues/552 ; https://github.com/iced-rs/iced/issues/124 ; [S17] https://github.com/DioxusLabs/dioxus/releases ; https://crates.io/crates/dioxus ; https://docs.rs/dioxus-desktop/0.7.10/dioxus_desktop/trayicon/fn.init_tray_icon.html ; [S18] https://github.com/zed-industries/gpui ; https://crates.io/crates/gpui ; [S19] https://github.com/freya-rs/freya ; https://freyaui.dev/posts/0.5 ; https://docs.rs/freya/latest/freya/tray/index.html ; [S22] https://open-meteo.com/en/docs

S6–S8 são medições independentes; [E] indica estimativa ou recomendação. Licenças e versões mudam; revisar antes de fixar dependências.
