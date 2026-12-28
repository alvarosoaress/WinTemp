# Opções de ícones — Plano de Implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** permitir escolher ícones alternativos ou nenhum ícone para GPU, CPU e clima, aplicados na faixa, na prévia, nas listas do painel, no cartão de clima e na bandeja.

**Architecture:** a escolha vive em `Config.icons`; o coordenador resolve o glifo efetivo em `IndicatorView.icon`; a faixa e a bandeja continuam consumindo o snapshot. A UI ganha uma seção Sistema → Ícones com grupos segmentados e reflete o mesmo `IconConfig` no painel.

**Tech Stack:** Rust 2024, `serde`, `monitor-core`, Win32/Direct2D (`crates/app`), GPUI 0.3.0 (`crates/ui`).

**Spec:** `docs/superpowers/specs/2026-12-28-icon-options-design.md`

## Global Constraints

- `Config.schema_version` continua 1; `icons` é aditivo e usa `#[serde(default)]`.
- Sem dependências novas; sem HTML, CSS, JavaScript ou npm no painel.
- Textos da interface em pt-BR; opções agrupadas com `Role::RadioGroup`/`RadioButton`, foco visível e navegação por setas.
- Ícones 16×16, `currentColor`, sem emoji; SVGs do painel e primitivas D2D devem representar o mesmo desenho.
- Sem ícone: segmento sem caixa de glifo nem espaço ícone-texto; largura cai `ICON_SIZE_DIP + ICON_TEXT_GAP_DIP` (20 DIP) por segmento.
- Padrão preservado: GPU Placa, CPU Processador, clima Padrão.
- Rodar `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` e `cargo test --workspace` ao fechar cada tarefa; commits em Conventional Commits só com arquivos da tarefa.

## Review Focus

1. **Configuração antiga sem `icons`:** precisa carregar com os três padrões e continuar salvando sem corromper; teste em `config.rs` e `config_store.rs`.
2. **Ícone nenhum em todos os pontos:** faixa, prévia, lista de indicadores, cartão de clima e bandeja numérica não podem reservar espaço nem desenhar glifo fantasma; teste de layout, D2D, bandeja e UI.
3. **Mistura de ícones por segmento:** cada segmento usa seu próprio `IndicatorView.icon`; um `None` no meio não desloca texto nem hit-test dos vizinhos.
4. **Clima sem ícone:** o cartão da aba Clima e a linha de clima omitem o SVG, mas condição, temperatura e status continuam visíveis.
5. **Comando pendente:** clicar duas vezes em uma opção de ícone não envia comando duplicado; só o grupo pendente fica desabilitado.

---

### Task 1: Configuração, domínio, IPC e snapshot

**Files:**
- Modify: `crates/core/src/config.rs`
- Modify: `crates/core/src/domain.rs`
- Modify: `crates/core/src/ui_ipc.rs`
- Modify: `crates/app/src/state.rs`
- Test: testes `#[cfg(test)]` nos mesmos arquivos

**Interfaces:**
- Consumes: `IconKind`, `IndicatorKind`, `WeatherIcon`, `Config`, `UiCommand` existentes.
- Produces:
  - `GpuIconChoice { Card, Fan, Thermometer, None }`, `CpuIconChoice { Processor, Circuit, Thermometer, None }`, `WeatherIconChoice { Standard, None }`, todos `Copy`, `Default`, `Serialize`, `Deserialize` em `snake_case`.
  - `IconConfig { gpu: GpuIconChoice, cpu: CpuIconChoice, weather: WeatherIconChoice }` com `IconConfig::indicator_icon(self, kind: IndicatorKind, weather: WeatherIcon) -> IconKind`.
  - `Config.icons: IconConfig`.
  - `IconKind` ganha `GpuFan`, `CpuCircuit`, `Thermometer`, `None`.
  - `UiCommand::SetGpuIcon { icon: GpuIconChoice }`, `UiCommand::SetCpuIcon { icon: CpuIconChoice }`, `UiCommand::SetWeatherIcon { mode: WeatherIconChoice }`.

- [ ] **Step 1: Escrever testes de configuração e domínio**

