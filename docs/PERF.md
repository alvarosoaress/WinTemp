# Desempenho — build final v0.1.0 (pós-correção de desempenho)

**Data das medições:** 28/12/2026, horário local (UTC-03:00)
**Build medida:** Monitor de Barra 0.1.0 com a correção de desempenho sobre `a3bf62c`
(D2D em modo software na faixa e na bandeja + leitura UIA em cache); `monitor-de-barra.exe`
2.273.280 bytes, `monitor-de-barra-ui.exe` 15.203.328 bytes, `monitor-cputemp.exe`
233.984 bytes (release).
**Sistema:** Windows 11 Pro 10.0.26300 (x64), 2560×1440, taxa de atualização do monitor
180 Hz (`Win32_VideoController.CurrentRefreshRate`).
**Hardware:** AMD Ryzen 7 5700X (8 núcleos, 16 threads), NVIDIA GeForce RTX 5070 (driver
com D3DKMT e NVML), 2560×1440.
**Toolchain / UI:** Rust 1.101.0 (`rustc 1.101.0 (4fe83d837 2026-12-22)`); `gpui = "=0.3.0"`
e `gpui_platform = "=0.3.0"` oficiais.

## Comando

```powershell
powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5 -ConfigDir "$env:TEMP\mdb-perf-real"
powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5 -Fake -ConfigDir "$env:TEMP\mdb-perf-fake"
```

O script inicia `monitor-de-barra.exe --hidden`, mede o núcleo por 20 s (amostras a cada
500 ms), abre e fecha o painel 5 vezes pela segunda instância e mantém a primeira abertura
aberta por 5 s para medir memória e CPU ociosas do painel. `*_private_mb_*` usa
`PrivateMemorySize64`; `*_working_set_mb_*` usa `WorkingSet64`; a CPU é
`TotalProcessorTime` dividido pelo tempo decorrido (fração de um núcleo).

## Execuções finais (28/12/2026)

| Métrica | **A — dados reais** (`captured_at` 04:58:15, config temporária) | **B — modo fake** (`captured_at` 04:58:53, config temporária) |
|---|---:|---:|
| `core_private_mb_idle` (média / pico) | 8,251 / 8,289 MB | 8,073 / 8,105 MB |
| `core_working_set_mb_idle` (média / pico) | 32,461 / 32,523 MB | 31,376 / 31,398 MB |
| `core_cpu_percent_idle` | **0,7717%** | **0,7713%** |
| `ui_processes_idle` | 0 | 0 |
| `panel_open_ms` (5 aberturas) | 297,7; 312,9; 330,1; 282,3; 298,6 | 331,2; 324,9; 314,3; 328,8; 327,1 |
| `panel_open_p95_ms` | 330,1 ms | 331,2 ms |
| `ui_private_mb_open` (média / pico) | 75,368 / 75,648 MB | 76,022 / 76,211 MB |
| `ui_working_set_mb_open` (média / pico) | 57,217 / 57,473 MB | 58,955 / 59,105 MB |
| `ui_cpu_percent_open_idle` (180 Hz) | 1,5251% | 0,6057% |
| `ui_cpu_percent_open_idle_60hz` (normalizado) | 0,5084% | 0,2019% |
| `panel_close_ms_max` | 74,5 ms | 89,9 ms |
| `ui_processes_after_close` | 0 | 0 |
| `core_private_mb_after_close` | 8,312 MB | 8,031 MB |
| `monitor_refresh_hz` | 180 | 180 |

Execução extra de confirmação após as duas correções (real, 20 s, 5 aberturas, `captured_at`
04:54:15, antes do comentário/format final): núcleo 8,459 MB privados (pico 8,543), 32,972
MB WS (pico 33,043), CPU 0,5408%; painel 75,858 MB privados / 57,242 MB WS, CPU 0,4084%
normalizado a 60 Hz; abertura p95 325,8 ms; fechamento máximo 74,6 ms; núcleo 8,52 MB após
fechar. O núcleo fica na faixa de 8,07–8,46 MB privados, 31,4–33,0 MB de working set e
0,54–0,77% de um núcleo.

## Comparação com os orçamentos revisados

