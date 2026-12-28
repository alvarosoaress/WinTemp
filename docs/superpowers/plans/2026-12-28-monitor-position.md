# Monitor e posição da faixa — Plano de Implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** permitir arrastar a faixa com o mouse ao longo da barra, salvar a distância por monitor e escolher em qual monitor a faixa aparece.

**Architecture:** `Config.tray` guarda `MonitorChoice` (principal ou dispositivo `\\.\DISPLAYn`) e um mapa de distâncias em DIP por dispositivo. O host resolve o monitor para a barra de tarefas certa (`Shell_TrayWnd`/`Shell_SecondaryTrayWnd`), o probe mede essa barra e a colocação pura recebe o offset. O arrasto reusa a mesma colocação e salva pelo coordenador; a UI recebe a lista de monitores no snapshot.

**Tech Stack:** Rust 2024, `serde`, `monitor-core`, Win32/Direct2D (`crates/app`), GPUI 0.3.0 (`crates/ui`).

**Spec:** `docs/superpowers/specs/2026-12-28-monitor-position-design.md`

## Global Constraints

- `Config.schema_version` continua 1; `tray.monitor`, `tray.positions` e `AppSnapshot.monitors` são aditivos com `#[serde(default)]`.
- Sem dependências novas; `windows` 0.101 e features já habilitadas bastam.
- Textos da interface em pt-BR; grupos com `Role::RadioGroup`/`RadioButton`, foco visível e navegação por setas.
- A thread da barra continua sem UIA, rede, driver ou disco; enumeração de monitores usa só GDI/User32.
- Distâncias em DIP, `0..=10000`; `0` = encostada à bandeja (posição atual). `place` sem offset mantém o comportamento atual.
- Fallback de monitor ausente: usar o principal, sem apagar a escolha salva.
- Rodar `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` e `cargo test --workspace` ao fechar cada tarefa; commits em Conventional Commits só com arquivos da tarefa.

## Review Focus

1. **Monitor escolhido sumiu:** a faixa cai no principal e volta ao monitor quando ele reaparece; a escolha em `Config` não é apagada. Teste em `config.rs` (`resolve_monitor_device`) e backend (`on_taskbar_event`/snapshot).
2. **Offset salvo com DPI/resolução diferente:** a faixa continua visível, limitada entre botões e bandeja, sem cruzar `occupied`. Testes de `place_with_offset` e `drag_gap_dip` em `placement.rs`.
3. **Clique x arrasto:** mover menos que `ceil(4 * scale)` px é clique e abre a aba; passar do limiar move e não emite `SegmentClicked`. Testes de `DragTracker` e `drag_gap_dip`.
4. **Arrasto não escapa do vão:** botões, bandeja e widgets ocupados limitam a posição; soltar e "Redefinir posição" salvam `gap_dip` correto (inclusive 0). Testes de `drag_gap_dip`, menu em `strip.rs` e backend `PositionChanged`.
5. **Comando de monitor pendente:** só o grupo "Monitor" fica desabilitado enquanto salva; a lista reflete os monitores do snapshot e indica fallback quando o monitor escolhido está ausente. Testes de `monitor_options`/`monitor_missing` em `system.rs`.

---

### Task 1: Configuração e domínio de monitor

**Files:**
- Modify: `crates/core/src/domain.rs`
- Modify: `crates/core/src/config.rs`

**Interfaces:**
- Consumes: `Config`, `TrayConfig`, `ConfigError`, `IconConfig` existentes.
- Produces:
  - `domain::MonitorInfo { device: String, label: String, primary: bool }` (`Debug, Clone, PartialEq, Eq, Serialize, Deserialize`).
  - `config::MonitorChoice { Primary, Specific { device: String } }` (`Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize`; `Default = Primary`; `#[serde(tag = "type", rename_all = "snake_case")]`).
  - `config::MAX_MONITOR_DEVICE_LEN: usize = 128`, `config::MAX_POSITION_DIP: i32 = 10_000`.
  - `TrayConfig.monitor: MonitorChoice`, `TrayConfig.positions: BTreeMap<String, i32>`.
  - `config::resolve_monitor_device(choice: &MonitorChoice, monitors: &[MonitorInfo]) -> Option<String>`.
  - `ConfigError::InvalidMonitor` e `ConfigError::InvalidTrayPosition`.

- [ ] **Step 1: Escrever testes de domínio e configuração**

Em `domain.rs`, adicionar teste que faz roundtrip de `MonitorInfo` e confirma campos `device`, `label`, `primary`.

Em `config.rs`, adicionar testes:
- `Config::default().tray.monitor == MonitorChoice::Primary` e `positions.is_empty()`.
- `serde_json::to_value`: `MonitorChoice::Primary` vira `"primary"`; `Specific { device: "\\\\.\\DISPLAY2" }` vira `{"type":"specific","device":"\\\\.\\DISPLAY2"}`; roundtrip preserva a variante.
- `validate` aceita `Specific { device: "\\\\.\\DISPLAY1" }`; rejeita device vazio, só espaços, com caractere de controle, com 129 caracteres e posição `-1`/`10001`; aceita posições `0`, `240` e `10000` e chave vazia rejeitada.
- JSON antigo `{"theme":"dark"}` carrega `monitor == Primary` e `positions.is_empty()`; JSON com `"tray":{"monitor":{"type":"specific","device":"\\\\.\\DISPLAY2"},"positions":{"\\\\.\\DISPLAY2":240}}` faz roundtrip.
- `resolve_monitor_device`:
  - monitores `[DISPLAY1 principal, DISPLAY2]`: `Primary -> Some(DISPLAY1)`; `Specific(DISPLAY2) -> Some(DISPLAY2)`; `Specific(DISPLAY9) -> Some(DISPLAY1)`; lista vazia -> `None`.

