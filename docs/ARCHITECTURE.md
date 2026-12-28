# Arquitetura do Monitor de Barra

Documento da arquitetura implementada na v0.1.0 (workspace Rust 2024, quatro crates).
Para o desenho original e as decisões, veja `docs/superpowers/specs/2026-12-27-monitor-de-barra-design.md`.

## Visão geral

```text
+-------------------------------- monitor-de-barra.exe (Win32, sem GPUI) --------------------------------+
|  thread de controle        thread coordenadora          workers                                       |
|  MonitorDeBarra.Control    monitor-backend             monitor-sensors   (GPU/CPU + IPC)              |
|  bandeja + menus nativos   estado, comandos, snapshots monitor-weather   (WinHTTP, cache)             |
|        ^                          ^                    monitor-persistence (config atômica)           |
|        | ControlMsg              | BackendEvent       threads de ponte/espera                          |
|        +------ coordenador -------+                                                                   |
|                    |                                                                                  |
|                    +--> monitor-taskbar-host (MonitorDeBarra.Host) -- filho --> MonitorDeBarra.Strip    |
|                    |         ^ snapshot (canal + PostMessage) em Shell_TrayWnd/Shell_SecondaryTrayWnd |
|                    |    monitor-taskbar-probe (IUIAutomation, apartamento COM próprio)                 |
|                    |                                                                                  |
|                    +--> panel-controller / handshake / reader / writer --- named pipe ---+            |
+------------------------------------------------------------------------------------------|------------+
                                                                                           |
                                                     \\.\pipe\MonitorDeBarra.Ui.v1.<SID>    |  (SDDL SYSTEM + usuário)
                                                                                           v
                                                               monitor-de-barra-ui.exe (GPUI 0.3.0, sob demanda)
                                                               janela 600x680, título próprio, AccessKit

                         monitor-cputemp.exe (serviço MonitorDeBarraCpu, LocalSystem, opcional)
                               | carrega pawnio\*.bin e chama IOCTLs do driver PawnIO
                               v
                         memória compartilhada Global\MonitorDeBarraCpuTemp_v1 (seqlock) --> monitor-sensors
```

## Processos e crates

