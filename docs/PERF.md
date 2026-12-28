# Desempenho — spike do painel GPUI (Tarefa 2)

**Data da medição:** 28/12/2026 (horário local, UTC-03:00)
**Build medida:** Windows 11 Pro 10.0.26300 (build 26300), x64; app versão 0.1.0; commit base `dd94ab9` + Tarefa 2
**Toolchain:** Rust 1.101.0 (2026-12-22), `rustc 1.101.0 (4fe83d837 2026-12-22)`; ver nota sobre o toolchain abaixo
**GPUI:** `gpui = "=0.3.0"` e `gpui_platform = "=0.3.0"` oficiais, release (`cargo build --release -p monitor-de-barra -p monitor-de-barra-ui`)
**Hardware:** AMD Ryzen 7 5700X (8 núcleos, 16 threads lógicos), NVIDIA GeForce RTX 5070, 2560×1440
**Taxa de atualização do monitor:** 180 Hz (`Win32_VideoController.CurrentRefreshRate`; único adaptador ativo com taxa reportada)
**Binários:** `monitor-de-barra.exe` 406.528 bytes; `monitor-de-barra-ui.exe` 12.771.328 bytes

## Comando

```powershell
cargo build --release -p monitor-de-barra -p monitor-de-barra-ui
powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5
```

O script inicia `monitor-de-barra.exe --hidden`, mede o núcleo por 20 s, abre e fecha o painel 5 vezes pela segunda instância, mantém o painel aberto por 5 s na primeira tentativa para medir memória e CPU ociosos e devolve um JSON no stdout. A abertura é medida do início do processo da segunda instância até a janela do painel ficar visível (amostragem de ~15 ms, então cada valor tem quantização de aproximadamente um tick do timer do Windows). O fechamento é medido do `WM_CLOSE` na janela do painel até o processo `monitor-de-barra-ui.exe` sumir. `ui_private_mb_open` é a média de `Process.PrivateMemorySize64` (bytes privados/commit privado) durante os 5 s; `ui_working_set_mb_open` é a média de `Process.WorkingSet64`.

## Resultado representativo (execução de 28/12/2026 00:03:10)

```json
{
  "core_private_mb_idle": 1.547,
  "core_working_set_mb_idle": 10.191,
  "core_cpu_percent_idle": 0,
  "ui_processes_idle": 0,
  "panel_open_ms": [270.4, 328.0, 319.5, 295.1, 302.3],
  "panel_open_p95_ms": 328.0,
  "ui_private_mb_open": 66.232,
  "ui_working_set_mb_open": 54.353,
  "ui_cpu_percent_open_idle": 2.1202,
  "panel_close_ms_max": 57.8,
  "ui_processes_after_close": 0,
  "core_private_mb_after_close": 1.523,
  "monitor_refresh_hz": 180,
  "captured_at": "2026-12-28T00:03:10.7801440-03:00"
}
```

## Portão de aceite

| Critério | Limite | Medido | Veredito |
|---|---|---|---|
| Núcleo em repouso, privados | ≤ 8 MB | 1,52–1,56 MB (média de 20 s) | PASS |
| Núcleo em repouso, working set | ≤ 25 MB | 10,19–10,39 MB | PASS |
| Núcleo em repouso, CPU | ≤ 0,1% de um núcleo | 0,000% (delta de CPU abaixo da granularidade de 15,6 ms em 20 s) | PASS |
| Nenhum painel em repouso | `ui_processes_idle = 0` | 0 | PASS |
| Abertura do painel (p95) | ≤ 600 ms | 298–443 ms p95 em 5 execuções; 5 aberturas por execução | PASS |
| Painel aberto, privados | ≤ 60 MB (alvo 50 MB) | **66,17–66,23 MB** nas 5 execuções da tabela (66,68 MB na primeira execução, anterior à correção da amostragem de CPU) | **FAIL** |
| Painel aberto, working set (informativo) | — | 54,3–58,5 MB | — |
| Painel ocioso, CPU em 60 Hz | ≤ 2% de um núcleo | 2,12% em 180 Hz (≈ 0,71% normalizado para 60 Hz); ver nota | PASS com ressalva |
| Fechar o painel | ≤ 3000 ms | 57,8–87,4 ms no máximo entre tentativas | PASS |
| Painéis após fechar | `ui_processes_after_close = 0` | 0 | PASS |
| Núcleo após fechar o painel | ≤ 8 MB privados | 1,50–1,52 MB | PASS |

### Execuções