- [ ] **Step 2: Rodar os testes para ver falhar**

Run: `cargo test -p monitor-core --lib config::tests::` e `cargo test -p monitor-core --lib domain::tests::`
Expected: FAIL de compilação por ausência de `MonitorInfo`, `MonitorChoice`, campos e função.

- [ ] **Step 3: Implementar**

Em `domain.rs`: declarar `MonitorInfo` com derives de serde.

Em `config.rs`:
- Importar `std::collections::BTreeMap` e `crate::domain::MonitorInfo`.
- Declarar `MonitorChoice` com `#[serde(tag = "type", rename_all = "snake_case")]` e `Default`.
- Adicionar os dois campos a `TrayConfig` (o `#[serde(default)]` do struct já cobre configs antigas; derive `Default` continua valendo).
- Em `Config::validate`, validar `tray.monitor` e cada entrada de `tray.positions`: dispositivo/chave não vazios, sem caracteres de controle, `chars().count() <= MAX_MONITOR_DEVICE_LEN` (e sem espaços nas pontas para `Specific`), distância em `0..=MAX_POSITION_DIP`.
- Implementar `resolve_monitor_device`: `Primary` busca `m.primary`; `Specific` busca `m.device == device`, senão cai no principal.
- Adicionar variantes e mensagens em `ConfigError`/`Display`.

- [ ] **Step 4: Rodar os testes para ver passar**

Run: `cargo test -p monitor-core --lib`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/core/src/domain.rs crates/core/src/config.rs
git commit -m "feat(core): add monitor choice and tray position config"
```

---

### Task 2: Colocação com offset e arrasto puro

**Files:**
- Modify: `crates/app/src/platform/taskbar/placement.rs`
- Test: testes `#[cfg(test)]` no mesmo arquivo

**Interfaces:**
- Consumes: `PlacementInput`, `Placement`, `Size`, `Orientation`, `place`, `MAX_SNAPSHOT_AGE_MS`.
- Produces:
  - `pub fn place_with_offset(input: &PlacementInput, full: Size, compact: Size, bar_height: i32, scale: f32, offset_dip: i32) -> Placement`
  - `place(input, full, compact, bar_height, scale)` passa a delegar para `place_with_offset(..., 0)`.
  - `pub fn drag_gap_dip(input: &PlacementInput, size: Size, desired_left: i32, scale: f32) -> Option<i32>`
  - `pub struct DragTracker` com:
    - `pub fn new(start_x: i32, start_y: i32, start_left: i32, scale: f32) -> Self`
    - `pub fn update(&mut self, x: i32, y: i32) -> bool`
    - `pub fn is_dragging(&self) -> bool`
    - `pub fn desired_left(&self, x: i32) -> i32`

- [ ] **Step 1: Escrever testes de colocação e arrasto**

Usar os auxiliares `input()`, `full()`, `compact()`, `BAR_HEIGHT`, `TRAY_LEFT` já existentes em `placement.rs`.

Testes de `place_with_offset`:
- `offset_zero_matches_place` para `full()`/`compact()`.
- `offset_moves_left_by_dip_scaled_up`: `offset_dip = 40`, escala 1.0 -> `x == 1930 - 40 == 1890`, `y == 2`, `mode == Full`.
- `offset_scales_with_dpi`: escala 1.5, `offset_dip = 20` -> `offset_px = 30`, `x == 2139 - 30 - 210 == 1899`.
- `excess_offset_clamps_to_left_limit`: `offset_dip = 10000` -> `right = min_right = 1419 + 210`, `x == 1419`, `mode == Full` (visível, não Hidden).
- `offset_conflict_with_widget_pushes_left`: `occupied = [(1800, 1900)]`, `offset_dip = 40` -> `x == 1800 - 4 - 210 == 1586`.
- `offset_with_occupied_push_past_buttons_falls_to_compact`: mesma configuração do teste existente de conflito que atravessa botões, com `offset_dip` válido, resultado `Compact` quando o completo não cabe.

Testes de `drag_gap_dip`:
- `drag_gap_clamps_between_buttons_and_tray`: `full()`; `desired_left = 1700` -> `Some(230)` (`1930 - 1700`); `desired_left = 100` -> `Some(511)` (`1930 - 1419`); `desired_left = 2500` -> `Some(0)`.
- `drag_gap_avoids_occupied_with_gap`: `occupied = [(1800, 1900)]`; `desired_left = 1600` -> `Some(1930 - 1586)` = `Some(344)` (intervalo proibido `[1587, 1903]`, escolhe 1586); `desired_left = 1920` -> `Some(1930 - 1920)` = `Some(10)` (escolhe 1920 no intervalo `[1904, 1930]`).
- `drag_gap_rounds_to_dip`: escala 1.5, `desired_left = 1899` (full 210) -> gap_px `= 2139 - 210 - 1899 = 30`, `Some(20)`.
- `drag_gap_none_for_vertical_or_stale_or_no_room`: orientação vertical -> `None`; `snapshot_age_ms = 4001` -> `None`; `buttons_right = 2000` -> `None`.
- `drag_tie_chooses_smaller_left`: `occupied = [(1800, 1900)]`, `desired_left = 1745`; intervalos livres `[1419, 1586]` e `[1904, 1930]`, ambos a 159 px do desejado; escolhe `left = 1586` e devolve `Some(344)`.