| Processo / crate | Papel |
|---|---|
| `monitor-de-barra.exe` (`crates/app`, `crates/core`) | Processo principal Win32 nativo: janela de controle oculta, bandeja, faixa, coordenador, workers, servidor do painel. Não linka GPUI, não usa runtime assíncrono (threads `std` + `mpsc`). |
| `monitor-de-barra-ui.exe` (`crates/ui`) | Painel de configurações em GPUI 0.3.0 (`gpui` e `gpui_platform` oficiais, `=0.3.0`). Um `Application` por processo, criado sob demanda e encerrado ao fechar a última janela. |
| `monitor-cputemp.exe` (`crates/cputemp`) | Auxiliar opcional: com `--once` imprime o diagnóstico; sem argumentos roda como serviço `MonitorDeBarraCpu` e publica a temperatura da CPU. |
| `monitor-core` (`crates/core`) | Domínio, configuração e store atômico, cliente WinHTTP, clima/geocodificação/cache, sensores (D3DKMT, NVML, IPC da CPU), protocolo/transporte do pipe do painel. |
| Driver PawnIO | Driver de kernel de terceiros, instalado à parte via `winget` (`namazso.PawnIO`). O app só usa os IOCTLs públicos com os módulos em `pawnio\`. |

## Processo principal

Flags: sem argumentos inicia em segundo plano e abre o painel; `--hidden` e `--autostart`
iniciam sem painel; `--cpu-setup` e `--cpu-remove` rodam antes do mutex, sem bandeja nem
painel, e saem com código de status. Instância única por sessão via mutex
`Local\MonitorDeBarra.Instance`; a segunda instância localiza `MonitorDeBarra.Control`,
chama `AllowSetForegroundWindow` e posta `WM_APP_OPEN_PANEL`.

Threads e responsabilidades:

- **Controle (`monitor-de-barra` thread principal):** janela oculta `MonitorDeBarra.Control`
  (título “Monitor de Barra”), laço de mensagens, `Tray` (`Shell_NotifyIconW` com IDs
  estáveis 1..5, ícones numéricos/único desenhados por D2D com render target DC em modo
  software, menus nativos com `TrackPopupMenuEx`). Recebe `ControlMsg::Snapshot` do coordenador, reconcilia o plano de
  ícones e trata `WM_CLOSE`/`TaskbarCreated`. O menu modal é isolado (`modal_depth`/
  `pending_close`) para não destruir a janela durante o laço modal.
- **Coordenador (`monitor-backend`):** dono de `Config`, leituras, visão de clima, estado
  do auxiliar, colocação, status de load/save e `UiSink`. Valida cada `UiCommand` contra a
  configuração vigente, serializa alterações (fila máxima de 16), envia o candidato à
  persistência e só aplica a nova configuração depois de `SaveResult(Ok)`. Monta
  `AppSnapshot` e publica para painel, bandeja e faixa quando algo muda. Trata
  `RefreshNow` (sensores sempre; clima com descanso de 5 min), `OpenExternal` (allowlist
  exata) e `OpenLogs`.
- **Workers e pontes:** `monitor-sensors` (poll de GPU/CPU, deduplicação, backoff 5/15/60 s
  até 60 s, acorda em `refresh()`), `monitor-weather` (clima, cadeia de IP com
  consentimento, busca de cidades, cache, backoff com jitter e `Retry-After` limitado a
  30 min; troca de localização descarta fetch em voo por geração de configuração e publica
  `Loading`/`Localização não definida` antes de qualquer HTTP; thread de rede própria para
  não travar o shutdown), `monitor-persistence` (única thread que grava `config.json`;
  no encerramento o coordenador entrega à fila os candidatos pendentes ainda não enviados),
  além de pontes `monitor-*-bridge`, `monitor-places-waiter`,
  `monitor-save-waiter`, `monitor-resume-delay` e `monitor-cpu-setup`.
- **Barra (`monitor-taskbar-host`):** janela oculta `MonitorDeBarra.Host`, timer de 1 s,
  janela filha em camadas `MonitorDeBarra.Strip` criada diretamente com pai na barra de
  tarefas escolhida (`Shell_TrayWnd` no monitor principal ou `Shell_SecondaryTrayWnd` em
  um monitor secundário; `WS_CHILD | WS_CLIPSIBLINGS`, `WS_EX_LAYERED |
  WS_EX_NOACTIVATE`) e dica `MonitorDeBarra.Tip`. Renderiza com Direct2D/DirectWrite em
  render targets DC com tipo `D2D1_RENDER_TARGET_TYPE_SOFTWARE` (WARP) — o mesmo vale para
  os ícones da bandeja — para não carregar o driver D3D11 da GPU no processo principal;
  usa DIB 32 bpp BGRA pré-multiplicado + `UpdateLayeredWindow` e redesenha só quando o
  modelo, o tema, a colocação ou o hover mudam. Cada retângulo de segmento recebe alfa
  pré-multiplicado 1 (`BGRA = 0,0,0,1`) nos pixels vazios para a janela em camadas receber
  hover/clique em toda a área do segmento; padding externo e vãos continuam com alfa 0.
  Resolve a barra alvo do monitor escolhido em `platform/monitor.rs` (veja “Colocação,
  histerese e fallback”), confere a cada segundo a barra alvo, `IsWindow(strip)` e
  `GetParent`, e recria a faixa e limpa órfãs em `TaskbarCreated`/troca de
  barra/`WM_DISPLAYCHANGE`; avisa o coordenador com `TaskbarEvent::DisplayChanged` quando
  o alvo ou a lista de monitores muda. Lê o tema claro/escuro da barra em
  `HKCU\...\Themes\Personalize\SystemUsesLightTheme`. Em `WM_POWERBROADCAST`, a primeira
  retomada após cada suspensão (`PBT_APMRESUMEAUTOMATIC` ou `PBT_APMRESUMESUSPEND`) emite
  `TaskbarEvent::Resumed` e arma o timer de 2 s uma única vez por ciclo; o segundo evento da
  mesma retomada é ignorado. Nunca chama UIA, rede, driver, disco ou `SendMessage` para
  janelas do Explorer.
- **Probe UIA (`monitor-taskbar-probe`):** thread própria com `CoInitializeEx(COINIT_MULTITHREADED)`
  e `IUIAutomation`; mede a janela de barra de tarefas recebida por
  `ProbeHandle::set_taskbar` (HWND de `Shell_TrayWnd` ou de `Shell_SecondaryTrayWnd`; não
  usa mais `FindWindowW("Shell_TrayWnd")` fixo), a borda da bandeja (`tray_left`), a borda
  direita dos botões (`buttons_right`) e os blocos ocupados (botões, widgets e janelas
  filhas desconhecidas com menos da metade da largura da barra). A barra secundária não
  tem `TrayNotifyWnd` nesta máquina; a classificação UIA existente aceita essa barra
  (com `SystemTrayIcon`).
  Lê os elementos com `CreateCacheRequest` + `FindAllBuildCache` (propriedades Nome, Classe,
  AutomationId, Retângulo, ControlType e IsOffscreen em cache, modo
  `AutomationElementMode_None`) para evitar leituras cross-process por elemento.
  Publica snapshots por callback que só acorda a barra via canal + `PostMessageW`. Intervalo
  de 2 s com faixa ativa e 5 s em fallback; snapshots com mais de 4 s são ignorados.
- **Controlador do painel (`panel-controller`, `panel-handshake`, `panel-pipe-reader`,
  `panel-pipe-writer`):** cria o job object com `KILL_ON_JOB_CLOSE`, abre o pipe, inicia
  `monitor-de-barra-ui.exe` suspenso com `CreateProcessW` (`CREATE_SUSPENDED |
  CREATE_UNICODE_ENVIRONMENT`, `bInheritHandles=false`), atribui ao job, retoma a thread,
  aceita a conexão em até 2 s, valida `Hello` (versão 1 e PID igual ao filho) e entrega o
  `UiSink` ao coordenador. Se o painel já está aberto, envia `Focus`. Encerra com
  `Shutdown` gracioso (timeout de 1 s) e `TerminateJobObject`; `Drop`/fechamento do job
  mata o filho.

## Colocação, histerese e fallback

- **Configuração e monitor:** `Config.tray` (`TrayConfig`) guarda `monitor: MonitorChoice`
  (`Primary` ou `Specific { device }`, JSON `"primary"` ou
  `{"type":"specific","device":"\\\\.\\DISPLAYn"}`) e
  `positions: BTreeMap<String, i32>` (distância em DIP para a esquerda da posição
  encostada à bandeja, `0..=10000`, por dispositivo). Ambos são aditivos com
  `#[serde(default)]`; configurações antigas carregam com `Primary` e sem distâncias.
  `resolve_monitor_device()` escolhe o dispositivo pedido se detectado, senão o principal,
  sem alterar a escolha salva. O host recebe essa cópia como `TaskbarPlacement`.