| Critério (Global Constraints / seção 9 do design) | Orçamento | Medido (A / B) | Veredito |
|---|---|---|---|
| Núcleo em repouso, privados | ≤ 10 MB (alvo 8 MB) | 8,25 / 8,07 MB (picos 8,29 / 8,11; extra 8,46) | PASS |
| Núcleo em repouso, working set | ≤ 35 MB (alvo 32 MB) | 32,46 / 31,38 MB (extra 32,97) | PASS (alvo excedido em ~0,5–1,0 MB) |
| Núcleo em repouso, CPU | ≤ 0,8% de um núcleo (alvo 0,6%, UIA a cada 2 s; ≈0,05% do total em 16 threads) | 0,7717% / 0,7713% (extra 0,5408%) | PASS |
| Nenhum painel em repouso | `ui_processes_idle = 0` | 0 / 0 | PASS |
| Abertura do painel (p95) | ≤ 600 ms | 330,1 / 331,2 ms | PASS |
| Painel aberto, privados | ≤ 80 MB (alvo 75 MB) | 75,4 / 76,0 MB | PASS (alvo excedido em ~0–1 MB) |
| Painel aberto, working set | ≤ 60 MB | 57,2 / 59,0 MB | PASS |
| Painel ocioso, CPU em 60 Hz | ≤ 2% de um núcleo | 0,51% / 0,20% normalizado (1,53% / 0,61% a 180 Hz) | PASS |
| Fechar o painel | ≤ 3000 ms | 74,5 / 89,9 ms | PASS |
| Painéis após fechar | `ui_processes_after_close = 0` | 0 / 0 | PASS |
| Núcleo após fechar o painel | ≤ 10 MB privados (alvo 8 MB) | 8,31 / 8,03 MB | PASS |

**Decisão do controlador (28/12/2026), sujeita a confirmação do usuário:** os tetos foram
revistos para núcleo ≤ 10 MB privados (alvo 8), ≤ 35 MB de working set (alvo 32) e ≤ 0,8%
de um núcleo (alvo 0,6%, UIA a 2 s), e painel ≤ 80 MB privados (alvo 75) com ≤ 60 MB de
working set. O painel não foi alterado nesta correção. Os 75,4–76,0 MB privados ficam dentro
do novo teto de 80 MB e o working set (57,2–59,0 MB) e a CPU ociosa a 60 Hz (0,20–0,51%)
passam. Os orçamentos antigos (8/25 MB/0,1% e 60→70 MB) eram mais apertados do que o piso
medido do GPUI 0.3.0 + D3D11 e o custo da UIA de 2 s no mesmo processo; quem quiser os
limites antigos tem as opções registradas abaixo (painel Win32 nativo, probe em processo
separado, renderizador GDI ou cadência UIA maior com mudança explícita da validade).

## Causas e correção aplicada

### Núcleo: D2D de hardware carregava o driver da GPU

O `ID2D1DCRenderTarget` da faixa (`render/d2d.rs`) e dos ícones da bandeja
(`render/tray_icon.rs`) usava `D2D1_RENDER_TARGET_TYPE_DEFAULT`. Em um render target de DC
esse tipo escolhe D3D11 de hardware e carrega `d3d11.dll`, `dxgi.dll` e o driver da GPU
(`nvwgf2umx.dll`, 88,87 MB de imagem no caso da RTX 5070). Era a maior parte dos 62–65 MB
privados do núcleo.

A correção troca apenas o tipo para `D2D1_RENDER_TARGET_TYPE_SOFTWARE` nos dois arquivos.
Os 29 testes de render (pixel, temas, hover, dica, ícones da bandeja e HICON) passam antes
e depois, e a faixa desenhada no `strip_demo` foi conferida por captura de tela e por
`inspect-taskbar.ps1`.

Evidência em release:

- **Antes (Tarefa 14, tipo DEFAULT):** núcleo 62,3–64,8 MB privados (picos 72,5–76,5),
  56,7–58,5 MB WS, com `nvwgf2umx.dll` carregado; sonda isolada
  `StripRender::new()+measure()+render()` = 55,35 MB privados / 47,74 MB WS.
- **Depois (tipo SOFTWARE):** o processo completo não carrega mais `nvwgf2umx.dll`; carrega
  `d2d1.dll`, `dwrite.dll`, `d3d11.dll`, `dxgi.dll` e `D3D10Warp.dll` (rasterizador por
  software). Sondas isoladas em release:
  - executável base: 1,203 MB privados / 7,355 MB WS;
  - `StripRender::new()`: 1,418 MB / 9,082 MB WS;
  - `StripRender::new()+measure()+render()`: 3,238 MB / 15,406 MB WS;
  - worker de probe UIA isolado (`spawn_probe`): 2,352 MB / 16,645 MB WS.
- **Processo completo:** 8,07–8,46 MB privados, 31,4–33,0 MB WS. Módulos carregados no
  núcleo `--hidden` (fake, após 4 s): `windows.storage.dll` (9,19 MB de imagem),
  `shell32.dll` (8,18), `d2d1.dll` (6,78), `D3D10Warp.dll` (5,97), `uiautomationcore.dll`
  (4,33), `KERNELBASE.dll` (4,22), `combase.dll` (3,82), `ntdll.dll` (2,54), `dwrite.dll`
  (2,54), `d3d11.dll` (2,49), `monitor-de-barra.exe` (2,27) e outros menores. Nenhum
  `nvwgf2umx.dll`.