Testes de `DragTracker`:
- `drag_tracker_threshold_is_four_dip_scaled_up`: escala 1.0; `update(103, 0)` = false, `update(104, 0)` = true; escala 1.5 limiar 6 px.
- `drag_tracker_desired_left_adds_delta`: `new(500, 10, 1930, 1.0)`, `desired_left(460) == 1890`.

- [ ] **Step 2: Rodar os testes para ver falhar**

Run: `cargo test -p monitor-de-barra --lib platform::taskbar::placement::tests::`
Expected: FAIL de compilação por ausência das funções/tipo.

- [ ] **Step 3: Implementar**

- `place_with_offset`: mesma lógica de `place`, mas por tamanho calcula `offset_px = (offset_dip.max(0) as f32 * scale).round() as i32`, `anchor_right = tray_left - margin`, `min_right = left_limit + size.width`; se `min_right > anchor_right` continua para o próximo tamanho; `right = (anchor_right - offset_px).clamp(min_right, anchor_right)`; chama `place_size` existente.
- `drag_gap_dip`: valida snapshot/orientação/tamanho; calcula `margin`, `button_gap`, `block_gap`, `anchor_right`, `left_limit`, `max_left = anchor_right - size.width`; se `max_left < left_limit` devolve `None`. Parte de `allowed = [(left_limit, max_left)]` e subtrai, para cada `occupied (start, end)` com `start < end`, o intervalo inteiro proibido `[start - block_gap - size.width + 1, end + block_gap - 1]`. Escolhe o `left` permitido mais próximo de `desired_left` (desempate pelo menor `left`), converte `gap_px = (anchor_right - size.width - left).max(0)` e devolve `(gap_px as f32 / scale).round() as i32` (`>= 0`).
- `DragTracker`: guarda `start_x`, `start_y`, `start_left`, `threshold_px = ((4.0 * scale).ceil() as i32).max(1)`, `dragging`; `update` marca `dragging` quando `|x - start_x| >= threshold_px || |y - start_y| >= threshold_px` e devolve o estado; `desired_left(x) = start_left.saturating_add(x.saturating_sub(start_x))`.

- [ ] **Step 4: Rodar os testes para ver passar**

Run: `cargo test -p monitor-de-barra --lib platform::taskbar::placement::tests::`
Expected: PASS (testes antigos de `place` continuam passando).

- [ ] **Step 5: Commit**

```bash
git add crates/app/src/platform/taskbar/placement.rs
git commit -m "feat(taskbar): add offset placement and drag math"
```

---

### Task 3: Monitores, barra alvo, probe e host

**Files:**
- Create: `crates/app/src/platform/monitor.rs`
- Modify: `crates/app/src/platform/mod.rs`
- Modify: `crates/app/src/platform/taskbar/mod.rs`
- Modify: `crates/app/src/platform/taskbar/probe.rs`
- Modify: `crates/app/src/platform/taskbar/host.rs`
- Test: `#[cfg(test)]` em `monitor.rs` e testes existentes de `probe.rs`/`host.rs`/`strip.rs`

**Interfaces:**
- Consumes: `MonitorChoice`, `MonitorInfo`, `resolve_monitor_device`, `place_with_offset`, `Config`/`TrayConfig`, `ProbeHandle`, `TaskbarHandle`.
- Produces:
  - `platform::monitor`:
    - `pub fn monitor_number(device: &str) -> Option<u32>`
    - `pub fn monitor_label(device: &str, width: i32, height: i32, primary: bool) -> String`
    - `pub fn enumerate_monitors() -> Vec<MonitorInfo>`
    - `pub fn pick_taskbar(target_device: &str, candidates: &[(isize, String)]) -> Option<isize>`
    - `pub fn taskbar_device(taskbar: HWND) -> Option<String>`
    - `pub struct TaskbarTarget { pub hwnd: HWND, pub device: String }`
    - `pub fn resolve_taskbar(choice: &MonitorChoice) -> Option<TaskbarTarget>`
  - `taskbar::TaskbarPlacement { pub monitor: MonitorChoice, pub positions: BTreeMap<String, i32> }` com `Debug, Clone, PartialEq, Eq, Default` e `impl From<&TrayConfig> for TaskbarPlacement`.
  - `TaskbarHandle::set_placement(&self, placement: TaskbarPlacement)` e `HostCommand::SetPlacement(TaskbarPlacement)`.
  - `ProbeHandle::set_taskbar(&self, taskbar: Option<isize>)`; worker mede o HWND definido, sem `FindWindowW("Shell_TrayWnd")`.

- [ ] **Step 1: Escrever testes puros de monitor**

Em `monitor.rs`:
- `monitor_number("\\\\.\\DISPLAY12") == Some(12)`; `monitor_number("DISPLAY") == None`; `monitor_number("\\\\.\\DISPLAY0") == Some(0)`.
- `monitor_label("\\\\.\\DISPLAY1", 2560, 1440, true) == "Monitor 1 · 2560×1440 (principal)"`; sem primary `== "Monitor 1 · 2560×1440"`; device sem número `== "Monitor · 1920×1080"`.
- `pick_taskbar`: candidatos `[(10, DISPLAY1), (20, DISPLAY2), (30, DISPLAY2)]`, alvo `DISPLAY2` -> `Some(20)` (primeiro); alvo ausente -> `None`; lista vazia -> `None`.