- **Monitores e barra alvo (`platform/monitor.rs`):** enumera monitores com
  `EnumDisplayMonitors` + `GetMonitorInfoW(MONITORINFOEXW)` (só GDI/User32 na thread do
  host, sem UIA), monta o rótulo `Monitor N · LxA (principal)` e resolve o HWND da barra
  do dispositivo escolhido entre janelas visíveis `Shell_TrayWnd` e
  `Shell_SecondaryTrayWnd` (`MonitorFromWindow` + `szDevice`), com fallback para a barra
  principal; cada `MonitorInfo` traz `has_taskbar` (lista vazia de barras na enumeração
  transitória marca todos como `true`, por proteção). O coordenador publica a lista em
  `AppSnapshot.monitors` e aceita `UiCommand::SetMonitor`; o painel mostra o grupo
  “Monitor” em **Sistema → Posição dos indicadores**, desabilita só esse grupo enquanto o
  comando está pendente (`ControlKey::Monitor`) e avisa quando o monitor escolhido está
  ausente ou não tem barra de tarefas, com “Principal” selecionado.
- `place_with_offset()` (puro, `platform/taskbar/placement.rs`) parte de
  `tray_left - margem - round(offset_dip * scale)`, limita a faixa entre
  `buttons_right + folga` e a bandeja, desloca para a esquerda de qualquer bloco
  `occupied` e nunca cruza `buttons_right + folga`; tenta o tamanho completo, depois o
  compacto (sem rótulos) e por fim `Hidden` (largura 0). `place()` é a chamada com offset
  0. Barra vertical ou orientação não suportada resulta em `Hidden`. Escala multiplica
  margens e folgas, arredondando para cima.
