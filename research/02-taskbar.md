# 02 — Integração com a barra de tarefas do Windows

Pesquisa sobre indicadores persistentes na taskbar, inspirada no BatteryHub. Data de corte: 27/12/2026. Fase somente de pesquisa; nenhum código de produção foi criado. Fontes primárias, código público e testes de terceiros foram lidos diretamente; onde só há relato de projeto ou inferência, o texto identifica.

## 1. Resumo

- **O BatteryHub não usa DeskBand, toolbar, COM nem injeção no Explorer.** Mantém processo próprio e cria janela(s) `WS_CHILD` em camada (`WS_EX_LAYERED | WS_EX_NOACTIVATE`) dentro de `Shell_TrayWnd` via `CreateWindowExW`/`SetParent`. No Windows 11 mede os vãos com UI Automation (UIA), porque a taskbar XAML não expõe as larguras reais dos botões; no Windows 10 encurta `ReBarWindow32`. Sem espaço ou com layout desconhecido, cai para bandeja e/ou popups.
- **A experiência `[🌡 GPU 45°] [🌡 CPU 52°] [☀️ 28°]` é demonstrável hoje** no Windows 10 22H2 e no Windows 11 24H2/25H2/26H2. O BatteryHub 3.1 (Rust) e o Taskbar System HUD (Rust, MIT, na Store conforme o README) fazem overlay desse tipo. Não é extensão suportada pela Microsoft: depende da hierarquia interna da taskbar e pode quebrar em atualizações.
- **Não há API pública geral para widgets/segmentos persistentes na taskbar do Windows 11.** `Shell_NotifyIcon` só cria ícones; `ITaskbarList3` atua no botão da própria janela; Widgets ficam no Widgets Board; `Windows.UI.Shell.Tasks` (experimental, rollout desde maio/2026) representa tarefas; DeskBands/toolbars clássicas não têm host na taskbar XAML. Windhawk só consegue XAML nativo injetando no `explorer.exe`.
- **Recomendação:** processo de fundo, janela oculta de topo para mensagens e um único HWND filho em camada desenhando três pílulas à esquerda da área de notificação; UIA em thread separada; fallback para um ícone de bandeja com tooltip e flyout. Alvo principal: Windows 11 24H2/25H2/26H2; Windows 10 22H2 como manutenção.

## 2. BatteryHub: qual projeto e como desenha