Em `config.rs`, adicionar testes que exigem:
- `Config::default().icons` = `IconConfig { gpu: GpuIconChoice::Card, cpu: CpuIconChoice::Processor, weather: WeatherIconChoice::Standard }`.
- `IconConfig::indicator_icon` mapeia GPU (`Card`→`Gpu`, `Fan`→`GpuFan`, `Thermometer`→`Thermometer`, `None`→`None`), CPU (`Processor`→`Cpu`, `Circuit`→`CpuCircuit`, `Thermometer`→`Thermometer`, `None`→`None`) e clima (`Standard`→`Weather(icon)`, `None`→`IconKind::None`).
- JSON com `"icons":{"gpu":"fan","cpu":"circuit","weather":"none"}` faz roundtrip; JSON sem `icons` usa os padrões.

Em `domain.rs`, adicionar teste de serialização dos novos `IconKind` (`"gpu_fan"`, `"cpu_circuit"`, `"thermometer"`, `"none"`).

Em `state.rs`, adicionar teste `icon_commands_change_snapshot_icons_and_keep_defaults`:
- `SetGpuIcon { icon: GpuIconChoice::Fan }`, `SetCpuIcon { icon: CpuIconChoice::Circuit }` e `SetWeatherIcon { mode: WeatherIconChoice::None }` viram `ConfigChange::Config` e, em `build_snapshot`, os indicadores visíveis recebem `IconKind::GpuFan`, `IconKind::CpuCircuit` e `IconKind::None`.
- `Thermometer` em GPU e CPU resulta em `IconKind::Thermometer` nos dois segmentos.
- Config padrão continua gerando `IconKind::Gpu`, `IconKind::Cpu` e `IconKind::Weather(ClearDay)`.

- [ ] **Step 2: Rodar os testes para ver falhar**

Run: `cargo test -p monitor-core --lib config::tests::` e `cargo test -p monitor-de-barra --lib state::tests::icon_commands`
Expected: FAIL de compilação por ausência dos tipos/campos/variantes.

- [ ] **Step 3: Implementar configuração, domínio, IPC e snapshot**

Em `config.rs`:
- Declarar `IconConfig` e os três enums com `#[serde(rename_all = "snake_case")]` e `Default` nos padrões aprovados.
- Adicionar `pub icons: IconConfig` em `Config` e no `Default`.
- Implementar `IconConfig::indicator_icon` conforme o mapeamento acima.

Em `domain.rs`, adicionar variantes a `IconKind` mantendo `Gpu` e `Cpu` como padrões.

Em `ui_ipc.rs`, adicionar os três comandos com campos `icon`/`icon`/`mode`, importar os tipos de `crate::config` e incluir os comandos no teste `full_protocol_roundtrips_every_client_and_server_message`.

Em `state.rs`:
- Em `build_snapshot`, passar `input.config.icons` para `sensor_indicator` e `weather_indicator`.
- `sensor_indicator(kind, state, icons)` usa `icons.indicator_icon(kind, WeatherIcon::Unknown)`.
- `weather_indicator(view, icons)` usa `icons.indicator_icon(IndicatorKind::Weather, view.icon)`.
- Em `validate_command`, tratar os três comandos com `validate_candidate`, alterando `candidate.icons.{gpu,cpu,weather}`.
- Ajustar chamadas existentes de `weather_indicator` nos testes para passar `IconConfig::default()` (ou `&config.icons`).

- [ ] **Step 4: Rodar os testes para ver passar**

Run: `cargo test -p monitor-core --lib` e `cargo test -p monitor-de-barra --lib state::tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/core/src/config.rs crates/core/src/domain.rs crates/core/src/ui_ipc.rs crates/app/src/state.rs
git commit -m "feat(core): add configurable indicator icon choices"
```

---

### Task 2: Primitivas D2D, SVGs, layout sem ícone, D2D e bandeja

**Files:**
- Modify: `crates/app/src/render/icons.rs`
- Modify: `crates/app/src/render/strip_view.rs`
- Modify: `crates/app/src/render/d2d.rs`
- Modify: `crates/app/src/render/tray_icon.rs`
- Create: `crates/ui/assets/icons/gpu-fan.svg`, `crates/ui/assets/icons/cpu-circuit.svg`, `crates/ui/assets/icons/thermometer.svg`
- Modify: `crates/ui/src/assets.rs`
- Test: testes `#[cfg(test)]` em `icons.rs`, `strip_view.rs`, `d2d.rs`, `tray_icon.rs`, `assets.rs`