- **Arrasto:** `WM_LBUTTONDOWN` na faixa captura o mouse (`SetCapture`) e cria um
  `DragTracker` com o ponto inicial e a posição esquerda atual; `DragTracker` considera
  arrasto a partir de `ceil(4 * scale)` px em qualquer eixo. `WM_MOUSEMOVE` usa
  `drag_gap_dip()` para converter o `left` desejado na distância em DIP mais próxima que
  mantém a faixa no vão livre e sem cruzar `occupied` (inclusive quando o ponteiro cai
  dentro de um bloco) e reavalia a colocação ao vivo. Abaixo do limiar, `WM_LBUTTONUP`
  continua sendo clique de segmento; após arrasto, solta a captura, atualiza a cópia local
  das distâncias e envia `TaskbarEvent::PositionChanged { monitor, gap_dip }`, gravado pelo
  coordenador no fluxo normal de save em background (`candidate.tray.positions`).
  `WM_CAPTURECHANGED` cancela o gesto.
- **Menu de contexto:** clique direito abre “Abrir configurações”, “Atualizar agora”,
  “Redefinir posição” e “Sair”. “Redefinir posição” envia
  `TaskbarEvent::ResetPositionRequested`; o host zera a distância local e emite
  `PositionChanged { gap_dip: 0 }`, que o coordenador grava. `DisplayChanged` (barra alvo,
  lista de monitores ou `WM_DISPLAYCHANGE`) faz o coordenador republicar o snapshot.
- `PlacementStabilizer`: `Hidden` só é confirmado após 3 s contínuos de candidato `Hidden`;
  a volta automática de `Hidden` para `Full`/`Compact` exige 3 snapshots distintos do mesmo
  modo cobrindo pelo menos 10 s (qualquer quebra reinicia). `TrayOnly` força `Hidden` e não
  volta sozinho; ao escolher “Na barra de tarefas”, o host aplica o próximo snapshot fresco
  na hora (se não houver vão, continua oculto e a histerese automática vale depois).
  `PlacementGate` no host garante que ticks repetidos com o mesmo snapshot não contem como
  snapshots novos e que ausência de snapshot fresco (> 4 s) esconda a faixa após 3 s.
- `reconcile_plan()` na bandeja: faixa visível (`Full`/`Compact`) → só o ícone principal;
  `Hidden`/`TrayOnly` → ícones numéricos por indicador visível ou ícone único (valor mais
  quente); nenhum indicador visível → ícone principal. Trocar o plano remove primeiro os
  IDs que saíram e destrói os `HICON` próprios.
- Cliques na faixa: esquerdo em segmento abre o painel na aba correspondente; esquerdo
  segurado e arrastado move a faixa; direito abre o menu nativo (“Abrir configurações”,
  “Atualizar agora”, “Redefinir posição”, “Sair”).

## Painel GPUI e protocolo do pipe

- Pipe: `\\.\pipe\MonitorDeBarra.Ui.v1.<SID>` com SDDL `D:P(A;;GA;;;SY)(A;;GA;;;<SID>)`,
  `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE`, uma instância por conexão,
  buffers de 64 KiB, I/O overlapped com timeout de aceitação de 2 s. O cliente tenta
  conectar por até 2 s e envia `Hello { protocol_version: 1, pid, tab }`.
- Enquadramento: comprimento `u32` little-endian + corpo JSON UTF-8; teto de 1 MiB
  recusado antes de alocar. Mensagens do cliente: `Hello`, `Command { id, command }`.
  Mensagens do servidor: `Welcome { protocol_version, snapshot }`, `Snapshot`,
  `CommandResult { id, result }`, `ProtocolMismatch`, `Focus`, `Shutdown`.