- [ ] **Step 2: Rodar os testes para ver falhar**

Run: `cargo test -p monitor-de-barra --lib platform::monitor::tests::`
Expected: FAIL de compilação por ausência do módulo.

- [ ] **Step 3: Implementar enumeração e resolução Win32**

Em `platform/monitor.rs`:
- `monitor_number`: dígitos ASCII no fim do device, `parse::<u32>().ok()`.
- `monitor_label`: usa `monitor_number`; formato exato `"Monitor {n} · {width}×{height}{sufixo}"`, sufixo `" (principal)"` quando `primary`; sem número usa `"Monitor · ..."`.
- `enumerate_monitors`: `EnumDisplayMonitors(None, None, Some(monitor_proc), LPARAM(&mut vec))`; no callback `MONITORINFOEXW::default()` com `monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32`, `GetMonitorInfoW(hmonitor, &mut info.monitorInfo as *mut MONITORINFO)`; device = `szDevice` até NUL; primary = `dwFlags & MONITORINFOF_PRIMARY.0 != 0`; tamanho de `rcMonitor`; ordena por `(monitor_number.unwrap_or(u32::MAX), device)`.
- `taskbar_device`: `MonitorFromWindow(taskbar, MONITOR_DEFAULTTONEAREST)` + `GetMonitorInfoW` `MONITORINFOEXW`, devolve `szDevice`.
- `resolve_taskbar(choice)`: enumera monitores, `resolve_monitor_device(choice, &monitors)?`, enumera janelas top-level visíveis com classe `Shell_TrayWnd` ou `Shell_SecondaryTrayWnd` (`EnumWindows` + `GetClassNameW` + `IsWindowVisible`), monta `(hwnd.0 as isize, taskbar_device(hwnd))`, `pick_taskbar`; se não achar, usa `strip::find_taskbar()`; devolve `TaskbarTarget { hwnd, device }` com `device = taskbar_device(hwnd).unwrap_or(device)`.
- Exportar `pub mod monitor;` em `platform/mod.rs`.
- Testes não-Win32 só chamam funções puras.

- [ ] **Step 4: Ajustar probe e host para barra alvo**

Em `taskbar/mod.rs`: declarar `TaskbarPlacement` e `From<&TrayConfig>`.

Em `probe.rs`:
- `ProbeState` ganha `taskbar: Option<isize>` (inicial `None`).
- `ProbeHandle::set_taskbar(&self, taskbar: Option<isize>)`: se mudou, guarda e incrementa `generation` + `notify_all`.
- No worker, após acordar: lê `stop` e `taskbar` juntos sob o lock; se houver `Some(raw)` e `raw != 0`, chama `take_snapshot(&uia, HWND(raw as *mut c_void))`; sem taskbar, não emite snapshot.
- `take_snapshot(uia, taskbar: HWND)` remove `find_taskbar()` e a exigência de `TrayNotifyWnd` (barra secundária não tem esse filho); valida `IsWindow(Some(taskbar))`, resto igual (`snapshot.taskbar = taskbar.0 as isize`).
- Remover `find_taskbar`/`has_descendant_class`/`DescendantSearch` se ficarem sem uso.

Em `taskbar/host.rs`:
- Adicionar `HostCommand::SetPlacement(TaskbarPlacement)`; `TaskbarHandle::set_placement`.
- `HostState` ganha `placement_settings: TaskbarPlacement`, `target_device: Option<String>`, `last_geometry: Option<GeometrySnapshot>`.
- No arranque, resolver alvo inicial via `monitor::resolve_taskbar(&MonitorChoice::Primary)` (fallback `strip::find_taskbar()` para HWND e `None` para device) e preencher `taskbar`/`target_device`; após `spawn_probe`, chamar `probe.set_taskbar(state.taskbar.map(|h| h.0 as isize))`.
- `drain_commands`: `SetPlacement(placement) => self.apply_placement(placement)`.
- `fn apply_placement(&mut self, placement: TaskbarPlacement)`: se igual, retorna; guarda, chama `validate_taskbar_and_strip()`, depois `evaluate(now)`.
- `fn effective_offset_dip(&self) -> i32`: `target_device` + `placement_settings.positions.get(device).copied().unwrap_or(0)`.
- `compute_candidate`: no início `self.last_geometry = None`; quando snapshot da barra atual está fresco, guarda `self.last_geometry = Some(snapshot.clone())`; chama `place_with_offset(&input, full, compact, bar_height, self.scale, self.effective_offset_dip())`.
- `validate_taskbar_and_strip(&mut self) -> bool`: resolve `monitor::resolve_taskbar(&self.placement_settings.monitor)`; se HWND ou device diferente de `self.taskbar`/`self.target_device`, chama `adopt_taskbar(live, device)` e devolve `true`; senão faz a checagem existente de vida/parent da faixa e devolve `false`.
- `adopt_taskbar(&mut self, new_taskbar: Option<HWND>, device: Option<String>)`: atualiza `target_device`, `probe.set_taskbar(...)`, reset de geometria/snapshot/placement/gate como hoje.
- `on_taskbar_created`: resolve `monitor::resolve_taskbar(&self.placement_settings.monitor)` e chama `adopt_taskbar(hwnd, device)` (fallback `strip::find_taskbar`).
- `on_tick`: chama `validate_taskbar_and_strip();` e `evaluate` como hoje (o retorno `bool` será usado na Task 5).
- `strip.rs` continua com `find_taskbar` como fallback do principal.