**Interfaces:**
- Consumes: `IconKind` da Tarefa 1.
- Produces:
  - `icons::thermometer_icon() -> Vec<IconPrimitive>`.
  - `icons::primitives(IconKind::None) -> Vec::new()`.
  - `assets::icon_kind_path(IconKind) -> Option<&'static str>`; `None` para `IconKind::None`.
  - `StripLayout` com `SegmentLayout.icon` de largura zero e `text_x` deslocado só por `SEGMENT_PADDING_X_DIP` quando não há ícone.

- [ ] **Step 1: Escrever testes de renderização e assets**

Em `icons.rs`:
- `every_icon_is_non_empty_and_fits_the_16_dip_box` passa a listar os 18 ícones desenháveis (2 GPU + 1 ventoinha + 1 CPU + 1 circuito + termômetro + 13 clima) e um teste separado afirma `primitives(IconKind::None).is_empty()`.
- Testes de assinatura: `GpuFan` tem círculo externo e hub; `CpuCircuit` tem 4 círculos de contato; `Thermometer` tem bulbo preenchido e haste.
- `every_icon_has_a_distinct_drawing` inclui os novos.

Em `strip_view.rs`:
- Teste `no_icon_removes_glyph_space_and_shrinks_segment`: com `gpu("45°", Ok)` e `icon: IconKind::None` em `PlacementMode::Full`, largura = 61 px (6+49+6), `icon` tem largura 0, `text_x = 10`, `rect = (4, 0, 65, 32)`; o mesmo segmento com `IconKind::Gpu` tem 81 px (20 px a mais). Em `Compact`, largura = 33 px (6+21+6).
- Teste `mixed_none_icon_keeps_neighbors_geometry`: GPU com ícone, CPU sem ícone, clima com ícone; `full.hit_test` continua mapeando cada segmento e o texto da CPU começa em `rect.0 + 6`.

Em `d2d.rs`: teste `no_icon_renders_narrower_and_keeps_text_pixels` com os três segmentos sem ícone: largura menor que o modelo padrão, bytes com alfa > 0 e hit-test preservado.

Em `tray_icon.rs`: teste `none_icon_numeric_centers_larger_text`; comparar o retângulo alfa do texto sem glifo com `IconKind::Gpu` e garantir que o centro vertical fica a até 2 px do centro do ícone e que há pixels visíveis.

Em `assets.rs`: atualizar `embeds_every_icon_as_svg` para 23 nomes e testar `icon_kind_path(IconKind::None) == None` e caminhos dos três novos ícones.

- [ ] **Step 2: Rodar os testes para ver falhar**

Run: `cargo test -p monitor-de-barra --lib render::` e `cargo test -p monitor-de-barra-ui --lib assets::`
Expected: FAIL por ausência das variantes, funções e SVGs.

- [ ] **Step 3: Implementar ícones e renderização**

Em `icons.rs`:
- Mover `thermometer_glyph` de `tray_icon.rs` para `pub fn thermometer_icon()` em `icons.rs` (mesmas primitivas).
- Implementar `gpu_fan_icon()`: anel externo, hub preenchido e 4 pás preenchidas dentro de 16×16.
- Implementar `cpu_circuit_icon()`: quadrado central, núcleo preenchido e 4 trilhas diagonais terminando em 4 contatos circulares vazados.
- `primitives`: `GpuFan => gpu_fan_icon()`, `CpuCircuit => cpu_circuit_icon()`, `Thermometer => thermometer_icon()`, `None => vec![]`.
- `all_icons()` inclui os novos desenháveis, sem `None`.

Criar os três SVGs com `viewBox="0 0 16 16"`, `fill="none"`, `stroke="currentColor"`, `stroke-width="1.5"`, `stroke-linecap="round"`, `stroke-linejoin="round"`, espelhando os desenhos das primitivas.

Em `tray_icon.rs`: `render_single_icon` usa `icons::thermometer_icon()`; em `render_pixels`, se `glyph.is_empty()`, não desenha glifo, usa fonte `size_f * 0.62` e centraliza verticalmente em `size_f * 0.50`; com glifo, mantém o comportamento atual. Ajustar o encolhimento horizontal para ambos os casos.

Em `strip_view.rs`: calcular `has_icon = view.icon != IconKind::None`; `text_offset_dip` e `segment_width_dip` descontam `ICON_SIZE_DIP + ICON_TEXT_GAP_DIP` quando `!has_icon`; `icon_size` vira 0 no layout do segmento sem ícone.

Em `d2d.rs`: nenhuma mudança obrigatória além de garantir que o loop de primitivas vazias não desenha; se necessário, pular o bloco de ícone quando `segment.icon_kind == IconKind::None`.