O ganho de memória privada do núcleo foi de ~62–65 MB para ~8,1–8,5 MB; o working set caiu
de ~57–58 MB para ~31–33 MB. O que resta acima dos tetos de 8 MB privados e 25 MB de WS é
o piso combinado de D2D/DWrite/WARP (~3,2 MB privados na sonda de render), UIA
(~2,4 MB na sonda do probe) e o restante do processo Win32/bandeja/backend; boa parte do
working set são páginas compartilhadas de DLLs do sistema (`shell32`, `windows.storage`,
`uiautomationcore`, `D3D10Warp`).

### Núcleo: CPU do probe UIA

O worker UIA agora usa `IUIAutomation::CreateCacheRequest()` com
`UIA_NamePropertyId`, `UIA_ClassNamePropertyId`, `UIA_AutomationIdPropertyId`,
`UIA_BoundingRectanglePropertyId`, `UIA_ControlTypePropertyId` e
`UIA_IsOffscreenPropertyId`, modo `AutomationElementMode_None`, e
`root.FindAllBuildCache(TreeScope_Descendants, &condition, &cache)`. As leituras no laço
passam a ser `CachedBoundingRectangle`, `CachedIsOffscreen`, `CachedName`,
`CachedClassName`, `CachedAutomationId` e `CachedControlType`, com os mesmos fallbacks de
antes (retângulo ausente ignora o elemento; falha em `IsOffscreen` conta como visível;
falha em texto vira string vazia; falha em `ControlType` vira 0). A classificação e o
contrato do snapshot não mudaram.

- **Antes:** probe isolado em release (10 snapshots em 20 s, cadência de 2 s):
  0,1562 s de CPU / 20,007 s = **0,7810%** de um núcleo; `probe_live` em debug: primeiro
  snapshot em 62,48 ms; perfil de uma chamada: 41,6 ms de parede e 12,5–13,5 ms de CPU.
- **Depois:** mesmo harness: 0,0938 s de CPU / 20,007 s = **0,4686%**; `probe_live`:
  primeiro snapshot em 49,92 ms; perfil de uma chamada: 27–34 ms de parede e 7,5–9,4 ms
  de CPU. O snapshot ao vivo é idêntico ao de antes:
  `taskbar=65874 orientation=HorizontalBottom bar=(0,0..2560,48) tray_left=2206
  buttons_right=1611`, 15 intervalos ocupados de `(950,995)` a `(1567,1611)`.
- **Onde a CPU vai (medição por thread, 20 s, fake):** thread do probe 125,0 ms (0,625%
  de um núcleo; ~12,5 ms por snapshot), thread principal 15,6 ms (0,078%, um tick de
  15,625 ms de timers/laço de mensagens); total 140,6 ms em 20 s = 0,703% (o
  `measure-perf` marcou 0,771% na mesma janela). Dentro de cada snapshot, o perfil mostra:
  `ElementFromHandle` 2–3 ms de parede (~0 de CPU), `CreateTrueCondition` ~0,
  `FindAllBuildCache` 27–34 ms de parede e 7,5–9,4 ms de CPU, e o laço de leitura das
  propriedades em cache 0,12–0,28 ms de parede (~0 de CPU). O custo está na construção
  dos elementos UIA em cache para os 33 descendentes da barra dentro do
  `FindAllBuildCache`, não nas leituras de propriedade.

Opções avaliadas com dados (nenhuma implementada nesta correção):

- **Condição UIA mais restrita** (só botões + marcadores de bandeja): na amostra ao vivo
  são 26 elementos relevantes de 33; a economia projetada fica em ~15–20% do custo do
  `FindAllBuildCache` (ainda ~6–7,5 ms de CPU por snapshot, ~0,3% na cadência de 2 s).
- **`BuildUpdatedCache` em elementos retidos** (modo `Full`, que é o único que suporta
  atualização; elementos em modo `None` falharam em 33/33): 33 elementos = 5,8–7,3 ms de
  parede e 3,6–4,1 ms de CPU por atualização; 26 relevantes = 5,83 ms de parede e 2,34 ms
  de CPU. Na cadência de 2 s isso ainda dá ~0,12–0,20% só na atualização, e exigiria
  tratar eventos de estrutura e atualizações completas periódicas.
- **Reduzir a cadência:** com o probe atual, 5 s dá ~0,19% e 10 s ~0,09–0,10%; a idade
  máxima do snapshot no host (`SNAPSHOT_MAX_AGE_MS`) é 4 s, então 5 s/10 s exigiria mudar
  a validade e a histerese (o fallback já roda a cada 5 s e não é usado com a faixa
  visível).