- `monitor-de-barra-ui.exe`: uma thread leitora e uma escritora no pipe convertem eventos
  em `async_channel`; o foreground do GPUI nunca bloqueia em I/O. `PanelApp` renderiza a
  janela de 600×680 DIP (mínimo 520×560, centralizada, redimensionável), barra de título
  própria de 40 DIP só com Fechar, `is_minimizable: false` e `QuitMode::LastWindowClosed`.
  Um timer de 1 s checa `IsIconic` (e o caso de desktop em primeiro plano cobrindo o centro
  da janela) para tratar minimização forçada como fechamento. Tema claro/escuro/sistema e
  Alto Contraste vêm de tokens próprios + leitura Win32; foco visível de 2 DIP; widgets
  próprios com papéis AccessKit. `ViewModel` puro concentra aba ativa, busca com debounce,
  pendências, toasts e confirmações; o descanso de 5 min do clima aparece como texto
  secundário (“Clima em descanso · m:ss”) sem desabilitar “Atualizar agora” (o botão só
  desabilita enquanto há um `RefreshNow` pendente). Dicas da faixa e da bandeja incluem
  “Atualizado às HH:mm” e marcadores “Desatualizado”/“Muito desatualizado” para clima velho.
  Em **Sistema → Posição dos indicadores**, o grupo “Monitor” lista “Principal” e cada
  monitor de `snapshot.monitors` com `Role::RadioGroup`/`RadioButton`; se a escolha salva
  for um monitor ausente ou sem barra de tarefas, “Principal” aparece selecionado e um
  texto secundário explica o fallback.
- A UI não lê disco nem registro, não acessa rede e não abre URLs: links passam por
  `OpenExternal`, e o coordenador só aceita a allowlist exata (`open-meteo.com`,
  `creativecommons.org/licenses/by/4.0/`, `geonames.org`, `ipdata.co`, `pawnio.eu`,
  `github.com/namazso/PawnIO`, `github.com/namazso/PawnIO.Modules`).

## Configuração e início com o Windows

- Ícones: `Config.icons` (`gpu`, `cpu`, `weather`, em `snake_case`) guarda as escolhas
  (Placa/Ventoinha/Termômetro/Nenhum, Processador/Circuito/Termômetro/Nenhum e
  Padrão/Nenhum). O coordenador resolve o glifo em `IndicatorView.icon` com
  `IconConfig::indicator_icon`; a faixa, a prévia, a lista, o cartão de clima e a bandeja
  consomem o mesmo snapshot. `IconKind::None` não reserva caixa de glifo no layout, não
  desenha no Direct2D e centraliza o valor no ícone numérico da bandeja. O campo é aditivo
  e configurações antigas sem `icons` carregam com os padrões.
- Bandeja e faixa: `Config.tray` guarda `mode`, `fallback_icon_mode`, `monitor`
  (`MonitorChoice::Primary` ou `Specific { device }`) e `positions` (distância em DIP por
  dispositivo, `0..=10000`). `Config::validate` rejeita dispositivo vazio ou só com
  espaços, com espaços nas pontas, caracteres de controle ou mais de 128 caracteres
  (`ConfigError::InvalidMonitor`) e, em `positions`, chave vazia ou só com espaços,
  caractere de controle, mais de 128 caracteres ou valor fora de `0..=10000`
  (`ConfigError::InvalidTrayPosition`). O coordenador converte `TrayConfig` em
  `TaskbarPlacement` para o host e publica `AppSnapshot.monitors`; `UiCommand::SetMonitor`
  altera só `candidate.tray.monitor` e `PositionChanged` grava só a distância do monitor
  indicado, em background e sem comando do painel.
- `ConfigStore` grava `config.json` de forma atômica (`config.json.tmp` sincronizado, cópia
  do atual para `config.json.bak`, troca por rename). JSON inválido ou com valores fora das
  faixas é preservado em `config.corrompido-<timestamp>.json` e o app volta aos padrões;
  `schema_version` maior que o atual é carregado em modo somente leitura e nunca
  sobrescrito. A carga produz `Normal`, `FromBackup`, `DefaultsAfterCorruption` ou
  `FutureVersion`, exibido no painel.
