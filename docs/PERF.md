# Desempenho — build final v0.1.0

**Data das medições:** 28/12/2026, horário local (UTC-03:00)
**Build medida:** Monitor de Barra 0.1.0, código de produção em `9807565` + scripts/docs
da Tarefa 14 (nenhuma alteração de produção); `monitor-de-barra.exe` 2.270.720 bytes,
`monitor-de-barra-ui.exe` 15.203.328 bytes, `monitor-cputemp.exe` 233.984 bytes (release).
**Sistema:** Windows 11 Pro 10.0.26300 (x64), 2560×1440, taxa de atualização do monitor
180 Hz (`Win32_VideoController.CurrentRefreshRate`).
**Hardware:** AMD Ryzen 7 5700X (8 núcleos, 16 threads), NVIDIA GeForce RTX 5070 (driver
com D3DKMT e NVML), 2560×1440.
**Toolchain / UI:** Rust 1.101.0 (`rustc 1.101.0 (4fe83d837 2026-12-22)`); `gpui = "=0.3.0"`
e `gpui_platform = "=0.3.0"` oficiais (árvore conferida com `cargo tree`: sem `gpui-pre`,
`gpui-component` nem forks); `fxc.exe` do Windows SDK 10.0.26100.0 localizado por
`scripts/build.ps1` (não está no `PATH`; o script exporta `GPUI_FXC_PATH`).

## Comando

```powershell
powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5 -ConfigDir "$env:TEMP\mdb-perf-real"
powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5 -Fake -ConfigDir "$env:TEMP\mdb-perf-fake"
```

O script inicia `monitor-de-barra.exe --hidden`, mede o núcleo por 20 s (amostras a cada
500 ms), abre e fecha o painel 5 vezes pela segunda instância e mantém a primeira abertura
aberta por 5 s para medir memória e CPU ociosas do painel. A abertura vai do início da
segunda instância até a janela do painel ficar visível (amostragem de 5 ms); o fechamento
vai do `WM_CLOSE` até o processo `monitor-de-barra-ui.exe` desaparecer. `*_private_mb_*`
usa `PrivateMemorySize64` (bytes privados/commit privado); `*_working_set_mb_*` usa
`WorkingSet64`; a CPU é `TotalProcessorTime` dividido pelo tempo decorrido (fração de um
núcleo), com amostras novas de `Get-Process` a cada leitura. Os campos `*_peak` e
`ui_cpu_percent_open_idle_60hz` foram acrescentados na Tarefa 14; os demais nomes são os
mesmos desde a Tarefa 2.

## Execuções finais (28/12/2026)

| Métrica | **A — dados reais** (04:29:38, config temporária) | **B — modo fake** (04:30:15, config temporária) |
|---|---:|---:|
| `core_private_mb_idle` (média / pico) | 63,909 / 76,508 MB | 62,347 / 72,516 MB |
| `core_working_set_mb_idle` (média / pico) | 57,408 / 62,824 MB | 56,746 / 61,453 MB |
| `core_cpu_percent_idle` | **1,0735%** | **1,0815%** |
| `ui_processes_idle` | 0 | 0 |
| `panel_open_ms` (5 aberturas) | 314,8; 326,6; 344,3; 307,7; 297,2 | 314,0; 313,2; 312,5; 298,2; 310,4 |
| `panel_open_p95_ms` | 344,3 ms | 314,0 ms |
| `ui_private_mb_open` (média / pico) | 75,635 / 75,730 MB | 76,137 / 76,301 MB |
| `ui_working_set_mb_open` (média / pico) | 59,034 / 59,074 MB | 59,070 / 59,195 MB |
| `ui_cpu_percent_open_idle` (180 Hz) | 0,6063% | 0,9146% |
| `ui_cpu_percent_open_idle_60hz` (normalizado) | 0,2021% | 0,3049% |
| `panel_close_ms_max` | 61,3 ms | 87,6 ms |
| `ui_processes_after_close` | 0 | 0 |
| `core_private_mb_after_close` | 60,555 MB | 59,629 MB |
| `monitor_refresh_hz` | 180 | 180 |