- [ ] **Step 5: Rodar testes e checagens**

Run: `cargo test -p monitor-de-barra --lib` e `cargo clippy -p monitor-de-barra --all-targets -- -D warnings`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/app/src/platform/monitor.rs crates/app/src/platform/mod.rs crates/app/src/platform/taskbar/mod.rs crates/app/src/platform/taskbar/probe.rs crates/app/src/platform/taskbar/host.rs
git commit -m "feat(taskbar): target selected monitor taskbar and apply saved offset"
```

---

### Task 4: Snapshot, comando e backend de monitor

**Files:**
- Modify: `crates/core/src/ui_ipc.rs`
- Modify: `crates/app/src/state.rs`
- Modify: `crates/app/src/backend.rs`
- Modify: `crates/ui/src/view_model.rs`
- Modify: `crates/app/src/platform/taskbar/mod.rs` (variante `TaskbarEvent::DisplayChanged`)
- Modify: `crates/app/src/platform/taskbar/strip.rs` (teste de variantes)
- Test: `#[cfg(test)]` nos arquivos

**Interfaces:**
- Consumes: `MonitorChoice`, `MonitorInfo`, `TaskbarPlacement`, `BackendPorts`, `TaskbarHandle::set_placement`, `monitor::enumerate_monitors`.
- Produces:
  - `AppSnapshot.monitors: Vec<MonitorInfo>`.
  - `UiCommand::SetMonitor { monitor: MonitorChoice }`.
  - `AppSnapshotInput.monitors: &'a [MonitorInfo]` e `build_snapshot` copia para `AppSnapshot`.
  - `BackendPorts::monitors(&mut self) -> Vec<MonitorInfo>` e `BackendPorts::taskbar_set_placement(&mut self, placement: TaskbarPlacement)`.
  - `ControlKey::Monitor`; `control_key(UiCommand::SetMonitor { .. }) == ControlKey::Monitor`.
  - `TaskbarEvent::DisplayChanged`.

- [ ] **Step 1: Escrever testes**

Em `ui_ipc.rs`:
- `sample_snapshot_for_tests` ganha `monitors: Vec::new()`; teste de roundtrip do protocolo inclui `UiCommand::SetMonitor { monitor: MonitorChoice::Specific { device: "\\\\.\\DISPLAY2".to_string() } }` e confirma `AppSnapshot.monitors` serializado/volatilizado.
- Em `state.rs`:
  - `set_monitor_command_updates_tray_and_snapshot_monitors`: com monitores `[DISPLAY1 principal, DISPLAY2]`, `validate_command(..., &UiCommand::SetMonitor { monitor: Specific(DISPLAY2) }, ...)` devolve `ConfigChange::Config` com `tray.monitor == Specific(DISPLAY2)`; `build_snapshot` com `AppSnapshotInput { monitors: &monitors, ... }` devolve `snapshot.monitors == monitores`.
  - Ajustar `AppSnapshotInput` existente nos testes para `monitors: &[]`.
- Em `backend.rs`:
  - `boot_sends_placement_and_snapshot_lists_monitors`: `MockPorts.monitors = vec![DISPLAY1 principal, DISPLAY2]`; após `boot`, `ports.taskbar_placements` contém `TaskbarPlacement { monitor: Primary, positions: {} }` e `coordinator.snapshot().monitors == mock.monitors`.
  - `set_monitor_command_saves_and_pushes_placement`: conectar painel; enviar `SetMonitor { Specific(DISPLAY2) }`; confirmar `ports.saves` com `tray.monitor` novo; simular `SaveResult Ok`; confirmar `ports.taskbar_placements.last()` com `monitor == Specific(DISPLAY2)` e resposta `UiValue::None`.
  - `display_changed_event_republishes_snapshot`: após `boot`, alterar `ports.monitors` para dois monitores; `BackendEvent::Taskbar(TaskbarEvent::DisplayChanged)`; `coordinator.snapshot().monitors` atualizado.
- Em `view_model.rs`: teste `control_key_maps_set_monitor`.

- [ ] **Step 2: Rodar para ver falhar**

Run: `cargo test -p monitor-core --lib ui_ipc::tests::` e `cargo test -p monitor-de-barra --lib backend::tests::`
Expected: FAIL de compilação.

- [ ] **Step 3: Implementar**