- Início com o Windows: valor `MonitorDeBarra` em
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` com `"<caminho> --autostart"` e
  checagem de `StartupApproved\Run` (primeiro byte ímpar = desabilitado pelo Windows).
  Ligar grava `Run` e apaga `StartupApproved`; desligar apaga os dois. No boot,
  `reconcile_startup` sincroniza `with_windows` com o estado efetivo do registro e salva se
  mudou. `MONITOR_DE_BARRA_FAKE=1` troca o registro por um mapa em memória; nada no
  registro real é tocado em testes/smoke/modo fake.

## Auxiliar de CPU (opcional)

- `monitor-cputemp.exe` como serviço `MonitorDeBarraCpu` (`LocalSystem`, início automático)
  abre `\\?\GLOBALROOT\Device\PawnIO`, carrega `AMDFamily17.bin` em AMD ou `IntelMSR.bin`
  em Intel, lê SMN/MSR a cada 3 s e publica na seção `Global\MonitorDeBarraCpuTemp_v1`
  (32 bytes, seqlock) com SDDL `D:P(A;;GA;;;SY)(A;;GR;;;IU)`. Em AMD, usa o mutex
  `Global\Access_PCI` com DACL compartilhada para conviver com outros monitores.
- `CpuClient`/`SensorService` leem a seção; status e leitura viram `Ok`, `Stale`,
  `Unavailable(NeedsSetup/DriverMissing/UnsupportedHardware/NoReading)` ou erro. O auxiliar
  aceita leituras entre 1 e 125 °C e o serviço de sensores entre 10 e 110 °C. Sem o
  auxiliar, GPU e clima continuam funcionando e a CPU mostra `—`.
- Ativação/remoção: a UI envia `ActivateCpuHelper`/`RemoveCpuHelper`; o coordenador marca
  `Installing`/`Removing`, publica o snapshot e executa
  `ShellExecuteExW("runas", exe, "--cpu-setup"|"--cpu-remove")` em thread de espera (timeout
  de 240 s; `ERROR_CANCELLED` vira `Cancelled`). O processo elevado confere token de
  administrador, instala o PawnIO via `winget` se o dispositivo faltar, copia o auxiliar e
  os módulos para `%ProgramFiles%\Monitor de Barra\cpu-helper`, cria/atualiza e inicia o
  serviço e espera até 15 s por uma leitura publicada. A remoção para o serviço e só então
  apaga a pasta do auxiliar (se a remoção do serviço falhar, a pasta é preservada e o
  código é 11); **não** remove o PawnIO. Códigos de saída: 0, 2, 3, 4, 5, 6, 10, 11
  (detalhados em `docs/UNINSTALL.md`). O log técnico é `logs\setup.log`, sem dados
  sensíveis.

## Fronteiras de segurança

- A UI roda em processo separado, sem privilégio elevado, e só fala pelo pipe do usuário;
  o coordenador revalida todo comando e toda URL antes de agir.
- O pipe tem ACL restrita (`SYSTEM` + usuário), rejeita clientes remotos, aceita uma
  conexão por vez e confere versão e PID. O job object impede painel órfão se o principal
  morrer.
- A elevação acontece só por ação explícita do usuário, em processo separado que executa
  apenas as tarefas de instalar/remover o auxiliar; o serviço resultante é `LocalSystem`,
  mas a superfície de IPC é uma seção de memória somente leitura para usuários interativos,
  com apenas temperatura/status/horário.
- A thread da barra não faz I/O de rede, disco, driver ou UIA; a enumeração de monitores
  usa só GDI/User32 (`EnumDisplayMonitors`/`GetMonitorInfoW`) e a resolução da barra alvo
  consulta janelas `Shell_TrayWnd`/`Shell_SecondaryTrayWnd`. O snapshot de geometria é
  produzido em worker isolado com idade máxima de 4 s. Se o layout do Explorer mudar ou o
  UIA falhar, a faixa cai para `Hidden` e os ícones da bandeja assumem.
- O clima só usa os endpoints previstos; IP só após consentimento; o cliente WinHTTP usa
  `WINHTTP_OPTION_REDIRECT_POLICY_NEVER` (resposta 3xx não é seguida, então coordenadas
  nunca são reenviadas a outro host); nenhum log persistente com IP ou coordenadas (apenas
  `OutputDebugStringW` para diagnóstico local).
- `MONITOR_DE_BARRA_FAKE=1` e `MONITOR_DE_BARRA_CONFIG_DIR` isolam testes e demonstrações:
  provedores falsos, registro em memória e pasta de configuração alternativa.