Execução extra de confirmação (fake, 12 s, 3 aberturas, 04:28:30): núcleo 64,763 MB
privados (pico 73,914), 58,477 MB WS (pico 62,637), CPU 0,753%; abertura p95 313,7 ms;
painel 76,026 MB privados / 58,922 MB WS, CPU 0% (abaixo da granularidade de 15,6 ms em
5 s); fechamento máximo 73,5 ms; 0 painéis após fechar; núcleo 59,82 MB após fechar.
Os valores de memória e CPU do núcleo se repetem entre execuções e modos (62–65 MB
privados, 57–58 MB WS, 0,75–1,08% de CPU).

## Comparação com os orçamentos revisados

| Critério (Global Constraints / seção 9 do design) | Orçamento | Medido (A / B) | Veredito |
|---|---|---|---|
| Núcleo em repouso, privados | ≤ 8 MB | 63,9 / 62,3 MB (picos 76,5 / 72,5) | **FAIL** (~7,8–8,0× o teto) |
| Núcleo em repouso, working set | ≤ 25 MB | 57,4 / 56,7 MB | **FAIL** (~2,3× o teto) |
| Núcleo em repouso, CPU | ≤ 0,1% de um núcleo | 1,0735% / 1,0815% | **FAIL** (~10× o teto) |
| Nenhum painel em repouso | `ui_processes_idle = 0` | 0 / 0 | PASS |
| Abertura do painel (p95) | ≤ 600 ms | 344,3 / 314,0 ms | PASS |
| Painel aberto, privados | ≤ 70 MB (alvo 65 MB) | 75,6 / 76,1 MB | **FAIL** (acima do teto em 5,6–6,1 MB) |
| Painel aberto, working set | ≤ 60 MB | 59,0 / 59,1 MB | PASS (margem de ~0,9 MB) |
| Painel ocioso, CPU em 60 Hz | ≤ 2% de um núcleo | 0,20% / 0,30% normalizado (0,61% / 0,91% a 180 Hz) | PASS |
| Fechar o painel | ≤ 3000 ms | 61,3 / 87,6 ms | PASS |
| Painéis após fechar | `ui_processes_after_close = 0` | 0 / 0 | PASS |
| Núcleo após fechar o painel | ≤ 8 MB privados | 60,6 / 59,6 MB | **FAIL** (mesmo desvio do núcleo; −3,4 a −2,7 MB vs. média ociosa) |

## Desvios medidos e evidências

O código desta entrega (Tarefa 14) é só documentação e scripts; os desvios abaixo vêm de
tarefas anteriores (Tarefas 8–12) e foram medidos, não corrigidos aqui, conforme a regra
de não alterar código de produção fora do escopo.

### Núcleo: memória e CPU acima do orçamento

- **Linha de base (Tarefa 2, commit `3b711e5`):** o mesmo processo principal, antes de
  existirem o worker UIA, a faixa D2D e os ícones de bandeja, media 1,52–1,56 MB privados,
  10,19–10,39 MB de working set e 0% de CPU em 20 s (`docs/PERF.md` da época). O orçamento
  de ≤ 8 MB / ≤ 25 MB / ≤ 0,1% foi definido sobre essa linha de base.
- **Estado atual:** 62,3–64,8 MB privados (picos de 72,5–76,5 MB durante o boot),
  56,7–58,5 MB de working set e 0,75–1,08% de um núcleo em repouso, sem painel aberto.
- **Módulos carregados no núcleo (consulta a `Process.Modules` com o app `--hidden`):**
  `uiautomationcore.dll` (4,12 MB de imagem), `UiaManager.dll` (0,86 MB), `OLEACC.dll`
  (0,46 MB), `d2d1.dll` (6,46 MB), `dwrite.dll` (2,42 MB), `d3d11.dll` (2,37 MB),
  `dxgi.dll` (1,26 MB), `combase.dll` (3,64 MB) e `winhttp.dll` (1,14 MB), entre outros.
  Nenhum desses módulos de UIA/D2D/D3D fazia parte do núcleo da Tarefa 2.
- **CPU:** o worker UIA executa um snapshot a cada 2 s (10 em 20 s). A Tarefa 8 mediu
  68,6 ms no snapshot ao vivo e a Tarefa 14 mediu 78,9 ms no teste `probe_live`; 10
  snapshots custam ~0,2–0,8 s de CPU em 20 s, ou seja, ~1% de um núcleo, mais o custo do
  restante do loop de mensagens. Em 10 s de observação manual com o app em fake, o delta
  de `TotalProcessorTime` foi 156,2 ms (1,562% de um núcleo).