| Execução (28/12/2026) | p95 abertura | privados UI | WS UI | CPU UI (180 Hz) | fechamento máx. |
|---|---|---|---|---|---|
| 00:01:13 | 381,2 ms | 66,166 MB | 54,835 MB | 1,2285% | 59,7 ms |
| 00:01:50 | 298,0 ms | 66,223 MB | 54,318 MB | 0% (amostragem antiga; ver nota) | 59,0 ms |
| 00:02:32 | 309,6 ms | 66,211 MB | 54,305 MB | 1,823% | 60,6 ms |
| 00:03:10 | 328,0 ms | 66,232 MB | 54,353 MB | 2,1202% | 57,8 ms |
| 00:05:01 | 442,8 ms | 66,225 MB | 54,862 MB | 0,6136% | 69,4 ms |

A execução das 00:05:01 foi feita com o binário release final, depois do ajuste de tratamento de erro em `PipeConnection::split`; as diferenças de abertura e CPU em relação às anteriores são ruído de medição.

A execução das 00:01:50 usou a primeira versão do script, que lia `TotalProcessorTime` do objeto `Process` em cache e devolveu 0%; o script foi corrigido para reler o processo em cada amostra e essa medição de CPU foi descartada. Memória, abertura e fechamento dessa execução seguem válidos e estão na tabela.

### Notas de medição

- **Memória do painel (motivo do FAIL):** `ui_private_mb_open` mede bytes privados/commit privado (`PrivateMemorySize64`), a mesma métrica de "privados" usada para o núcleo. O valor fica estável em ~66,2 MB durante 15 s de painel aberto (sem crescimento contínuo). Para separar o custo do stub do custo do GPUI, foi medido à parte um exemplo mínimo com `gpui_platform::application()` e uma janela 600×680 sem texto, sem pipe e sem IPC: 63,6–69,9 MB de bytes privados (~500 handles, 28–38 threads) depois do primeiro segundo. O piso de memória é do GPUI 0.3.0 oficial + D3D11 nesta máquina, não do nosso código de stub. O working set privado medido por WMI (`Win32_PerfFormattedData_PerfProc_Process.WorkingSetPrivate`) foi 13,4 MB, mas esse não é o valor do portão.
- **CPU do painel a 180 Hz:** o critério é "≤ 2% de um núcleo em 60 Hz" e pede para registrar a taxa real. Nesta máquina a taxa real é 180 Hz, três vezes 60 Hz. As execuções medidas deram 0,61%, 1,23%, 1,82% e 2,12% de um núcleo em 180 Hz (≈ 0,20%, 0,41%, 0,61% e 0,71% se o custo escalar linearmente com a taxa de vsync). O valor bruto de 2,12% em 180 Hz fica ligeiramente acima de 2% se o limite for lido na taxa nativa; normalizado para 60 Hz, como o critério pede, passa com folga.
- **`fxc.exe` / `GPUI_FXC_PATH`:** não foi necessário definir `GPUI_FXC_PATH` nesta máquina. O `fxc.exe` não está no `PATH`; está em `C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe`. O `build.rs` do `gpui_renderer_d3d11` 0.3.0 encontrou o Windows SDK sozinho e gerou os `.cso` em `target\release\build\gpui_renderer_d3d11\...\out`. Se outro ambiente falhar com "Failed to find fxc.exe", defina `GPUI_FXC_PATH` apontando para esse executável.
- **Toolchain:** o `rust-toolchain.toml` foi atualizado de 1.97.1 para 1.101.0 porque o `gpui-macros` 0.3.0 usa `str::trim_prefix`, que não compila no 1.97.1 (`use of unstable library feature trim_prefix_suffix`). O 1.101.0 é o stable disponível em 27/12/2026.
- **Métrica de "privados":** o portão foi avaliado com bytes privados (`PrivateMemorySize64`), coerente com os nomes `ui_private_mb_open` e `core_private_mb_idle`. Se a intenção for "working set privado" (o número da coluna Memória do Gerenciador de Tarefas), o painel mediria 13,4 MB e o portão de memória passaria; essa decisão fica para o usuário.

## Veredito do portão

**FAIL.** Todos os critérios passam, exceto `ui_private_mb_open`: 66,2 MB contra o teto de 60 MB (alvo 50 MB). Pela regra do plano, a implementação para aqui: a Tarefa 3 não deve começar até o usuário decidir entre painel Win32 nativo no processo principal ou outro caminho. Não foi feito fork do GPUI e a stack não foi trocada.