- `ui_ipc.rs`: importar `MonitorChoice` e `MonitorInfo`; adicionar `SetMonitor` a `UiCommand`; `monitors: Vec<MonitorInfo>` a `AppSnapshot` com `#[serde(default)]` (retrocompatível); atualizar `sample_snapshot_for_tests`.
- `view_model.rs`: `ControlKey::Monitor` e braço em `control_key`.
- `state.rs`: `AppSnapshotInput.monitors`; `build_snapshot` copia; `validate_command` para `SetMonitor` com `validate_candidate` alterando `candidate.tray.monitor = monitor.clone()`; ajustar os `build_snapshot` dos testes com `monitors: &[]` (ou lista).
- `taskbar/mod.rs`: adicionar `DisplayChanged` a `TaskbarEvent`; atualizar teste de variantes em `strip.rs`.
- `backend.rs`:
  - Importar `MonitorChoice`, `MonitorInfo`, `TaskbarPlacement`.
  - `Coordinator.monitors: Vec<MonitorInfo>` iniciado vazio.
  - `boot`: `self.monitors = ports.monitors();` e `ports.taskbar_set_placement((&self.config.tray).into());` antes de `publish`.
  - `publish`: `self.monitors = ports.monitors();` antes de montar snapshot; `snapshot()` passa `monitors: &self.monitors`.
  - `apply_config_effects`: se `old.tray.monitor != self.config.tray.monitor || old.tray.positions != self.config.tray.positions`, chama `ports.taskbar_set_placement((&self.config.tray).into())`.
  - `on_taskbar_event`: `TaskbarEvent::DisplayChanged => self.publish(ports)`; demais braços existentes.
  - `RealPorts::monitors` -> `crate::platform::monitor::enumerate_monitors()`; `RealPorts::taskbar_set_placement` -> `self.taskbar.set_placement(placement)`.
  - `MockPorts`: campos `monitors: Vec<MonitorInfo>` e `taskbar_placements: Vec<TaskbarPlacement>`; implementar os dois métodos da trait (monitors clona; taskbar_placements empurra).

- [ ] **Step 4: Rodar testes**

Run: `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/core/src/ui_ipc.rs crates/app/src/state.rs crates/app/src/backend.rs crates/ui/src/view_model.rs crates/app/src/platform/taskbar/mod.rs crates/app/src/platform/taskbar/strip.rs
git commit -m "feat(backend): expose monitors in snapshot and wire monitor selection"
```

---

### Task 5: Arrasto no host, menu e persistência da posição

**Files:**
- Modify: `crates/app/src/platform/taskbar/mod.rs`
- Modify: `crates/app/src/platform/taskbar/strip.rs`
- Modify: `crates/app/src/platform/taskbar/host.rs`
- Modify: `crates/app/src/backend.rs`
- Test: `#[cfg(test)]` nesses arquivos

**Interfaces:**
- Consumes: `DragTracker`, `drag_gap_dip`, `place_with_offset`, `TaskbarPlacement`, `MonitorInfo`, `TrayConfig.positions`.
- Produces:
  - `TaskbarEvent` deixa de ser `Copy`, ganha:
    - `PositionChanged { monitor: String, gap_dip: i32 }`
    - `ResetPositionRequested`
    - `DisplayChanged` (já da Task 4)
  - `MENU_RESET_POSITION: usize = 4`; `menu_event(MENU_RESET_POSITION) == Some(TaskbarEvent::ResetPositionRequested)`.
  - Host envia `PositionChanged` ao soltar arrasto ou redefinir posição; backend salva `tray.positions[monitor] = gap_dip`.

- [ ] **Step 1: Escrever testes**

Em `strip.rs`:
- `menu_items_map_to_backend_events`: `menu_event(4) == Some(TaskbarEvent::ResetPositionRequested)`; `menu_event(5) == None`.
- `menu_labels_match_plan_in_pt_br`: IDs `1,2,3,4`; `MENU_LABELS == ["Abrir configurações", "Atualizar agora", "Sair", "Redefinir posição"]`.
- `taskbar_event_variants_are_comparable`: incluir `PositionChanged { monitor: "\\\\.\\DISPLAY2".into(), gap_dip: 240 }`, `ResetPositionRequested`, `DisplayChanged` e comparar igualdade/desigualdade.

Em `backend.rs`:
- `position_changed_saves_gap_per_monitor`: conectar painel; enviar `BackendEvent::Taskbar(TaskbarEvent::PositionChanged { monitor: "\\\\.\\DISPLAY2".into(), gap_dip: 240 })`; `ports.saves.last()` tem `tray.positions["\\\\.\\DISPLAY2"] == 240`; simular `SaveResult Ok`; `coordinator.config.tray.positions[...] == 240`; `ports.taskbar_placements.last()` contém a posição; snapshot `config.tray.positions` atualizado.
- `position_changed_rejects_negative_or_too_large_gap`: `gap_dip = -1` e `10001` não geram `Save` novo.
- `position_changed_after_pending_save_uses_latest_candidate`: dois eventos antes do primeiro `SaveResult` produzem candidatos encadeados; último vence depois dos saves.
- `reset_position_requested_is_host_only_or_zero` — se `ResetPositionRequested` chegar ao backend, não altera config nem cria save (o host converte em `PositionChanged { gap_dip: 0 }`).

- [ ] **Step 2: Rodar para ver falhar**

Run: `cargo test -p monitor-de-barra --lib backend::tests::position_changed` e `cargo test -p monitor-de-barra --lib platform::taskbar::strip::tests::`
Expected: FAIL de compilação por variantes/campos ausentes.

- [ ] **Step 3: Implementar host e strip**

Em `taskbar/mod.rs`:
- `TaskbarEvent` deriva `Debug, Clone, PartialEq, Eq` (sem `Copy`), adiciona `PositionChanged { monitor: String, gap_dip: i32 }` e `ResetPositionRequested`.
- Se algum teste/código precisar copiar `TaskbarEvent`, ajustar para `clone()`.

Em `strip.rs`:
- `MENU_RESET_POSITION = 4`; `MENU_LABELS` de 4 itens; em `show_context_menu`, adicionar item "Redefinir posição" (id 4) antes de "Sair"; `menu_event` mapeia `MENU_RESET_POSITION` para `ResetPositionRequested`.