- **Consequência:** os três critérios de repouso do processo principal (memória privada,
  working set e CPU) não são atendidos. O smoke e o `measure-perf` confirmam que não há
  vazamento por abertura/fechamento do painel (o núcleo volta ao mesmo patamar), mas o
  patamar em si está acima do orçamento.

### Painel: privados acima do teto revisado de 70 MB

- **Linha de base (spike da Tarefa 2, painel stub):** 66,17–66,23 MB privados, 54,3–54,9
  MB de working set, 443 ms p95 e 0,61–2,12% de CPU a 180 Hz. O spike mínimo do GPUI
  0.3.0 oficial + D3D11 sem texto, pipe ou IPC ficou em 63,6–69,9 MB privados, e por isso
  o teto foi revisto de 60 MB para 70 MB (alvo 65 MB), mantendo ≤ 60 MB de working set.
- **Painel completo:** 75,6–76,1 MB privados (pico 76,3 MB), estáveis durante os 5 s de
  ociosidade e entre as 5 aberturas, ou seja ~9,5–9,9 MB acima do stub. O working set
  ficou em 59,0–59,1 MB, dentro do teto de 60 MB por pouco menos de 1 MB. A CPU ociosa
  normalizada para 60 Hz ficou em 0,20–0,30%, bem abaixo de 2%.
- **Atribuição provável:** o painel completo acrescenta widgets próprios, layout de texto
  e fontes, os 20 SVGs embutidos, três abas e o cliente do pipe sobre o mesmo piso do
  GPUI/D3D11. Não foi feita alteração de código nem fork do GPUI nesta tarefa.

### Situação e decisão necessária

- **Painel:** o teto revisado de 70 MB privados foi ultrapassado (76 MB). Pelas Global
  Constraints, uma mudança que fura o orçamento revisado exige parar e pedir decisão ao
  usuário entre painel Win32 nativo ou outro caminho, sem fork do GPUI. A Tarefa 14
  registra o desvio; a decisão fica com o usuário/controlador.
- **Núcleo:** os orçamentos de memória e CPU do processo principal também não são
  atendidos com o worker UIA e o render D2D no mesmo processo. Opções para avaliação
  futura: mover o probe UIA para um processo auxiliar, reduzir o custo/frequência do
  probe, ou revisar os orçamentos do núcleo com o usuário. Nada disso foi decidido aqui.

## Histórico resumido do spike (Tarefa 2, commit `3b711e5`)

- Build de 28/12/2026, Windows 11 build 26300, Ryzen 7 5700X, RTX 5070, 2560×1440 a
  180 Hz, Rust 1.101.0, release.
- Resultado representativo (00:05:01): núcleo 1,54 MB privados / 10,38 MB WS / 0% CPU;
  `ui_processes_idle = 0`; abertura p95 442,8 ms; painel 66,225 MB privados / 54,862 MB WS;
  CPU 0,6136% a 180 Hz; fechamento máximo 69,4 ms; 0 painéis após fechar; 1,504 MB após
  fechar. Em cinco execuções: p95 de abertura 298–443 ms, privados do painel 66,17–66,23 MB.
- O gate original de 60 MB privados falhou (66,2 MB); a decisão registrada em `progress.md`
  e no plano foi aceitar o piso do GPUI 0.3.0 oficial e revisar o orçamento para ≤ 70 MB
  privados (alvo 65 MB), mantendo ≤ 60 MB de working set, com CPU avaliada a 60 Hz e taxa
  nativa registrada.
- O `rust-toolchain.toml` foi fixado em 1.101.0 porque `gpui-macros` 0.3.0 usa
  `str::trim_prefix`. O `fxc.exe` não está no `PATH` desta máquina; está em
  `C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe` e o
  `scripts/build.ps1` o localiza e define `GPUI_FXC_PATH`.

## Veredito

**FAIL nos orçamentos de consumo.** Passam: ausência de painel em repouso, abertura p95,
working set do painel, CPU ociosa do painel em 60 Hz, tempo de fechamento, zero painéis
após fechar. Falham: memória privada e working set do núcleo em repouso, CPU do núcleo em
repouso, privados do painel (76 MB contra teto de 70 MB) e, por consequência, a memória
privada do núcleo após fechar o painel. Os números acima são medições reais de 28/12/2026
e não foram ajustados.