Em `crates/ui/src/assets.rs`: adicionar os três nomes em `ICON_NAMES` e `icon_table!`; `icon_kind_path` passa a devolver `Option<&'static str>`; remover `indicator_icon_path` sem uso.

- [ ] **Step 4: Rodar os testes para ver passar**

Run: `cargo test -p monitor-de-barra --lib render::` e `cargo test -p monitor-de-barra-ui --lib assets::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/app/src/render/icons.rs crates/app/src/render/strip_view.rs crates/app/src/render/d2d.rs crates/app/src/render/tray_icon.rs crates/ui/assets/icons/gpu-fan.svg crates/ui/assets/icons/cpu-circuit.svg crates/ui/assets/icons/thermometer.svg crates/ui/src/assets.rs
git commit -m "feat(render): support alternate icons and icon-free segments"
```

---

### Task 3: Aba Sistema → Ícones e views sem ícone

**Files:**
- Modify: `crates/ui/src/widgets/segmented.rs`
- Modify: `crates/ui/src/view_model.rs`
- Modify: `crates/ui/src/views/system.rs`
- Modify: `crates/ui/src/views/panel.rs`
- Modify: `crates/ui/src/views/climate.rs`
- Test: testes em `view_model.rs` e `views/panel.rs` quando aplicável

**Interfaces:**
- Consumes: `GpuIconChoice`, `CpuIconChoice`, `WeatherIconChoice`, `IconConfig::indicator_icon`, `UiCommand::SetGpuIcon/SetCpuIcon/SetWeatherIcon`, `assets::icon_kind_path -> Option<&str>`, `assets::weather_icon_path`.
- Produces:
  - `segmented_icon_option(id, label, icon_path: Option<&'static str>, selected, palette, focus, focused, disabled) -> Stateful<Div>` em `widgets/segmented.rs`.
  - `ControlKey::{GpuIcon, CpuIcon, WeatherIcon}`.
  - `icon_segmented_card(...)` em `views/system.rs` para renderizar um grupo com rótulo, opções com prévia e foco/setas.

- [ ] **Step 1: Escrever testes de pendência e helpers**

Em `view_model.rs`, adicionar teste:
- `note_command_sent` com `SetGpuIcon` marca `ControlKey::GpuIcon` pendente, não marca `CpuIcon`/`WeatherIcon`/`Theme`; o resultado limpa a pendência.
- Idem para `SetCpuIcon` e `SetWeatherIcon`.
- `control_key` mapeia os três comandos.

Se `views/panel.rs` precisar de helper testável para decidir o caminho do ícone, extrair `panel_icon_path(snapshot, kind) -> Option<&'static str>` e testar:
- GPU `Fan` devolve `Some("icons/gpu-fan.svg")`, CPU `Circuit` devolve `Some("icons/cpu-circuit.svg")`, clima `None` devolve `None`, clima `Standard` devolve o caminho da condição atual.
- O caminho da prévia para `IconKind::None` é `None`.

- [ ] **Step 2: Rodar os testes para ver falhar**

Run: `cargo test -p monitor-de-barra-ui --lib view_model::tests::icon_commands` e `cargo test -p monitor-de-barra-ui --lib views::panel::tests`
Expected: FAIL de compilação por ausência dos `ControlKey` e comandos.

- [ ] **Step 3: Implementar widget, aba Sistema e views**

Em `widgets/segmented.rs`: refatorar o corpo de `segmented_option` para uma função interna que aceita `icon_path: Option<&'static str>` e insere `svg().path(path).size(px(14.0)).text_color(text)` antes do rótulo quando `Some`; `segmented_option` chama com `None`; expor `segmented_icon_option` com o mesmo contrato de foco/clique do existente.

Em `view_model.rs`: adicionar `GpuIcon`, `CpuIcon`, `WeatherIcon` a `ControlKey` e mapear os três comandos em `control_key`.