| Projeto | O que é | Licença |
|---|---|---|
| [krisgfx9/Wireless-Device-Battery-Monitor](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) | Original C++/Win32, ex-Wireless Battery, renomeado BatteryHub na v1.1.0. Na Store como "BatteryHub - Wireless Battery Monitor" (Krisgfx Development). Fita única de baterias. | GPL-3.0-or-later |
| [ferloom/Wireless-Device-Battery-Monitor](https://github.com/ferloom/Wireless-Device-Battery-Monitor) | Rewrite Rust em [batteryhub.dev](https://batteryhub.dev/), v3.1 em 26/12/2026; o README diz "recode in Rust ... not a fork and not the original". Referência mais próxima do alvo: widget por dispositivo e add-on "Components" com CPU, GPU, RAM, discos, rede e temperaturas. | GPL-3.0-or-later |
| [ekmope/BatteryHub](https://github.com/ekmope/BatteryHub) e Brady666-777/... | Cópias/fork do C++; a ekmope se descreve como modificada por IA para uso próprio. | GPL-3.0 |
| [battery-hub/battery-hub](https://github.com/battery-hub/battery-hub) | Outro "Battery Hub", Electron, ícone de bandeja por dispositivo; o site avisa que `battery-hub.net` não é seu. | MIT |

Nesta pesquisa, "BatteryHub" é o **rewrite Rust da ferloom, v3.1**; o C++ original confirma que a técnica é mais antiga. A listagem da Store localizada é do C++ (publicador Krisgfx Development).

### Mecanismo real (código público)

1. Encontrar a taskbar do Explorer: `Shell_TrayWnd` que contenha `TrayNotifyWnd`, para evitar janelas falsas de docks.
2. Criar a janela própria como filha da taskbar. No C++: `CreateWindowExW(WS_EX_LAYERED | WS_EX_NOACTIVATE, ..., WS_CHILD | WS_CLIPSIBLINGS, ..., parent = taskbar)` (`src/widget.cpp`, ~1903-1905 e 1194). No Rust, `create_strip()` em `src/bin/taskbar.rs` (10959-10985) faz o mesmo.
3. Posicionar em coordenadas de cliente, à esquerda de `TrayNotifyWnd`/relógio. No Windows 10, encurtar `ReBarWindow32`; o Explorer reexpande os botões e o código reaplica o corte (`widget.cpp` 2345-2351, 2507-2515; `taskbar.rs` 7022-7029).
4. No Windows 11, detectar o host XAML por `Windows.UI.Composition.DesktopWindowContentBridge`; `ReBarWindow32` e `MSTaskSwWClass` ainda existem, mas com retângulos obsoletos (`widget.cpp` 519). UIA localiza `StartButton`, botões de tarefa, `WidgetsButton` e `SystemTrayIcon`. A consulta UIA roda em thread dedicada: chamá-la da thread de UI, sendo a janela filha da taskbar, trava os dois lados e o Explorer reinicia em loop (`widget.cpp` 326-330).
5. Reagir a `TaskbarCreated` e recriar a fita (`taskbar.rs` 15157-15177).
6. O Rust cria **uma janela filha por widget de sensor** (`sync_sensor_strips()`, `taskbar.rs` 3416-3493). Cópias em monitores secundários e em Start11 são popups topmost com owner da taskbar (`create_copy()`, 10911-10936), porque no Windows 11 a composição de filhos das secundárias atrasa.
7. O desenho é do app, não controles nativos. A taskbar não reserva nem reorganiza espaço; o BatteryHub mede o vão, encolhe para anéis ou esconde se não cabe, e então usa bandeja (`docs/GUIDE.md` 220-240).

Modo experimental do Rust (`WidgetInsideTray=1`, `tray_space.rs`): registra até oito ícones invisíveis para o Explorer reservar espaço real e desenha a fita por cima. Exige configuração manual e não é padrão.

**Evidência:** mecanismo no código público dos dois repositórios; recursos e versões vêm de README, guia e releases. Binários não executados nesta fase.

## 3. Mecanismos do Windows

| Mecanismo | O que permite | Win10 22H2 | Win11 24H2/25H2/26H2 | Admin / modo dev | Veredito |
|---|---|---|---|---|---|
| `Shell_NotifyIcon` | Ícones, tooltip, notificações | Sim, oficial | Sim, oficial | Não / não | Robusto; sem texto persistente. Fallback. |
| DeskBand COM (`IDeskBand`) | Janela hospedada por toolbar clássica | Funciona; API desencorajada | Sem host | Registro COM | DLL dentro do Explorer; não usar. |
| Toolbar clássica (`ReBarWindow32`) | Bandas no ReBar | Sim | Menu Toolbars removido | Não / não | Só legado. |
| Janela filha via `SetParent` | Overlay com texto e cliques | Sim | Sim, com UIA | Não / não | Não documentado; viável com mitigação. |
| Injeção XAML (Windhawk) | Widget XAML nativo | Não é alvo | Sim, com Windhawk | Windhawk + injeção | Alto risco; não distribuir. |
| Widgets Board (`IWidgetProvider`) | Card no painel de Widgets | Não | Sim, app empacotado | Não / não (MSIX) | Painel separado. Não atende. |
| `Windows.UI.Shell.Tasks` | Tarefas estruturadas | Não | Sim, experimental | Não / não (pacote) | Inadequado para sensores. |
| AppBar (`SHAppBarMessage`) | Barra própria na borda | Sim | Sim | Não / não | Empurra a área útil; UX pesada. |
| Popup topmost com owner | Overlay/flyout sem reparentar | Sim | Sim | Não / não | Bom para flyout/menu; sofre com fullscreen. |

### 3.1 `Shell_NotifyIcon` e área de notificação

A área de notificação é recipiente de **ícones** com tooltip, não de texto persistente ([Notifications and the Notification Area](https://learn.microsoft.com/en-us/windows/win32/shell/notification-area)). `NOTIFYICONDATAW` aceita vários ícones por `HWND` (`uID` ou `guidItem`); o `HICON` pode ser redesenhado, então o app desenha números ou barras em 16/32 px, como o BatteryHub no modo bandeja. `szTip` aceita 128 caracteres incluindo o nulo; título e corpo de balão, 64 e 256.

Não existe texto ao lado do ícone, largura garantida nem controle programático de visibilidade. Ícones novos nascem ocultos/overflow; só o usuário promove. `NIS_HIDDEN` esconde, não força exibição. No Windows 11, novos ícones ficam atrás do `^` até serem arrastados ou habilitados. O `guidItem` amarra o registro ao caminho do binário: mover o executável pode impedir o re-registro. Após restart do Explorer, o app precisa re-adicionar os ícones ao receber `TaskbarCreated` ([The Taskbar](https://learn.microsoft.com/en-us/windows/win32/shell/taskbar)); no Windows 10 essa mensagem também é transmitida quando muda o DPI principal, então o tratador deve ser idempotente. `Shell_NotifyIconGetRect` ancora popups.

Conclusão: ótimo fallback e alertas; três ícones numéricos de 16 px atrás do `^` leem pior que um ícone com flyout.

### 3.2 DeskBands e toolbars clássicas

DeskBand é objeto COM in-process (`IDeskBand`/`IDeskBand2`, `IObjectWithSite`, `IPersistStream`, `CATID_DeskBand`) carregado pelo Explorer e habilitado em Toolbars ([Band Objects](https://learn.microsoft.com/en-us/windows/win32/shell/band-objects), [IDeskBand](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ideskband)). A documentação se contradiz: as páginas de `IDeskBand` dizem "não suportadas desde o Windows 7"; a página Taskbar Extensions (2025) ainda diz que podem ser implementadas no Windows 7. Na prática, o Windows 10 22H2 as carrega (XMeters), e a taskbar XAML do Windows 11 não tem menu Toolbars nem host; o ExplorerPatcher só as oferece recriando a taskbar clássica.

Riscos: a DLL roda no Explorer; um crash derruba a taskbar; exige registro COM e arquitetura correta; atrai antivírus. **Não recomendado.**

### 3.3 Janela filha via `SetParent` (caminho do BatteryHub)

É o único mecanismo que, sem injeção e sem admin, coloca pixels próprios dentro da taskbar no Windows 10 e 11 atuais. `SetParent` não altera estilos: limpar `WS_POPUP`, setar `WS_CHILD`, usar `WS_EX_LAYERED | WS_EX_NOACTIVATE` e evitar botão na taskbar/Alt+Tab. `SetParent` cross-process com DPI divergente força reset do processo filho; o app deve ser Per-Monitor V2 e ler o DPI da taskbar ([SetParent](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setparent)).

O ponto crítico é a fila de entrada. Relações pai/filho e owner/owned entre threads/processos anexam as filas: se a UI thread do app bloquear, a taskbar pode congelar, e vice-versa (Raymond Chen, [cross-process parent/child](https://devblogs.microsoft.com/oldnewthing/20130412-00/?p=4683), [input queue](https://devblogs.microsoft.com/oldnewthing/20130607-00/?p=4143)). O deadlock UIA do BatteryHub é desse tipo. Mitigações: UI thread mínima, nada de chamada síncrona ao Explorer, UIA em worker com cache, sensores em outras threads.

Por versão:

- **Win10 22H2 (19045):** taskbar Win32; `ReBarWindow32`/`MSTaskSwWClass` reais e encurtáveis. A filha acompanha auto-hide. Windows 10 saiu de suporte em 14/10/2025; ESU vai até 2027.
- **Win11 22H2/23H2:** taskbar XAML; filha funciona, geometria exige UIA. Ambas fora de suporte em dez/2026.
- **Win11 24H2 (26100):** Home/Pro fora de atualizações desde outubro/2026; Enterprise/LTSC segue. Código Win32 legado da taskbar removido do Explorer, segundo ExplorerPatcher; overlay filho+UIA continua.
- **Win11 25H2 (26200):** suporte até 12/10/2027. Ícones podem encolher quando falta espaço, variando o vão.
- **Win11 26H2 (26300, GA em 29/09/2026):** taskbar em baixo, cima, esquerda ou direita ([build 26300.8493](https://learn.microsoft.com/en-us/windows-insider/release-notes/experimental/preview-build-26300-8493), [blog de 15/05/2026](https://blogs.windows.com/windows-insider/2026/05/15/improving-windows-quality-making-taskbar-and-start-more-personal)). Exige layout vertical e recálculo de borda. O bridge XAML do 26H2 pode ficar sem `WS_VISIBLE` mesmo visível (`widget.cpp` 385-396): buscar pelo handle, não pela visibilidade.

Multi-monitor: cada monitor tem taskbar própria (`Shell_SecondaryTrayWnd`); no Windows 11 a secundária também é XAML e em geral não tem `TrayNotifyWnd` utilizável, exigindo UIA. O BatteryHub 3.1 usa popups topmost para cópias secundárias; o GeodeForge fica só na principal. MVP só no monitor principal reduz o risco.

Auto-hide/fullscreen: a filha some com a taskbar; popups topmost precisam esconder nesses casos. Tema: ler `SystemUsesLightTheme`, redesenhar em `WM_SETTINGCHANGE`/`WM_THEMECHANGED`, usar Segoe UI Variable/Segoe Fluent Icons. Taskbars transparentes (TranslucentTB, Windhawk) quebram a leitura; o BatteryHub oferece uma plaquinha de fundo opcional.

### 3.4 APIs modernas

**Widgets do Windows 11.** `IWidgetProvider`/`WidgetManager` (Windows App SDK 1.2+) exige app Win32 empacotado (MSIX) ou PWA e renderiza no Widgets Board, painel aberto por botão, Win+W ou gesto ([visão geral](https://learn.microsoft.com/en-us/windows/apps/design/widgets/), [provedores](https://learn.microsoft.com/en-us/windows/apps/develop/widgets/widget-providers)). Não fica na taskbar ao lado do relógio nem aparece sem abrir o painel.

**`Windows.UI.Shell.Tasks` (App Tasks).** Representa tarefas de longa duração na Shell/taskbar, com rollout gradual desde maio/2026 ([namespace](https://learn.microsoft.com/en-us/uwp/api/windows.ui.shell.tasks?view=winrt-28000), [AppTaskInfo](https://learn.microsoft.com/en-us/uwp/api/windows.ui.shell.tasks.apptaskinfo?view=winrt-28000)). Exige pacote, extensão `com.microsoft.apptaskprovider`, `IsSupported()` e é `[Experimental]`. O conteúdo é sequência de etapas, miniatura, resumo ou ativos, com estados `Running`, `Paused`, `Completed`, `NeedsAttention`, `Error`; o usuário pode ocultar. Atende agentes, não sensores persistentes. Monitorar, sem basear o produto nela.

**Taskbar Extensions e AppBar.** `ITaskbarList3` dá overlay, progresso, abas e thumbnail toolbar só no botão da própria janela; Jump Lists idem. Não há chamada para botão/segmento livre ([Taskbar Extensions](https://learn.microsoft.com/en-us/windows/win32/shell/taskbar-extensions)). `SHAppBarMessage` cria uma segunda barra que reserva área e afasta janelas; a taskbar fica na borda mais externa ([AppBars](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars)). Nenhum dos dois entrega o visual pedido.

**Injeção XAML (Windhawk).** O mod [Taskbar System Info](https://github.com/starychenko/windhawk-taskbar-system-info) insere widget XAML nativo com CPU/GPU/RAM/VRAM e temperaturas, tema e layout, e declara suporte ao build 26300. É o resultado mais nativo possível, mas exige Windhawk e injeção no `explorer.exe`: sensível a atualizações, ruidoso para antivírus e inadequado para distribuição limpa.

### 3.5 Alternativas

- **Popup topmost com owner da taskbar:** não reparenta; fica acima da taskbar por causa do owner. Bom para flyout, menu e cópias; continua sujeito à fila de entrada anexada e precisa esconder em fullscreen/auto-hide.
- **Overlay topmost sem owner:** briga com z-order da taskbar/menu Iniciar, pisca e aparece sobre fullscreen. Inferior.
- **Ícone único de bandeja + flyout:** glifo de termômetro, tooltip `GPU 45°C · CPU 52°C · Sistema 28°C`, clique abre painel compacto. Estável, oficial e barato; não mostra texto sempre visível.

## 4. Recomendação para Rust

1. **Processo único de fundo**, sem janela principal. Janela de topo oculta recebe `TaskbarCreated`, callbacks de bandeja e comandos; não usar janela message-only, porque a transmissão de `TaskbarCreated` vai para janelas de topo. UI thread só processa Win32, posiciona e pinta.
2. **Uma fita filha da taskbar** (`WS_CHILD | WS_CLIPSIBLINGS`, `WS_EX_LAYERED | WS_EX_NOACTIVATE`), com três pílulas desenhadas separadamente e hit-test por segmento. Entrega a mesma leitura do BatteryHub com menos HWNDs. Três janelas filhas só se arrastar cada indicador for requisito.
3. **Sem WebView2, Electron ou Tauri.** Crate `windows`, Direct2D/DirectWrite ou GDI+ em DIB pré-multiplicado, `UpdateLayeredWindow`; redesenhar só quando valor, tema, DPI ou layout mudar. Ícones vetoriais próprios (termômetro com CPU/GPU, sol) evitam incerteza de emoji colorido. Amostragem de 1 s; sem animação contínua.
4. **Posicionamento:** taskbar principal, horizontal, à esquerda da área de notificação. Worker UIA lê `StartButton`, botões de tarefa, `WidgetsButton` e `SystemTrayIcon`/`TrayNotifyWnd` e publica um snapshot. No Windows 10, encurtar `ReBarWindow32`. Sem espaço: compactar, mostrar só os prioritários, esconder e ativar a bandeja. Nunca cobrir botões, relógio ou ícones.
5. **Resiliência:** conferir a cada segundo se a filha ainda pertence à taskbar atual; em `TaskbarCreated`, destruir órfãs e recriar uma única; recalcular borda/DPI (26H2 em cima/esquerda/direita). UI thread nunca espera UIA, disco, driver ou rede; sem hooks globais na primeira versão.
6. **Fallback oficial:** um ícone de bandeja com tooltip completo e flyout próprio (leituras, histórico curto, configurações). "Ícone numérico por métrica" fica como opção avançada, com aviso do `^`.
7. **Temperaturas não mudam a regra da taskbar.** A integração não pede admin. Se a temperatura da CPU exigir driver/helper (PawnIO no BatteryHub 3.x e no Kinetik), instalar o auxílio à parte, com consentimento, sem elevar o processo da barra. GPU via kernel gráfico do Windows não pede admin no BatteryHub.
8. **Distribuição:** x64 (e ARM64 se desejado), assinatura de código, instalador por usuário; MSIX/Store é possível, como no Taskbar System HUD. Sem modo desenvolvedor.

**Demonstrável hoje:** overlay com texto sempre visível, cliques, hover e recuperação de restart no Windows 11 25H2/26H2 e Windows 10 22H2. **Não é possível de forma limpa:** virar widget nativo via API pública, obrigar a taskbar a abrir espaço no Windows 11 ou pôr texto persistente ao lado de ícones de bandeja. Se o overlay falhar, o fallback precisa funcionar.

## 5. Projetos e artefatos para estudar

| Artefato | Licença | O que ler |
|---|---|---|
| [ferloom/...-Battery-Monitor](https://github.com/ferloom/Wireless-Device-Battery-Monitor) | GPL-3.0-or-later | `src/bin/taskbar.rs` (filha, cópias, `TaskbarCreated`, sensores), `taskbar/tray_space.rs`, `tray_probe.rs`, `docs/GUIDE.md`, `docs/ADDONS.md`; commit `635e25e`. |
| [krisgfx9/...-Battery-Monitor](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) | GPL-3.0-or-later | `src/widget.cpp`/`widget.h`: filha, UIA, ReBar, fallback, comentários de deadlock; commit `c46ba83`. |
| [GeodeForge/taskbar-system-hud](https://github.com/GeodeForge/taskbar-system-hud) | MIT | Rust, Win11, CPU/GPU/RAM/rede/temperatura; `src/desktop.rs` (UIA, filha, layout adaptativo, bandeja), `src/place.rs`; commit `3f13d65`. |
| [airtaxi/Deskband11Lib](https://github.com/airtaxi/Deskband11Lib) | MIT | Hospedagem Win11 com crate Rust `deskband11lib`; `TaskbarContentHostBase.cs` (`SetParent`, `WS_CHILD`, UIA), README. v1.6.2; só Win11. |
| [zhongyang219/TrafficMonitor](https://github.com/zhongyang219/TrafficMonitor) | GPL-3.0 | `TaskBarDlg.cpp`, `Win11TaskbarDlg.cpp`, `ClassicalTaskbarDlg.cpp`; wiki Taskbar Window. `SetParent` clássico e overlay Win11. |
| [starychenko/windhawk-taskbar-system-info](https://github.com/starychenko/windhawk-taskbar-system-info) | GPL-3.0 | Estudo de XAML nativo via Windhawk; não portar. |
| [WastedDesigner/Kinetik](https://github.com/WastedDesigner/Kinetik) | GPL-3.0 até v5; fonte fechada na v6+ | README: limitações, admin para temperaturas, ícone de bandeja. |

## 6. Riscos e mitigações

| Risco | Evidência | Mitigação |
|---|---|---|
| Atualização quebra hierarquia/UIA | 24H2 removeu código legado da taskbar; 26H2 mudou posições e bridge XAML | Snapshot tolerante; fallback para bandeja; matriz de testes em 22H2/24H2/25H2/26H2; feature flag para desligar overlay. |
| Deadlock/travamento do Explorer | Fila de entrada anexada; UIA na UI thread travou o Explorer no BatteryHub | UI thread nunca bloqueia; UIA só em worker; sem `SendMessage` síncrono ao Explorer; timeouts; teste de estresse. |
| Sobrepor ícones/botões/widgets | Taskbar XAML não reflui para overlay; vão varia com ícones, clima, escala | Medir vão; compactar, ocultar, cair para bandeja; nunca invadir relógio; respeitar outros overlays. |
| Restart do Explorer ou mudança de DPI | Filho é destruído; `SetParent` cross-process força reset de DPI | `TaskbarCreated` idempotente; checar pai/DPI; recriar em vez de remendar; PMv2. |
| Fullscreen, auto-hide, multi-monitor | Filho acompanha taskbar; popups flutuam; secundárias XAML sem `TrayNotifyWnd` | MVP só principal e filha; popups escondem em fullscreen; multi-monitor depois, UIA por taskbar. |
| 26H2 em cima/esquerda/direita | Taskbar muda de borda em runtime | Layout horizontal/vertical; recalcular borda; testar as quatro posições. |
| Antivírus/SmartScreen | Injeção e DLL no Explorer são suspeitas; segurança pode bloquear embedding (wiki do TrafficMonitor); PawnIO/WinRing0 geram alertas | Sem injeção/driver no processo da barra; assinatura; helper de temperatura separado; testar no Defender e submeter falso positivo. |
| Consumo | Repintura e UIA são caros; animação contínua gasta CPU | Buffer em cache, timer 1 s, redesenho sob mudança, sem animação; medir em repouso e em jogos. |
| Licença | BatteryHub é GPL-3.0-or-later | Reimplementar pelo comportamento/APIs; se reaproveitar código GPL, o produto precisa ser compatível com GPL. GeodeForge e Deskband11Lib são MIT. |

## 7. Fato verificado e inferência

**Fato verificado (código, documentação ou repositório oficial):**

- BatteryHub (C++ e Rust) usa janela `WS_CHILD` em camada dentro de `Shell_TrayWnd`; UIA no Windows 11, ReBar no Windows 10; o Rust cria uma filha por sensor.
- `Shell_NotifyIcon` = ícones, tooltip (até 128 caracteres) e notificações; sem texto persistente nem visibilidade forçada. A taskbar XAML do Windows 11 não hospeda DeskBand/toolbar; a documentação de `IDeskBand` é contraditória.
- Widgets = Widgets Board; `Windows.UI.Shell.Tasks` = tarefas, experimental, empacotada. Não há API pública de widget/segmento na taskbar.
- `SetParent` cross-process com DPI divergente força reset; relações pai/filho e owner/owned anexam filas de entrada.
- 26H2 (GA em 29/09/2026) permite quatro bordas; 24H2 Home/Pro sem atualizações desde outubro/2026; 25H2 até 12/10/2027; Windows 10 sem suporte desde 14/10/2025, com ESU até 2027.
- GeodeForge (Rust, MIT) e Deskband11Lib (MIT) são precedentes públicos; o primeiro está na Store segundo o README.

**Inferência de engenharia (não testada nesta pesquisa):**

- Uma janela com três pílulas basta; três HWNDs só compensam para arrastar/reordenar cada widget.
- Ícones próprios são mais previsíveis que emoji colorido; um ícone de bandeja com flyout lê melhor que três ícones numéricos no Windows 11. Amostragem de 1 s basta para temperaturas; acompanhar a taskbar XAML será o maior custo de manutenção.

## 8. Fontes

Acessadas em 27/12/2026.

**Microsoft:** [NOTIFYICONDATAW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw) · [Notifications and the Notification Area](https://learn.microsoft.com/en-us/windows/win32/shell/notification-area) · [Shell_NotifyIconW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shell_notifyiconw) · [The Taskbar](https://learn.microsoft.com/en-us/windows/win32/shell/taskbar) · [Taskbar Extensions](https://learn.microsoft.com/en-us/windows/win32/shell/taskbar-extensions) · [Band Objects](https://learn.microsoft.com/en-us/windows/win32/shell/band-objects) · [IDeskBand](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ideskband) · [SetParent](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setparent) · [AppBars](https://learn.microsoft.com/en-us/windows/win32/shell/application-desktop-toolbars) · [Windows Widgets](https://learn.microsoft.com/en-us/windows/apps/design/widgets/) · [Widget providers](https://learn.microsoft.com/en-us/windows/apps/develop/widgets/widget-providers) · [Windows.UI.Shell.Tasks](https://learn.microsoft.com/en-us/uwp/api/windows.ui.shell.tasks?view=winrt-28000) · [AppTaskInfo](https://learn.microsoft.com/en-us/uwp/api/windows.ui.shell.tasks.apptaskinfo?view=winrt-28000) · [AppTaskInfo.Create](https://learn.microsoft.com/en-us/uwp/api/windows.ui.shell.tasks.apptaskinfo.create?view=winrt-28000) · [TaskbarManager](https://learn.microsoft.com/en-us/uwp/api/windows.ui.shell.taskbarmanager) · [Windows 11 release information](https://learn.microsoft.com/en-us/windows/release-health/windows11-release-information) · [Windows 10 release information](https://learn.microsoft.com/en-us/windows/release-health/release-information) · [Lifecycle FAQ — ESU](https://learn.microsoft.com/en-us/lifecycle/faq/extended-security-updates) · [Customize the Windows 11 Taskbar](https://learn.microsoft.com/en-us/windows-hardware/customize/desktop/customize-the-windows-11-taskbar) · [Insider build 26300.8493](https://learn.microsoft.com/en-us/windows-insider/release-notes/experimental/preview-build-26300-8493) · [Release Preview 26100.9267/26200.9267](https://learn.microsoft.com/en-us/windows-insider/release-notes/release-preview-24h2-25h2/build-26100-9267-26200-9267).

**Blogs e páginas:** [Raymond Chen — cross-process parent/child](https://devblogs.microsoft.com/oldnewthing/20130412-00/?p=4683) · [Raymond Chen — input queue](https://devblogs.microsoft.com/oldnewthing/20130607-00/?p=4143) · [Windows Insider Blog, 15/05/2026](https://blogs.windows.com/windows-insider/2026/05/15/improving-windows-quality-making-taskbar-and-start-more-personal) · [ExplorerPatcher Wiki — taskbar implementation](https://github.com/valinet/ExplorerPatcher/wiki/ExplorerPatcher's-taskbar-implementation) · [StartAllBack changelog](https://www.startallback.com/) · [Microsoft Store — BatteryHub](https://apps.microsoft.com/detail/9n5km00wzbr0?gl=US&hl=en-US) · [batteryhub.dev](https://batteryhub.dev/).

**Código:** [ferloom/Wireless-Device-Battery-Monitor](https://github.com/ferloom/Wireless-Device-Battery-Monitor) (`635e25e`; `src/bin/taskbar.rs`, `taskbar/tray_space.rs`, `tray_probe.rs`, `docs/GUIDE.md`, `docs/ADDONS.md`, `RELEASE_NOTES.md`) · [krisgfx9/Wireless-Device-Battery-Monitor](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) (`c46ba83`; `src/widget.cpp`, `widget.h`, `README.md`) · [ekmope/BatteryHub](https://github.com/ekmope/BatteryHub) (`d3e2f35`; fork C++ modificado por IA) · [GeodeForge/taskbar-system-hud](https://github.com/GeodeForge/taskbar-system-hud) (`3f13d65`; `src/desktop.rs`, `src/place.rs`, README) · [airtaxi/Deskband11Lib](https://github.com/airtaxi/Deskband11Lib) (v1.6.2; `TaskbarContentHostBase.cs`, `bindings/rust/deskband11lib/README.md`) · [zhongyang219/TrafficMonitor](https://github.com/zhongyang219/TrafficMonitor) (`TaskBarDlg.cpp`, `Win11TaskbarDlg.cpp`, `ClassicalTaskbarDlg.cpp`, [wiki](https://github.com/zhongyang219/TrafficMonitor/wiki/Taskbar-Window)) · [starychenko/windhawk-taskbar-system-info](https://github.com/starychenko/windhawk-taskbar-system-info) · [WastedDesigner/Kinetik](https://github.com/WastedDesigner/Kinetik) · [battery-hub/battery-hub](https://github.com/battery-hub/battery-hub) · [Microsoft DeskBand sample](https://github.com/microsoft/windows-classic-samples/tree/main/Samples/Win7Samples/winui/shell/shellextensibility/deskbands).