Em `host.rs`:
- Constantes `WM_LBUTTONDOWN = 0x0201`, `WM_CAPTURECHANGED = 0x0215`.
- `HostState` ganha `drag: Option<DragTracker>` e `drag_gap_dip: Option<i32>`.
- `effective_offset_dip`: se `drag_gap_dip` é `Some(gap)`, usa `gap`; senão `target_device` + `placement_settings.positions`.
- `handle_strip_message`: remover `let _ = wparam;`; adicionar braços `WM_LBUTTONDOWN => state.on_left_button_down(hwnd, lparam)`, `WM_CAPTURECHANGED => state.on_capture_changed()`, passar `hwnd` para `on_left_button_up(hwnd, lparam)` e `on_mouse_move`.
- `on_left_button_down`: ignora se suspenso/Hidden/sem placement; converte `lparam` para ponto cliente da barra somando `placement.x/y`; `SetCapture(hwnd)`; `drag = Some(DragTracker::new(px, py, placement.x, scale))`; `drag_gap_dip = None`; `clear_hover()`; `hide_tip()`.
- `on_mouse_move`: se `drag` existe, ler cursor em coordenada cliente da barra com `GetCursorPos` + `ScreenToClient(taskbar)`; `tracker.update(cx, cy)`; se ainda não arrasta, retorna (sem hover); se arrasta, `desired_left = tracker.desired_left(cx)`, tamanho = `Size { width: placement.width, height: placement.height }` do placement atual, `drag_gap_dip = drag_gap_dip(last_geometry, size, desired_left, scale)` (se `Some`), chama `evaluate(now)` e retorna. Sem drag, segue o hover atual.
- `on_capture_changed`: se `drag.take().is_some()`, limpa `drag_gap_dip` e chama `evaluate(now)`.
- `on_left_button_up(hwnd, lparam)`: tira `drag`; se havia `drag`: `ReleaseCapture`; se `tracker.is_dragging()`: pega `gap = drag_gap_dip.take().unwrap_or(0)`; com `target_device` clonado, grava `placement_settings.positions.insert(device.clone(), gap)`; envia `PositionChanged { monitor: device, gap_dip: gap }`; `evaluate(now)`; retorna sem emitir clique. Senão é clique: limpa drag e executa hit-test atual.
- `reset_position(&mut self)`: com `target_device` clonado, grava `positions[device] = 0`, limpa `drag_gap_dip`, `evaluate(now)`, envia `PositionChanged { monitor: device, gap_dip: 0 }`.
- Tratamento do menu em `handle_strip_message`: se evento retornado for `ResetPositionRequested`, chamar `state.reset_position()` em vez de `send_event`; os demais seguem iguais.
- `WM_DISPLAYCHANGE` em `host_proc`: chamar `state.on_display_change()`.
- `on_display_change(&mut self)`: limpa `measured`, marca `dirty`, chama `validate_taskbar_and_strip()`, se não suspenso `evaluate(now)`, envia `TaskbarEvent::DisplayChanged`.
- `on_tick`: se `validate_taskbar_and_strip()` devolveu `true`, envia `DisplayChanged`; depois `evaluate`.
- `apply_placement`: além de atualizar settings e revalidar, limpa `drag`/`drag_gap_dip` antes de reavaliar.

Em `backend.rs`:
- `on_taskbar_event`:
  - `TaskbarEvent::PositionChanged { monitor, gap_dip }`: ignora se `gap_dip < 0`; pega base do último `pending_saves` ou `self.config`; clona candidato; insere `candidate.tray.positions.insert(monitor, gap_dip)`; se `candidate.validate().is_ok()`, `enqueue_background_save(candidate, ports)`.
  - `TaskbarEvent::ResetPositionRequested => {}` (host converte antes).
  - `TaskbarEvent::DisplayChanged => self.publish(ports)` (já da Task 4; manter).

- [ ] **Step 4: Rodar testes e checagens**

Run: `cargo test --workspace` e `cargo clippy --workspace --all-targets -- -D warnings`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/app/src/platform/taskbar/mod.rs crates/app/src/platform/taskbar/strip.rs crates/app/src/platform/taskbar/host.rs crates/app/src/backend.rs
git commit -m "feat(taskbar): drag strip and persist per-monitor offset"
```

---

### Task 6: Seletor de monitor na aba Sistema

**Files:**
- Modify: `crates/ui/src/views/system.rs`
- Test: `#[cfg(test)]` no mesmo arquivo

**Interfaces:**
- Consumes: `MonitorChoice`, `MonitorInfo`, `AppSnapshot.monitors`, `UiCommand::SetMonitor`, `ControlKey::Monitor`.
- Produces:
  - Em `system.rs`, auxiliares puros:
    - `struct MonitorOption { key: String, label: String, selected: bool, command: UiCommand }`
    - `fn monitor_options(choice: &MonitorChoice, monitors: &[MonitorInfo]) -> Vec<MonitorOption>`
    - `fn monitor_missing(choice: &MonitorChoice, monitors: &[MonitorInfo]) -> bool`
  - Grupo segmentado "Monitor" no cartão "Posição dos indicadores", acima do grupo de posição (barra/bandeja).

- [ ] **Step 1: Escrever testes**