Em `views/system.rs`:
- Importar `CpuIconChoice`, `GpuIconChoice`, `WeatherIconChoice`, `segmented_icon_option`, `svg`, `assets::weather_icon_path`.
- Criar helper `icon_segmented_card` que monta: rótulo 14 DIP medium, `segmented_group` com `segmented_icon_option`, `wire_command` e `wire_arrow_nav`, handles estáveis por `focus_prefix-id`, e devolve `AnyElement`.
- Após a seção Aparência, adicionar seção **Ícones** com um cartão contendo:
  - "Ícone da GPU": Placa (`icons/gpu.svg`), Ventoinha (`icons/gpu-fan.svg`), Termômetro (`icons/thermometer.svg`), Nenhum (`None`); comandos `SetGpuIcon`.
  - divisor
  - "Ícone da CPU": Processador (`icons/cpu.svg`), Circuito (`icons/cpu-circuit.svg`), Termômetro (`icons/thermometer.svg`), Nenhum (`None`); comandos `SetCpuIcon`.
  - divisor
  - "Ícones do clima": Padrão (`weather_icon_path(snapshot.weather.icon)`), Nenhum (`None`); comandos `SetWeatherIcon`.
  - texto secundário "A escolha vale para a barra, a prévia e os ícones da bandeja."
- Cada grupo usa `app.view.is_pending(&ControlKey::...)` como `disabled`; ids de opção `gpu-icon-*`, `cpu-icon-*`, `weather-icon-*`.

Em `views/panel.rs`:
- Trocar `indicator_icon_path` por `panel_icon_path(snapshot, kind) -> Option<&'static str>` usando `snapshot.config.icons.indicator_icon(kind, snapshot.weather.icon)` e `icon_kind_path`.
- Na prévia, só adicionar `svg()` quando `icon_kind_path(view.icon)` for `Some`; manter o texto sempre.
- Na linha do indicador, só adicionar o `svg()` quando o caminho existir.

Em `views/climate.rs`:
- Trocar o `svg()` fixo do cartão de clima por um condicional baseado em `icon_kind_path(snapshot.config.icons.indicator_icon(IndicatorKind::Weather, weather.icon))`; sem ícone, o texto e a temperatura continuam no cartão.

- [ ] **Step 4: Rodar os testes para ver passar**

Run: `cargo test -p monitor-de-barra-ui --lib`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/ui/src/widgets/segmented.rs crates/ui/src/view_model.rs crates/ui/src/views/system.rs crates/ui/src/views/panel.rs crates/ui/src/views/climate.rs
git commit -m "feat(ui): add icon options to system settings and views"
```

---

### Task 4: Integração do backend, documentação e validação

**Files:**
- Modify: `crates/app/src/backend.rs` (teste de integração)
- Modify: `crates/core/src/config_store.rs` (sample config e roundtrip)
- Modify: `README.md`, `docs/ARCHITECTURE.md`
- Test: `backend.rs`, `config_store.rs`

**Interfaces:**
- Consumes: tudo das Tarefas 1–3.
- Produces: comando de ícone salvo pelo coordenador e documentado; obra fechada com build e testes verdes.

- [ ] **Step 1: Escrever testes de persistência e integração**

Em `config_store.rs`: `sample_config` define `icons` diferente do padrão (por exemplo GPU `Fan`, CPU `Circuit`, clima `None`) e `saves_and_reloads_in_temp_dir` continua comparando igual; `missing_fields_take_defaults` verifica `cfg.icons == IconConfig::default()` para JSON antigo sem `icons`.

Em `backend.rs`: teste `icon_choice_commands_are_accepted_and_saved` envia os três comandos e verifica que cada `ports.saves` contém a escolha correspondente em `config.icons`, e que o snapshot publicado reflete os novos ícones.

- [ ] **Step 2: Rodar os testes para ver falhar**

Run: `cargo test -p monitor-core --lib config_store::tests::missing_fields` e `cargo test -p monitor-de-barra --lib backend::tests::icon_choice`
Expected: FAIL antes dos ajustes de fixture/teste.

- [ ] **Step 3: Ajustar fixtures, backend e documentação**

- Atualizar `sample_config` e fixtures de snapshot que precisem de `icons`.
- Atualizar README (seção “O que faz” e “Painel de configurações”) e `docs/ARCHITECTURE.md` (configuração/snapshot e renderização) com as opções de ícones.
- Garantir que `docs/superpowers/specs/2026-12-28-icon-options-design.md` e este plano fiquem versionados.

- [ ] **Step 4: Rodar a validação completa**

Run: `powershell -ExecutionPolicy Bypass -File scripts/build.ps1`
Expected: `fmt`, `clippy -D warnings`, `cargo test --workspace` e build release PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/app/src/backend.rs crates/core/src/config_store.rs README.md docs/ARCHITECTURE.md docs/superpowers
git commit -m "docs: document configurable indicator icons"
```