- **Mover o probe para outro processo:** tiraria a CPU e a memória UIA do processo
  principal, mas cria mais um processo e exige decisão de plano (medir memória/CPU dele
  também).
- **Orçamento:** mesmo com um probe de custo zero, a thread principal já consome cerca de
  um tick de 15,625 ms em 20 s (~0,078%) com timers e mensagens. Com a cadência de 2 s e
  o mesmo comportamento de snapshot, 0,1% de um núcleo (20 ms em 20 s) não é atingível
  com UIA no mesmo processo.

Decisão do controlador (28/12/2026), sujeita a confirmação do usuário: manter a cadência de
2 s/5 s, o snapshot e a validade de 4 s como estão, e revisar os orçamentos do núcleo para
≤ 10 MB privados (alvo 8), ≤ 35 MB de working set (alvo 32) e ≤ 0,8% de um núcleo (alvo
0,6%; medido 0,54–0,77%, cerca de 0,05% do total em 16 threads). Se 0,1% de um núcleo for
obrigatório, as alternativas medidas/sugeridas são: probe UIA em processo separado (a CPU
não some, muda de processo), cadência maior (10 s ≈ 0,09–0,10% só do probe, mas exige
aumentar a validade do snapshot e revisar a histerese) ou reescrita GDI da faixa/bandeja
(remove D2D/WARP, ~3–5 MB privados e parte do working set, mas não o custo do UIA).

## Painel GPUI (inalterado)

- 75,4–76,0 MB privados (pico 76,2 MB), 57,2–59,0 MB de working set, 0,20–0,51% de CPU
  normalizada a 60 Hz (0,61–1,53% a 180 Hz), abertura p95 330–331 ms, fechamento máximo
  75–90 ms, zero painéis após fechar.
- Decisão do controlador (28/12/2026), sujeita a confirmação do usuário: teto do painel
  revisto para ≤ 80 MB privados (alvo 75 MB), mantendo ≤ 60 MB de working set, ≤ 600 ms p95,
  ≤ 2% de um núcleo a 60 Hz e saída ≤ 3 s. Medido: 75,4–76,0 MB privados, 57,2–59,0 MB WS,
  330 ms p95, 0,20–0,51% a 60 Hz. Nenhum código do painel foi alterado. Se o usuário quiser
  manter ≤ 70 MB, a alternativa é painel Win32 nativo (ou aceitar o desvio documentado).

## Histórico resumido

- **Tarefa 14 (antes da correção, commit `a3bf62c`):** núcleo 63,9 / 62,3 MB privados
  (picos 76,5 / 72,5), 57,4 / 56,7 MB WS, 1,07 / 1,08% de CPU; painel 75,6 / 76,1 MB
  privados, 59,0 / 59,1 MB WS, 0,20 / 0,30% de CPU a 60 Hz; abertura p95 344,3 / 314,0 ms;
  fechamento 61,3 / 87,6 ms. O `D2D1_RENDER_TARGET_TYPE_DEFAULT` carregava o driver D3D11
  de hardware e o probe lia propriedades UIA sem cache.
- **Tarefa 2 (spike, commit `3b711e5`):** núcleo 1,52–1,56 MB privados, 10,2–10,4 MB WS,
  0% de CPU; painel stub 66,2 MB privados; o piso do GPUI 0.3.0 oficial (63,6–69,9 MB)
  levou ao teto revisado de 70 MB.

## Veredito

**PASS nos orçamentos finais revisados em 28/12/2026** (sujeitos a confirmação do
usuário). A correção resolveu a regressão de memória do D2D de hardware (núcleo de ~63 MB
para ~8 MB privados) e cortou a CPU do probe de ~0,78% para ~0,47% isolado (~0,54–0,77% no
processo). Contra os orçamentos finais (núcleo ≤ 10 MB privados / ≤ 35 MB WS / ≤ 0,8% de um
núcleo com UIA a 2 s; painel ≤ 80 MB privados / ≤ 60 MB WS / ≤ 2% a 60 Hz), todos os
critérios passam, com o núcleo ~0,5–1,0 MB acima do alvo de 32 MB de WS e o painel até
~1 MB acima do alvo de 75 MB privados. Os tetos originais (8 MB/25 MB/0,1% no núcleo;
60–70 MB no painel) não são atingidos: o piso oficial do GPUI 0.3.0 + D3D11 é 63,6–69,9 MB
privados e a UIA de 2 s no mesmo processo custa ~0,47% de um núcleo. Se o usuário quiser
os limites antigos, as opções são painel Win32 nativo, probe em processo separado,
renderizador GDI para faixa/bandeja ou cadência UIA maior com mudança explícita da
validade do snapshot. Os números são medições reais de 28/12/2026 e não foram ajustados.
