# Monitor de Barra — monitor e posição da faixa

**Status:** aprovado pelo usuário em 28/12/2026.
**Data:** 28/12/2026

## 1. Intenção

Hoje a faixa (GPU, CPU e clima) é sempre filha da barra de tarefas do monitor principal
e fica colada à esquerda da bandeja; o usuário não consegue movê-la. O usuário quer:

- segurar e arrastar o conjunto de ícones com o mouse ao longo da barra;
- escolher em qual monitor a faixa aparece, como no BatteryHub (principal ou um monitor
  detectado).

## 2. Escopo aprovado

- **Monitor:** grupo "Monitor" em **Sistema → Posição dos indicadores** com "Principal"
  e cada monitor detectado. "Principal" segue o monitor principal do Windows; escolher um
  monitor fixa a faixa nele. Se o monitor escolhido sumir, a faixa cai no principal; a
  escolha salva permanece para quando ele voltar.
- **Arrasto:** segurar o botão esquerdo na faixa e mover acompanha o cursor na horizontal,
  limitado entre os botões e a bandeja e desviando de widgets ocupados. Clique curto
  continua abrindo a aba correspondente. Soltar salva a distância em relação à bandeja,
  em DIP, por monitor; o valor sobrevive a DPI e resolução. Se o espaço encolher, a
  posição é limitada para a faixa continuar visível.
- **Redefinir posição:** item no menu de contexto da faixa volta a distância para zero
  (posição encostada à bandeja).
- **Persistência:** monitor e distâncias ficam em `Config.tray`. Configurações antigas
  carregam com "Principal" e sem distâncias.
- **UI:** o painel recebe a lista de monitores detectados no snapshot; a escolha fica
  pendente e desabilitada enquanto salva, como tema e posição.

## 3. Fora de escopo

- Mostrar a faixa em todos os monitores ao mesmo tempo.
- Arrastar a faixa para outro monitor (a troca é pelo seletor no painel).
- Barra vertical ou superior; continua caindo para ícones da bandeja como hoje.
- Arrastar ícones individuais dentro da faixa.
- Mover a faixa para o desktop (fora da barra de tarefas).

## 4. Abordagens consideradas

- **Monitor por dispositivo de exibição e offset em DIP (escolhida):** `MonitorChoice`
  guarda "Principal" ou o nome do dispositivo (`\\.\DISPLAYn`); `TrayConfig.positions`
  guarda a distância em DIP por dispositivo. O host resolve o monitor para a barra de
  tarefas correspondente (`Shell_TrayWnd` ou `Shell_SecondaryTrayWnd`), o probe mede a
  barra escolhida e a colocação pura recebe o offset. Arrasto reusa a mesma colocação.
- **Índice de monitor:** simples, mas muda quando o usuário reorganiza monitores ou
  desconecta um; não foi escolhido.
- **Posição absoluta em pixels de tela:** quebra com DPI, resolução e troca de layout;
  não foi escolhida.

## 5. Desenho

### Configuração e domínio

- `MonitorChoice` (`primary` ou `specific { device }`), com `#[serde(default)]` no campo
  `TrayConfig.monitor` (padrão `Primary`).
- `TrayConfig.positions: BTreeMap<String, i32>` (vazio por padrão), com distância em DIP
  para a esquerda da posição encostada à bandeja; valores aceitos `0..=10000`.
- `Config::validate` rejeita `Specific` com dispositivo vazio ou maior que 128 caracteres
  e chaves/valores inválidos em `positions` (`ConfigError::InvalidMonitor` e
  `InvalidTrayPosition`).
- `MonitorInfo { device, label, primary }` no domínio, enviado em `AppSnapshot.monitors`.
- `resolve_monitor_device(choice, monitors) -> Option<String>`: para `Primary`, o monitor
  principal; para `Specific`, o dispositivo escolhido se detectado, senão o principal.
- `UiCommand::SetMonitor { monitor: MonitorChoice }`; `validate_command` altera só
  `candidate.tray.monitor`.

### Windows: monitores, barras e probe

- Novo módulo `platform/monitor.rs`: enumera monitores com `EnumDisplayMonitors` +
  `GetMonitorInfoW(MONITORINFOEXW)` (dispositivo = `szDevice`, rótulo
  `Monitor N · LxA (principal)`); resolve a barra de tarefas do monitor escolhido
  (`Shell_TrayWnd` no principal, `Shell_SecondaryTrayWnd` nos demais) por
  `MonitorFromWindow` + `szDevice`; fallback para a barra principal.
- O probe recebe o HWND da barra escolhida (`ProbeHandle::set_taskbar`); para de usar
  `FindWindowW("Shell_TrayWnd")` fixo. A classificação UIA existente já aceita a barra
  secundária (medido nesta máquina: `SystemTrayIcon` presente, sem `TrayNotifyWnd`).
- O host resolve a barra alvo na configuração, no `TaskbarCreated`, no timer de 1 s e em
  `WM_DISPLAYCHANGE`; troca a barra adotada e o filho da faixa, zera histerese como hoje,
  e envia `TaskbarEvent::DisplayChanged` quando o alvo ou a lista de monitores muda.

### Colocação e arrasto

- `place_with_offset(input, full, compact, bar_height, scale, offset_dip)`: a borda
  direita base é `tray_left - margem - round(offset_dip * scale)`, limitada para a faixa
  caber entre `buttons_right + folga` e a bandeja; conflitos com `occupied` continuam
  empurrando para a esquerda. `place` vira chamada com offset 0.
- `drag_gap_dip(input, size, desired_left, scale) -> Option<i32>`: dado o left desejado,
  devolve a distância em DIP mais próxima que mantém a faixa dentro do vão livre e sem
  cruzar `occupied` com folga.
- No host, `WM_LBUTTONDOWN` guarda o ponto inicial e captura o mouse; movimento acima do
  limiar (`ceil(4 * scale)`) vira arrasto, atualiza o offset local e reavalia a colocação
  ao vivo; abaixo do limiar, `WM_LBUTTONUP` continua sendo clique de segmento. Ao soltar,
  o host atualiza sua cópia local e envia `TaskbarEvent::PositionChanged { monitor, gap_dip }`.
- `TaskbarEvent::ResetPositionRequested` (menu "Redefinir posição") faz o host zerar o
  offset local e emitir `PositionChanged { gap_dip: 0 }`.
- O coordenador grava a nova distância pelo fluxo normal de save em background
  (`candidate.tray.positions`), sem comando do painel.

### Interface

- **Sistema → Posição dos indicadores:** novo grupo "Monitor" com "Principal" e um botão
  por monitor detectado; seleção pendente desabilita o grupo (`ControlKey::Monitor`).
  Se a escolha é um monitor ausente, "Principal" aparece selecionado e um texto
  secundário avisa que a faixa está usando o monitor principal.
- Texto secundário existente continua; o menu de contexto da faixa ganha
  "Redefinir posição".

## 6. Restrições

- Sem dependências novas; `windows` 0.101 já habilitado cobre GDI/User32.
- Processo principal continua sem UIA na thread da barra: enumeração de monitores usa
  Win32 GDI básico.
- Textos em pt-BR; acessibilidade via `Role::RadioGroup`/`RadioButton` e setas como os
  grupos existentes.
- Alto Contraste e temas claro/escuro usam só tokens da paleta.
- Orçamento de memória/CPU do processo principal continua o de `docs/PERF.md`; sem
  threads novas.