Em `system.rs`:
- `monitor_options_lists_primary_and_detected_monitors`:
  - monitores `[DISPLAY1 "Monitor 1 · 2560×1440 (principal)", DISPLAY2 "Monitor 2 · 1920×1080"]`.
  - escolha `Primary`: opções `[("primary", "Principal", true, SetMonitor{Primary}), ("device-0", "Monitor 1 · 2560×1440 (principal)", false, SetMonitor{Specific(DISPLAY1)}), ("device-1", "Monitor 2 · 1920×1080", false, SetMonitor{Specific(DISPLAY2)})]`.
  - escolha `Specific(DISPLAY2)`: `selected` muda para `[false, false, true]`.
- `monitor_missing_flags_absent_specific_monitor`: `Specific("\\\\.\\DISPLAY9")` com lista `[DISPLAY1, DISPLAY2]` -> `true`; `Specific(DISPLAY2)` -> `false`; `Primary` -> `false`.

- [ ] **Step 2: Rodar para ver falhar**

Run: `cargo test -p monitor-de-barra-ui --lib views::system::tests::monitor_`
Expected: FAIL de compilação por ausência dos auxiliares.

- [ ] **Step 3: Implementar**

Em `system.rs`:
- Importar `MonitorChoice`, `MonitorInfo` e `resolve_monitor_device` (este último só se usar; fallback visual vem de `monitor_missing`).
- Implementar `monitor_options`: primeira opção `primary`/"Principal" com `SetMonitor { monitor: MonitorChoice::Primary }`; depois, para `(index, monitor)` em `monitors.iter().enumerate()`, key `format!("device-{index}")`, label `monitor.label`, comando `SetMonitor { monitor: MonitorChoice::Specific { device: monitor.device.clone() } }`; `selected` compara com a escolha atual.
- `monitor_missing(choice, monitors)`: `true` somente se `choice` é `Specific { device }` e nenhum monitor tem `device` igual.
- No cartão "Posição dos indicadores" (dentro de `render`):
  - Antes do grupo de posição atual, montar `monitor_group` com `segmented_card(..., "Monitor", opts, monitor_disabled, "monitor")`, onde `monitor_disabled = app.view.is_pending(&ControlKey::Monitor)`.
  - Exibir um rótulo "Monitor" acima do grupo (mesmo estilo 14 px/`FontWeight::MEDIUM` de `icon_segmented_card`) e um separador depois.
  - Se `monitor_missing(&snapshot.config.tray.monitor, &snapshot.monitors)`, adicionar texto secundário: `"O monitor escolhido não está conectado; a faixa está no monitor principal."`
  - Adicionar texto secundário de ajuda no cartão: `"Arraste a faixa na barra para mudar a posição; clique direito nela para redefinir."`
  - Manter os grupos existentes de posição, fallback e o aviso do menu ^ da bandeja.

- [ ] **Step 4: Rodar testes e checagens**

Run: `cargo test -p monitor-de-barra-ui --lib` e `cargo clippy --workspace --all-targets -- -D warnings`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/ui/src/views/system.rs
git commit -m "feat(ui): add monitor selector to system settings"
```

---

### Task 7: Documentação e verificação final da feature

**Files:**
- Modify: `README.md`
- Modify: `docs/ARCHITECTURE.md`
- Modify: `docs/PRIVACY.md`
- Modify: `docs/TESTING.md` (se houver seção de limitações/pendências de monitores)

**Interfaces:**
- Consumes: comportamento implementado nas Tasks 1–6.
- Produces: documentação coerente com monitor selecionável, arrasto e nova configuração.

- [ ] **Step 1: Atualizar documentação**

- `README.md`: em "O que faz", descrever o seletor de monitor e o arrasto ("segure e arraste a faixa; solte para salvar; clique direito → Redefinir posição"); em "Primeira execução" ou painel, mencionar **Sistema → Posição dos indicadores → Monitor**; remover de "Limitações conhecidas" a frase que diz que monitores secundários ficam fora da v1, mantendo barra vertical/Start11/ARM64 fora do escopo; mencionar que a escolha de monitor cai no principal se o monitor sumir.
- `docs/ARCHITECTURE.md`: atualizar seção "Colocação, histerese e fallback" com `MonitorChoice`, `TrayConfig.positions` em DIP, resolução da barra (`Shell_TrayWnd`/`Shell_SecondaryTrayWnd`), `ProbeHandle::set_taskbar`, `place_with_offset`, `drag_gap_dip`, `DragTracker`, `WM_LBUTTONDOWN`/captura, `PositionChanged`/"Redefinir posição" e `DisplayChanged`; atualizar privacidade/config seção de configuração.
- `docs/PRIVACY.md`: na linha do `config.json`, incluir monitor escolhido (`primary`/`specific` com nome do dispositivo, ex. `\\.\DISPLAY2`) e distâncias por monitor em DIP; nada sai do computador.
- `docs/TESTING.md`: se listar "monitores secundários" como pendência/fora de escopo, atualizar para refletir o novo comportamento e registrar validação manual necessária com 2+ monitores e DPI diferente.

- [ ] **Step 2: Verificar referências desatualizadas**

Run: `rg -n "monitores secundários|monitor principal|Shell_Secondary|Posição dos indicadores" README.md docs/ARCHITECTURE.md docs/PRIVACY.md docs/TESTING.md`
Expected: nenhuma afirmação de que a faixa só existe no monitor principal ou que monitores secundários estão fora da v1.

- [ ] **Step 3: Rodar checagens finais**

Run: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add README.md docs/ARCHITECTURE.md docs/PRIVACY.md docs/TESTING.md
git commit -m "docs: document monitor selection and strip dragging"
```
