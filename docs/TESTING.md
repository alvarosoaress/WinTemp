# Testes e verificação — Monitor de Barra

Este arquivo reúne o que foi verificado de fato na v0.1.0, os comandos e resultados, as
limitações conhecidas e a matriz do que ficou pendente de autorização ou de ambiente. Nada
na coluna “Pendente” foi aprovado ou simulado como sucesso.

## Ambiente

| Item | Valor |
|---|---|
| Sistema | Windows 11 Pro 10.0.26300 (26H2), x64 |
| CPU | AMD Ryzen 7 5700X (8 núcleos, 16 threads) |
| GPU | NVIDIA GeForce RTX 5070 (D3DKMT e NVML disponíveis; 2 adaptadores + renderizador básico) |
| Monitor | 2560×1440 a 180 Hz, DPI 100% |
| Rust | 1.101.0 (`rustc 1.101.0 (4fe83d837 2026-12-22)`), fixado em `rust-toolchain.toml` |
| Windows SDK | 10.0.26100.0; `fxc.exe` fora do `PATH`, em `C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe` |
| Painel | `gpui` e `gpui_platform` 0.3.0 oficiais (`=0.3.0`) |
| Build validada | v0.1.0, branch `feat/monitor-de-barra-v1` em `b732526` + correção de desempenho (D2D software + UIA em cache) + rodada final de correções pré-merge (ver abaixo) |

## Validação final (Tarefa 14, 28/12/2026)

### Build, formatação, lint e testes

| Comando | Resultado |
|---|---|
| `powershell -ExecutionPolicy Bypass -File scripts/build.ps1` | **PASS**. Localizou `fxc.exe` no Windows Kits, exportou `GPUI_FXC_PATH`; `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` e `cargo build --release --workspace` passaram; `monitor-de-barra.exe` 2.282.496 B, `monitor-de-barra-ui.exe` 15.208.960 B, `monitor-cputemp.exe` 233.984 B |
| `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS (exit 0, sem avisos) |
| `cargo test --workspace` | **377 passaram, 4 ignorados, 0 falharam** (após a rodada final de correções): `monitor-core` lib 94 + 1 ignorado (`gpu_live_probe`); `sensors_service` 23; `winhttp_local` 7; `monitor-cputemp` 16; `monitor-de-barra` lib 217; bin 0; `probe_live` 1 ignorado; `taskbar_live` 2 ignorados; `monitor-de-barra-ui` lib 20; bin 0; doc-tests 0 |
| `cargo tree -p monitor-de-barra-ui -e normal \| Select-String "gpui\|gpui_platform\|gpui-pre\|gpui-component"` | Somente `gpui v0.3.0`, `gpui-macros v0.3.0`, `gpui_platform v0.3.0`, `gpui_platform_windows v0.3.0`, `gpui_renderer_d3d11 v0.3.0`, `gpui_scheduler v0.3.0`, `gpui_shared_string v0.3.0`, `gpui_sum_tree v0.3.0`, `gpui_util v0.3.0`, `gpui_http_client v0.3.0`, `gpui_refineable`/`gpui_derive_refineable v0.3.0`; nenhum `gpui-pre` ou `gpui-component` |
| `powershell -ExecutionPolicy Bypass -File scripts/package.ps1` | **PASS**. Zip `dist/monitor-de-barra-v0.1.0-win-x64.zip` regerado com os novos executáveis, docs e `licenses/` (539 arquivos de licença de 291 crates de terceiros: 12 textos canônicos + `INDEX.md` = 13 arquivos na raiz, 516 arquivos originais e 10 `NOTICE.txt`), **559 entradas** no total; os três executáveis na raiz, `pawnio/` com módulos, `COPYING`, `NOTICE.md`, `licenses/`, `README.md`, `LICENSE`, `THIRD-PARTY-NOTICES.md`, `docs/PRIVACY.md`, `docs/UNINSTALL.md`, `docs/ARCHITECTURE.md`, `docs/TESTING.md`, `docs/PERF.md` e `docs/screenshots/*.png` (5). Tamanho e SHA-256 finais na seção “Empacotamento final” abaixo |
| `powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1` | **PASS** (20/20 checks; ver abaixo) |

O `cargo tree -p monitor-de-barra-ui --depth 1 -e normal` confirmou apenas dependências
diretas esperadas: `async-channel 2.5.0`, `gpui 0.3.0`, `gpui_platform 0.3.0`,
`monitor-core`, `raw-window-handle 0.6.2`, `serde_json 1.0.157`, `unicode-segmentation
1.14.0`, `windows 0.101.0`. O processo principal não tem `gpui` na árvore.

Conteúdo do zip (listado pelo `package.ps1`; tamanho e hash SHA-256 finais na seção
“Empacotamento final”):

```text
docs/PRIVACY.md                  docs/screenshots/climate.png
docs/screenshots/panel-dark.png  docs/screenshots/panel-light.png
docs/screenshots/strip.png       docs/screenshots/system.png
docs/UNINSTALL.md                docs/ARCHITECTURE.md
docs/TESTING.md                  docs/PERF.md
LICENSE                          monitor-cputemp.exe
monitor-de-barra.exe             monitor-de-barra-ui.exe
pawnio/AMDFamily17.bin           pawnio/COPYING
pawnio/IntelMSR.bin              pawnio/NOTICE.md
README.md                        THIRD-PARTY-NOTICES.md
licenses/INDEX.md                licenses/Apache-2.0.txt, MIT.txt, BSD-2-Clause.txt,
                                 BSD-3-Clause.txt, ISC.txt, Zlib.txt, BSL-1.0.txt,
                                 Unicode-3.0.txt, CC0-1.0.txt, Unlicense.txt,
                                 0BSD.txt, MIT-0.txt
licenses/crates/...              291 pastas (516 arquivos originais + 10 NOTICE.txt)
```

### Smoke final (`scripts/smoke.ps1`)

Modo fake (`MONITOR_DE_BARRA_FAKE=1`), pasta de configuração temporária removida ao fim,
nenhum UAC/winget/SCM/registro real/Explorer. Resultado: **PASS, 20/20 checks**.

- Início `--hidden`: janela de controle encontrada; núcleo vivo (privados ~9,9 MB no
  boot, patamar que baixa para ~8,3 MB).
- `inspect-taskbar.ps1`: exit 0, `found=true`, `visible=true`, `parent_ok=true`,
  `rect=1970,1400..2204,1432`, `tray_rect` em 2206, `buttons_right=1611`,
  `overlaps_batteryhub=false`; a faixa está 2 px à esquerda da bandeja e não cruza botões.
- `monitor-de-barra-ui.exe` em repouso: 0 processos.
- Abertura pela segunda instância: 1 painel com janela visível; fechamento via
  `CloseMainWindow`/`WM_CLOSE`: UI sumiu em 792,4 ms (limite 3 s), 0 UI remanescente,
  núcleo vivo, privados do núcleo 9,285 MB antes → 8,262 MB depois (delta −1,02 MB).
- Matar o principal com o painel aberto (`Stop-Process -Force`): UI sumiu em 30,3 ms
  (job object), 0 órfãos de UI ou núcleo.
- Reinício `--hidden`, nova abertura do painel e fechamento graciosamente com `WM_CLOSE`
  na janela de controle: núcleo saiu em 60,7 ms, UI sumiu em 0,3 ms, 0 processos
  remanescentes.
- O smoke verifica que o núcleo volta ao mesmo patamar depois de fechar o painel
  (delta ≤ 2 MB). Os valores absolutos de memória/CPU são comparados aos orçamentos finais
  em `docs/PERF.md`; o smoke não os esconde nem os usa para aprovar desempenho.

### Desempenho final (`scripts/measure-perf.ps1`, pós-correção)

Execuções de 20 s com 5 aberturas, uma com dados reais e config temporária
(`-ConfigDir`, `captured_at` 04:58:15) e uma em modo fake (`-Fake -ConfigDir`,
`captured_at` 04:58:53). Números completos, comparação com os orçamentos e evidências em
`docs/PERF.md`.

| Critério | Orçamento final | Real | Fake | Veredito |
|---|---:|---:|---:|---|
| Núcleo ocioso, privados (média) | ≤ 10 MB (alvo 8) | 8,25 MB (pico 8,29) | 8,07 MB (pico 8,11) | PASS |
| Núcleo ocioso, working set (média) | ≤ 35 MB (alvo 32) | 32,46 MB | 31,38 MB | PASS (alvo +0,5–1,0 MB) |
| Núcleo ocioso, CPU | ≤ 0,8% (alvo 0,6%) | 0,7717% | 0,7713% | PASS |
| Painéis em repouso | 0 | 0 | 0 | PASS |
| Abertura p95 | ≤ 600 ms | 330,1 ms | 331,2 ms | PASS |
| Painel aberto, privados | ≤ 80 MB (alvo 75) | 75,37 MB (pico 75,65) | 76,02 MB (pico 76,21) | PASS |
| Painel aberto, working set | ≤ 60 MB | 57,22 MB | 58,96 MB | PASS |
| Painel ocioso, CPU a 60 Hz | ≤ 2% | 0,51% (1,53% a 180 Hz) | 0,20% (0,61% a 180 Hz) | PASS |
| Fechar painel (máximo) | ≤ 3000 ms | 74,5 ms | 89,9 ms | PASS |
| Painéis após fechar | 0 | 0 | 0 | PASS |
| Núcleo após fechar, privados | ≤ 10 MB (alvo 8) | 8,31 MB | 8,03 MB | PASS |

Uma execução extra em modo real (20 s, 5 aberturas, `captured_at` 04:54:15) repetiu o
patamar: núcleo 8,46 MB privados (pico 8,54) / 32,97 MB WS / 0,5408% de CPU; painel 75,86
MB privados / 57,24 MB WS / 0,41% a 60 Hz; abertura p95 325,8 ms. O painel não foi
alterado. Os orçamentos finais foram revistos pelo controlador em 28/12/2026 e confirmados
pelo usuário em 28/12/2026: núcleo ≤ 10 MB privados/≤ 35 MB WS/≤ 0,8% de um núcleo; painel
≤ 80 MB privados/≤ 60 MB WS. Os tetos antigos (8 MB/25 MB/0,1%; painel 60→70 MB) não são
atingidos — piso oficial do GPUI 0.3.0 + D3D11 (63,6–69,9 MB), custo da UIA de 2 s
(~0,47% de um núcleo) e D2D/WARP + UIA no núcleo. Dados e opções para limites mais
apertados em `docs/PERF.md`.

### Correção de desempenho (pós-Tarefa 14)

- **D2D software:** `D2D1_RENDER_TARGET_TYPE_DEFAULT` → `D2D1_RENDER_TARGET_TYPE_SOFTWARE`
  em `crates/app/src/render/d2d.rs` e `crates/app/src/render/tray_icon.rs`. O núcleo não
  carrega mais `nvwgf2umx.dll`; memória privada caiu de 62–65 MB para 8,07–8,46 MB e o
  working set de 57–58 MB para 31,4–33,0 MB. Os 29 testes de `render::` passaram antes
  (1,57 s) e depois (0,17 s) da troca, sem mudança de pixel. `strip_demo` em release:
  `inspect-taskbar.ps1` saiu 0 com `found/visible/parent_ok=true`,
  `rect=1970,1400..2204,1432`, `tray_rect=2206..2560`, `buttons_right=1611`,
  `overlaps_batteryhub=false`; captura de tela conferida à mão mostra a faixa “GPU 45° |
  CPU 52° | 28°” nítida na barra escura, ao lado da bandeja.
- **UIA em cache:** `collect_uia_elements` usa `CreateCacheRequest` + `FindAllBuildCache`
  com as seis propriedades e `AutomationElementMode_None`. O snapshot ao vivo ficou igual
  (`taskbar=65874 orientation=HorizontalBottom bar=(0,0..2560,48) tray_left=2206
  buttons_right=1611`, 15 intervalos ocupados); o harness do worker caiu de 0,7810% para
  0,4686% de um núcleo, o primeiro snapshot de `probe_live` de 62,48 ms para 49,92 ms, e
  `taskbar_live` passou nos dois testes. A CPU restante está no `FindAllBuildCache`
  (7,5–9,4 ms de CPU por chamada; ler as propriedades em cache custa ~0,1–0,3 ms) e a
  thread principal gasta ~15,6 ms em 20 s; ver a análise de opções em `docs/PERF.md`.
- **Build/package/smoke:** `scripts/build.ps1`, `scripts/package.ps1` e `scripts/smoke.ps1`
  rodaram de novo em release; smoke 20/20 e zip regerado com os novos executáveis, docs e
  `licenses/`. Tamanho e SHA-256 do zip estão na seção “Empacotamento final” abaixo.

### Rodada final de correções pré-merge (28/12/2026)

Correções aplicadas após a revisão final de branch, cada uma com teste dedicado; a
validação completa (`build.ps1`, `smoke.ps1`, `package.ps1`, testes ao vivo) foi repetida
no fim desta rodada (números nesta página):

1. **Hit-test da faixa em áreas vazias (crítico):** `render/d2d.rs` preenche cada
   retângulo de segmento com alfa pré-multiplicado 1 (`BGRA = 0,0,0,1`) após o desenho,
   mantendo padding externo e vãos em alfa 0 e a pílula de hover intacta. Testes
   `segment_hit_alpha_fills_only_interactive_rectangles`,
   `fill_segment_hit_alpha_preserves_existing_content_and_bounds` e
   `hover_pill_changes_pixels_only_inside_the_hovered_segment`; `taskbar_live` agora move o
   cursor e clica de verdade (SendInput) em área vazia do segmento GPU (hover, clique
   esquerdo e clique direito abrindo o menu).
2. **Retomada duplicada:** `PowerCycle` em `platform/taskbar/host.rs` emite `Resumed` e arma
   o timer uma vez por ciclo (reset em `PBT_APMSUSPEND`), ignorando o segundo evento
   (`PBT_APMRESUMEAUTOMATIC` + `PBT_APMRESUMESUSPEND`). Testes
   `power_resume_emits_once_for_automatic_followed_by_suspend_event` e
   `power_resume_works_with_a_lone_suspend_event_and_lone_automatic`.
3. **“Atualizar agora” durante o descanso do clima:** botão permanece habilitado; só
   desabilita com `RefreshNow` pendente; o descanso aparece como texto secundário
   (“Clima em descanso · m:ss”); o clique envia `RefreshNow { kind: None }` e mostra
   “Sensores atualizados; clima em descanso”. Testes
   `refresh_control_during_weather_cooldown_stays_enabled_and_shows_secondary_text` e
   `refresh_result_sets_cooldown_and_counts_down`.
4. **Contraste do foco/rótulo primário no tema escuro:** `ensure_contrast_on` garante
   ≥ 4,5:1 contra `background` e `surface` ao mesmo tempo (inclui azul padrão `0x0078D4`,
   roxo, verde e vermelho). Testes
   `focus_contrast_holds_on_background_and_surface_for_windows_and_common_accents` e
   `accent_contrast_is_at_least_4_5_for_light_and_dark`.
5. **Redirecionamentos WinHTTP:** `WINHTTP_OPTION_REDIRECT_POLICY_NEVER`; resposta 3xx não é
   seguida. Teste local `winhttp_local_does_not_follow_redirects_to_another_host` prova que
   o segundo host não recebe conexão.
6. **`Retry-After` limitado:** parser e worker limitam a 1800 s (30 min). Testes
   `retry_after_seconds_and_http_date_are_parsed` (valores gigantes e data distante) e
   `retry_after_huge_is_clamped_and_backoff_cap_still_applies`.
7. **Clima velho após troca/limpeza de localização ou fetch em voo:** coordenador limpa a
   visão de clima ao aplicar nova localização e descarta eventos de outra localização;
   worker usa geração de configuração, publica `Loading`/`Localização não definida` antes
   do HTTP e descarta resultado antigo ao drenar `Configure` enfileirado. Testes
   `location_change_without_matching_cache_emits_loading_before_blocked_fetch`,
   `clear_location_during_blocked_fetch_discards_result_and_emits_needs_location`,
   `stale_inflight_fetch_result_is_discarded_after_location_change`,
   `location_change_clears_previous_weather_before_new_data_arrives` e
   `clear_location_save_resets_weather_to_needs_location_immediately`.
8. **Dicas de clima velho:** descrição inclui “Atualizado às HH:mm” e marcador
   “Desatualizado”/“Muito desatualizado”; `summary_tooltip` mantém estado/detalhe de
   indicadores fora de `Ok`. Testes `weather_description_and_indicator_detail_carry_freshness_and_update_time`,
   `weather_indicator_appends_stale_marker_when_description_lacks_it`,
   `stale_and_very_old_weather_tooltips_do_not_look_current` e
   `weather_ready_marks_old_cache_as_stale_and_keeps_value`.
9. **Plano:** critério de fechamento atualizado para o orçamento final (≤ 10 MB privados,
   alvo 8 MB) e verificação final marcada com evidências.
10. **Hash do zip:** ponteiros para relatório não versionado removidos; tamanho/SHA-256
    finais na seção “Empacotamento final”.
11. **Licenças de terceiros no pacote:** `scripts/collect-licenses.ps1` gera `licenses/`
    (291 crates do grafo Windows, 516 arquivos originais, 10 `NOTICE.txt`, 12 textos
    canônicos + `INDEX.md` = 13 arquivos na raiz); `package.ps1` valida e inclui a pasta; `THIRD-PARTY-NOTICES.md`
    corrigido (accesskit 0.24.1/0.34.0/0.38.0, `windows` 0.61.3/0.57.0 e `async-lock`
    ausentes do grafo, 0BSD/MIT-0 incluídos, `nvml-wrapper =0.13.0` resolvido 0.13.0).
12. **Menores:** buffer de token alinhado (`ui_transport.rs`, sem UB); retry de ícone da
    bandeja com ADD→MODIFY quando `installed=false` (`notify_order_retries_add_first_after_a_failed_install`);
    saves pendentes drenados no shutdown (`shutdown_flushes_queued_unsubmitted_saves_in_order_without_duplicates`);
    pasta do auxiliar preservada se remover serviço falhar
    (`failed_service_removal_preserves_helper_folder_and_reports_partial_removal`);
    caminho `\\?\` removido antes do `ShellExecuteW("explore")`
    (`explorer_path_strips_verbatim_prefix_for_drive_and_unc_paths`); `rust-version` do
    workspace alinhado a 1.101; PRIVACY/ARCHITECTURE/README/design atualizados.

`scripts/build.ps1` → PASS (377 testes passaram, 4 ignorados; release:
`monitor-de-barra.exe` 2.282.496 B, `monitor-de-barra-ui.exe` 15.208.960 B,
`monitor-cputemp.exe` 233.984 B). `scripts/smoke.ps1` → PASS 20/20 (núcleo 8,438 MB no
boot, delta de fechamento +0,011 MB; UI some em 62,8 ms; job object em 0,3 ms).
`scripts/package.ps1` → PASS (559 entradas). Testes ao vivo repetidos (abaixo).

### Verificações adicionais no build release final

- **Modo real, sem fake, config temporária vazia** (`monitor-de-barra.exe --hidden`):
  `inspect-taskbar.ps1` saiu 0 com `found/visible/parent_ok=true`,
  `rect=1983,1400..2204,1432`, `tray_rect.left=2206`, `buttons_right=1611`,
  `overlaps_batteryhub=false`. A segunda instância abriu o painel na aba **Clima**
  (primeira execução), título “Monitor de Barra”; a árvore UIA mostrou “Clima” e “Agora.
  Localização não definida, -. Sem leitura.”. `CloseMainWindow` encerrou a UI em 36 ms;
  `WM_CLOSE` na janela de controle encerrou o núcleo em 48 ms. A pasta de configuração
  estava **vazia** antes de qualquer salvamento: sem localização, nenhum cache ou
  chamada de rede foi criado.
- **20 ciclos de abrir/fechar** no build release com a UI completa (fake, config
  temporária): 20 PIDs distintos de `monitor-de-barra-ui.exe`, mesmo PID do núcleo em
  todos, 0 UI remanescente após cada fechamento; abertura mín. 293,8 ms, média 320,7 ms,
  máx. 368,3 ms; fechamento mín. 40,7 ms, média 74,6 ms, máx. 385,9 ms.
  `--hidden` e `--autostart` como segunda instância saíram com código 0 sem abrir painel
  (0 UI). Saída graciosa do núcleo em 34 ms, 0 UI restante.
- **CLI sem elevação (release, config temporária):**
  `monitor-cputemp.exe --once` → `ERRO driver PawnIO ausente: dispositivo
  \\?\GLOBALROOT\Device\PawnIO não encontrado; instale o PawnIO ou execute --once como
  administrador`, código 1. `monitor-de-barra.exe --cpu-setup` e `--cpu-remove` → código 6
  cada; `logs\setup.log` só com `unix=… mode=install/remove event=start`, `stage=checking`,
  `error=not_admin`, `event=exit code=6`; 0 processos residuais. Nada foi instalado.
- **Estado do sistema após a validação:** `HKCU\...\Run\MonitorDeBarra` ausente,
  `StartupApproved\Run\MonitorDeBarra` ausente, serviço `MonitorDeBarraCpu` inexistente
  (`sc query` → 1060), dispositivo PawnIO ausente, `%ProgramFiles%\Monitor de Barra`
  ausente, 0 processos `monitor-de-barra`/`monitor-de-barra-ui`/`monitor-cputemp`.

### Testes ao vivo (ignorados) — executados em 28/12/2026

Comandos e resultados exatos (todos sem UAC, sem escrita no sistema):

```text
cargo test -p monitor-core --lib gpu_live_probe -- --ignored --nocapture
  gpu_live_probe adapters: Ok(["NVIDIA GeForce RTX 5070", "NVIDIA GeForce RTX 5070", "Microsoft Basic Render Driver"]) nvidia_present=true
  gpu_live_probe chain: temp_c=48.0 source=d3dkmt adapter=Some("NVIDIA GeForce RTX 5070")
  gpu_live_probe chain: fallback_init_error=None
  gpu_live_probe d3dkmt: temp_c=48.0 adapter=Some("NVIDIA GeForce RTX 5070")
  gpu_live_probe nvml: temp_c=48.0 adapter=Some("NVIDIA GeForce RTX 5070")
  test result: ok. 1 passed; 0 failed; 0 ignored

cargo test -p monitor-de-barra --test probe_live -- --ignored --nocapture
  taskbar=65874 orientation=HorizontalBottom bar=(0,0..2560,48) tray_left=2206 buttons_right=1611
  occupied=[(950,995)…(1567,1611)] elapsed=51.8227ms
  test result: ok. 1 passed; 0 failed

cargo test -p monitor-de-barra --test taskbar_live -- --ignored --nocapture --test-threads=1
  live_close_and_shutdown_during_open_menu_stay_safe: WM_CLOSE com menu aberto encerrou sem travar;
    Shutdown com menu aberto retornou em 12.7139ms
  live_strip_shows_places_tray_only_hides_and_shutdown_cleans_up:
    PlacementChanged(Full) em 30.5591ms; TrayOnly -> Hidden em 4.8957ms;
    TrayOnly liberado -> Full em 10.140412s;
    Hover e clique esquerdo em área vazia do segmento GPU: OK;
    Clique direito em área vazia do segmento GPU abriu o menu: OK
  test result: ok. 2 passed; 0 failed
```

As duas sondas UIA foram repetidas depois da correção (UIA em cache + D2D software); o
snapshot impresso é o mesmo de antes (`tray_left=2206`, `buttons_right=1611`, 15 intervalos
ocupados) e só os tempos mudaram. O histórico anterior à correção era: `probe_live`
78,88 ms (Tarefa 14) e 68,58 ms (Tarefa 8); `taskbar_live` com Shutdown em 17,769 ms,
`PlacementChanged(Full)` em 48,2446 ms, `TrayOnly -> Hidden` em 146,0919 ms e volta em
10,2512515 s.

Histórico relevante das mesmas sondas em tarefas anteriores: a Tarefa 8 mediu o primeiro
snapshot UIA em 68,58 ms (mesmos `tray_left=2206`, `buttons_right=1611`); a Tarefa 9 mediu
`PlacementChanged(Full)` em 42–56 ms, `TrayOnly -> Hidden` em 132–226 ms e volta em
10,19–10,20 s; o BatteryHub 1.1.5 está instalado nesta máquina, mas sua janela
`WirelessBatteryWidget` (57×48) estava invisível nas sondagens, então não entrou em
`occupied` e `overlaps_batteryhub=false` é o resultado esperado — o caso com widget
visível não foi exercitado ao vivo.

### Rede, logs e originalidade (conferência estática)

- Hosts de rede no código de produção: apenas `api.open-meteo.com`,
  `geocoding-api.open-meteo.com`, `ipwho.is`, `ipdata.free`, `freeipapi.com`. Links
  externos (abertos só por clique, via allowlist exata `ALLOWED_URLS`): `open-meteo.com`,
  `creativecommons.org`, `www.geonames.org`, `ipdata.co`, `pawnio.eu`,
  `github.com/namazso/PawnIO`, `github.com/namazso/PawnIO.Modules`. `http://` só aparece em
  testes (loopback local e caso de redirecionamento 302 que não é seguido). O cliente
  WinHTTP usa `WINHTTP_OPTION_REDIRECT_POLICY_NEVER`; `Retry-After` é limitado a 1800 s.
  Licenças de terceiros: `licenses/` cobre os 291 crates do grafo Windows com textos
  completos e copyrights (ver `THIRD-PARTY-NOTICES.md` seção 7).
- Logs: o app normal só usa `OutputDebugStringW` (`debug_log`), sem URL, cabeçalhos, IP ou
  coordenadas; `net.rs` não loga URL/cabeçalho/corpo; `logs\setup.log` grava apenas tempo
  Unix, modo, etapa, categoria de erro e código. Nenhum arquivo de log foi criado no modo
  real com config temporária antes de salvar.
- `git grep -i` para `BatteryHub`/`GeodeForge` em `crates/` e `helper/`: nenhuma ocorrência
  de código copiado; citações existem só em documentação/plano/pesquisa. Nenhum crate do
  grafo Windows está sob GPL/LGPL/MPL; os únicos arquivos LGPL são os módulos PawnIO em
  `pawnio\` com `COPYING` e `NOTICE.md`. `THIRD-PARTY-NOTICES.md` lista GPUI 0.3.0,
  `gpui_platform` 0.3.0, o trecho adaptado de `input.rs`, os crates diretos e as
  atribuições de dados.

## Testes automatizados por crate (detalhe)

- `monitor-core` (94 + 23 + 7): domínio e formatação, configuração/validação, store atômico
  com backup/quarentena/schema futuro, WinHTTP local (GET, 429/`Retry-After` limitado,
  timeout, corpo grande, redirecionamento 302 não seguido, recusa de esquema/CRLF),
  clima/geolocalização/geocodificação/backoff/cache, sensores (D3DKMT, NVML fallback,
  `SensorService` com deduplicação e backoff), `cpu_ipc` (seqlock, status, faixa),
  protocolo do painel (`ui_ipc`) e transporte (`ui_transport`: ACL/SID com buffer de token
  alinhado, segunda conexão, reconexão, PID/versão errados).
- `monitor-cputemp` (16): fórmulas públicas Zen/Intel, offsets de modelo, faixa 1–125 °C,
  IOCTLs, ordem de procura de módulos (instalado → `pawnio\`), serviço/seqlock/SDDL.
- `monitor-de-barra` lib (217): estado/comandos e dicas de clima velho, backend/coordenador
  com portas falsas (incluindo troca/limpeza de localização, flush de saves no shutdown e
  PATH verbatim), workers (clima com geração/descarte de fetch antigo e `Retry-After`
  limitado, sensores, persistência), autostart (`FakeRegistryOps` + `StartupApproved`),
  posicionamento e histerese, `PowerCycle` de retomada, probe UIA (classificação pura),
  render D2D/DWrite (alfa de hit-test), ícones/ordem de notificação da bandeja, `setup_cpu`
  (17 testes), integração do auxiliar no backend (6) e estado (3).
- `monitor-de-barra-ui` lib (20): os 14 testes nomeados no plano (`initial_tab_is_climate_on_first_run_unless_overridden`,
  `arrow_and_ctrl_tab_changes_cycle_all_tabs`, `search_requires_three_chars_and_debounces`,
  `search_results_ignore_stale_request_id`, `save_toast_only_on_new_saved_timestamp`,
  `save_failure_sets_banner_until_next_snapshot`, `pending_command_disables_only_its_control`,
  `refresh_result_sets_cooldown_and_counts_down`, `clear_and_remove_need_confirmation`,
  `helper_state_maps_to_expected_copy_and_action`, `preview_empty_when_all_hidden`,
  `accent_contrast_is_at_least_4_5_for_light_and_dark`, `high_contrast_uses_system_colors`,
  `palette_tokens_match_design_hex_values`) mais `weather_status_uses_freshness_and_age`,
  `resolve_honors_theme_and_window_appearance`, `embeds_every_icon_as_svg`,
  `pawnio_link_is_shown_only_for_applicable_helper_states`,
  `focus_contrast_holds_on_background_and_surface_for_windows_and_common_accents` e
  `refresh_control_during_weather_cooldown_stays_enabled_and_shows_secondary_text`.

## Painel GPUI — evidências funcionais (Tarefa 12 e validação final)

### Revisão visual e capturas

Execução com dados falsos (`MONITOR_DE_BARRA_FAKE=1` e config temporária), painel aberto
pela segunda instância. Capturas finais em `docs/screenshots/` (600×680 DIP, `PrintWindow`
com fallback de região em `scripts/capture-window.ps1`; ponteiro fora da janela):

- `panel-light.png` — aba Painel, tema Claro, foco visível na aba.
- `panel-dark.png` — aba Painel, tema Escuro.
- `climate.png` — aba Clima, tema Claro, localização manual em São Paulo com clima atual e
  “Limpar localização”.
- `system.png` — aba Sistema, tema Claro, Aparência/Inicialização/CPU/Posição dos
  indicadores.
- `strip.png` — recorte real da barra de tarefas (captura da Tarefa 11, modo fake) com a
  faixa “GPU 45° | CPU 52° | 28°” ao lado da bandeja.

Revisão visual: em 600×680 e 520×560 DIP não há corte ou sobreposição; em 520×560 o corpo
rola (`overflow_y_scroll`) e “Atualizar agora” e o rodapé ficam acessíveis; tokens de cor e
tipografia da seção 6.1 do design, sem roxo, gradiente, emoji como ícone, Mica ou cartão
dentro de cartão. Tema Claro/Escuro/Sistema troca a janela inteira (barra de título, abas,
cartões, rodapé) e mostra o toast “Salvo”. Arrastar a barra de título moveu a janela
(+120,+64 px); duplo clique não maximizou (`IsZoomed=false`). Pedido de redimensionamento
300×300 resultou em 522×561 de moldura DWM (520×560 DIP de conteúdo).

Estados e controles percorridos em fake: prévia e lista de indicadores na ordem
configurada; alternar GPU/CPU/Clima atualiza a prévia e gera “Salvo”; setas ↑/↓ trocam a
ordem e ficam desabilitadas nas bordas; intervalos de Sensores (2/5/10 s) e Clima
(15/30/60 min) enviam `SetRefresh` e refletem o snapshot; “Atualizar agora” com localização
mostra “Dados atualizados”; durante o descanso de 5 min o botão continua habilitado e
mostra o tempo restante como texto secundário (“Clima em descanso · 4:59” → “4:56”), e um
clique (ou F5) atualiza os sensores e mostra “Sensores atualizados; clima em descanso”; o
botão só desabilita enquanto há um `RefreshNow` pendente; sem localização o botão permanece
habilitado. O foco que desaparece volta à raiz via `on_focus_lost`, preservando F5 e
Ctrl+1/2/3.

Clima: “Detectar por IP” mostra o aviso e só então habilita “Detectar” (envia
`UseIpLocation`); “Escolher cidade” mostra “Cidade”/“Buscar cidade...”; a busca fake “sao”
aguarda 500 ms e lista “São Paulo, São Paulo, BR”; setas/Enter selecionam; “Limpar
localização” abre confirmação inline (“Limpar”/“Cancelar”); links de atribuição são
`Role::Link`. Sistema: Aparência; switch “Iniciar com o Windows” com “Abre em segundo
plano, sem janela.”; cartão “Temperatura da CPU” com os oito estados de `HelperStatus`
(copy/ações cobertas por teste; em fake aparece ativo, “Remover auxiliar” pede confirmação
inline; “Ativar leitura da CPU” retorna `NotReady` inline em vermelho até a Tarefa 13);
“Posição dos indicadores” e fallback; rodapé com versão, Privacidade inline, “Abrir logs”
e atribuições.

### Ciclo de vida, foco e minimização forçada

- Botão Fechar e Esc: `monitor-de-barra-ui.exe` encerra; o núcleo permanece.
- Segunda instância com o painel aberto: continua apenas 1 `monitor-de-barra-ui.exe`; o
  evento `Focus` traz a janela existente para primeiro plano.
- Matar o principal com o painel aberto: a UI recebe desconexão do pipe e sai; o job object
  também a encerra (Tarefa 2 e smoke/validação final).
- `ShowWindow(SW_MINIMIZE)`: `IsIconic` fica verdadeiro e a UI encerra em até 1 s.
- `Win+D` (via `SendInput` com LWIN+D): neste Windows/GPUI a janela não recebe
  `WS_MINIMIZE` (`IsIconic=false`) porque `is_minimizable:false` remove `WS_MINIMIZEBOX`;
  o shell eleva a área de trabalho acima dela. O verificador de 1 s checa `IsIconic` e, se
  o primeiro plano for `Progman`/`WorkerW` cobrindo o centro da janela
  (`WindowFromPoint`/`GetAncestor`), trata como minimização forçada. Resultado: UI encerrou
  em ~1,9 s; o núcleo permaneceu. Clicar no desktop ao lado do painel não fecha.
- Primeira execução integrada: sem argumentos e sem localização abre direto na aba Clima;
  com localização manual o padrão seguinte é a aba Painel; `--tab` explícito vence.
- Link do PawnIO: o coordenador só inclui “Instalar PawnIO” (`https://pawnio.eu/`) em
  `attribution_links` para `DriverMissing`/`Error`/`Cancelled`; a UI só exibe no cartão da
  CPU nesses estados e filtra o link dos blocos gerais de atribuição.
- Abrir/fechar 20 vezes no build final: ver “Verificações adicionais” acima (20 PIDs
  novos, mesmo núcleo, 0 órfãos).

### Teclado e acessibilidade (AccessKit / UIA)

Navegação só com teclado (repetida em dados falsos e reais): Tab/Shift+Tab percorrem abas
e controles da aba ativa com anel de foco de 2 DIP na cor de destaque ajustada (contraste
≥ 4,5:1); controles desabilitados ficam fora da ordem de tabulação. Setas esquerda/direita
trocam abas e opções; Enter/Espaço ativam abas, botões, switches e opções; Ctrl+1/2/3
trocam de aba; F5 chama `RefreshNow { kind: None }`; Esc fecha; Enter na busca confirma a
cidade selecionada. `TextInput`: digitação, acentos, colagem (Ctrl+V com “São Paulo”),
Ctrl+A, Ctrl+C (clipboard conferido), Ctrl+X, Ctrl+V, Home/End/Delete/Backspace; IME e
acentos usam `EntityInputHandler` (UTF-16, seleção marcada,
`replace_and_mark_text_in_range`).

**Narrador:** `Narrator.exe` foi iniciado e ficou em execução durante a inspeção da Tarefa
12 (encerrado com Win+Ctrl+Enter no fim). O áudio não é capturável nesta sessão
automatizada, então **não houve verificação auditiva do Narrador**; a evidência objetiva
foi obtida com `UIAutomationClient` (`AutomationElement.FromHandle`) aba por aba:

- Janela `ControlType.Window`, nome “Monitor de Barra”; botão “Fechar”
  (`titlebar-close`).
- `TabList` (“Seções”) com `TabItem` “Painel” (`tab-panel`), “Clima” (`tab-climate`),
  “Sistema” (`tab-system`), `Selected=True/False` acompanhando a aba ativa; conteúdo em
  `TabPanel` (`tab-content`) com o nome da aba.
- Painel: grupo de prévia com leitura completa (“Prévia na barra de tarefas: GPU 45 °C;
  CPU 52 °C; Céu limpo · 28 °C.”), linhas como grupos (“GPU: 45 °C. Temperatura da GPU.
  Visível”), botões “Mover GPU para cima/baixo” (`move-gpu-up/down`…), switches “Mostrar
  GPU/CPU/Clima” (`switch-*`) com `Toggle=On/Off`, grupos “Intervalo dos sensores”/
  “Intervalo do clima” com `RadioButton` “2 s/5 s/10 s” e “15/30/60 min” (`sensors-*`,
  `weather-*`, `Selected=True/False`), botão “Atualizar agora” (`refresh-now`).
- Clima: grupo “Agora…” com condição/temperatura/horário, grupo “Localização”
  (`seg-location`) com “Detectar por IP”/“Escolher cidade” (`Selected`), grupo de
  consentimento IP com o texto do aviso, botão “Detectar cidade pelo IP” (`detect-ip`),
  campo `Edit` “Cidade” (`city-search-input`, `Value` acompanha o texto), resultados como
  botões “Escolher São Paulo, São Paulo, BR” com id estável por dados
  (`place-…-lat-long`), `Hyperlink` de atribuição com id por URL (`climate-link-…`).
- Sistema: grupos “Aparência”, “Posição dos indicadores”, “Ícones de fallback”, grupo da
  CPU (“Temperatura da CPU: 52 °C. Auxiliar de CPU em execução.”), botões “Remover
  auxiliar”/“Ativar leitura da CPU”, switch “Iniciar com o Windows” (`Toggle=Off/On`),
  “Privacidade” (`privacy-toggle`), “Abrir logs” (`open-logs`) e links de atribuição.
- Regiões vivas: o toast “Salvo” aparece como `StatusBar` de nome “Salvo” (`panel-toast`)
  uma vez por salvamento; erro de CPU indisponível aparece como `Text`/`Role::Alert` sem
  duplicar em banner global; leituras periódicas não criam regiões vivas nem são
  reanunciadas.
- **Limitação do GPUI 0.3.0:** `aria-disabled` não é exposto; controles desabilitados
  visualmente (setas nas bordas, botões durante pendência) não recebem
  clique/foco/teclado, mas a UIA os reporta com `enabled=True`.

### Dados reais (Tarefa 12, build de debug + release em 28/12/2026)

- GPU real: 41 °C (D3DKMT) exibido na prévia e na linha GPU; no build final
  `gpu_live_probe` leu 52 °C por D3DKMT e por NVML.
- CPU sem auxiliar: `Sem leitura` / “Auxiliar não instalado”; “O Windows não expõe a
  temperatura da CPU. O auxiliar usa o driver assinado PawnIO.” e “Ativar leitura da CPU”.
- Clima real (Open-Meteo): busca manual “São Paulo” retornou 5 resultados; a seleção
  mostrou “Agora em São Paulo, Distrito de Coimbra”, ícone de noite, “Céu limpo”, 5 °C,
  “Atualizado às 03:31” e toast “Salvo”; `config.json` e `weather-cache.json` gravados.
- Consentimento de IP: antes de escolher “Detectar por IP” não houve chamada a `ipwho.is`
  (clima “Localização não definida”, sem cache de IP); após “Detectar por IP” → “Detectar”,
  o clima passou a “Agora em Belo Horizonte, Minas Gerais”, 23 °C, e `config.json` passou a
  `location.type = "ip"`. No build final, com config temporária e localização `unset`, a
  pasta permaneceu vazia antes de qualquer salvamento.
- Início com o Windows (registro real, Tarefa 12): ligar gravou
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MonitorDeBarra =
  "C:\...\target\debug\monitor-de-barra.exe --autostart"` e o snapshot confirmou o switch
  com “Salvo”; desligar removeu tanto `Run\MonitorDeBarra` quanto
  `StartupApproved\Run\MonitorDeBarra` (conferido com `reg query`; ausentes ao fim).
- “Abrir logs” criou `logs` e respondeu sem erro; “Privacidade” exibiu o texto inline.
- TextInput real: colagem de “São Paulo” com acentos, Ctrl+A/C/X/V, setas, Home/End/
  Delete/Backspace; “Nenhuma cidade encontrada.” apareceu para “ao paul”.

## Bandeja, faixa e ícones — evidências ao vivo

- **Faixa (Tarefa 9):** `strip_demo` na barra real: `inspect-taskbar.ps1` →
  `found=true, visible=true, parent_ok=true, rect 1970,1400..2204,1432, tray 2206..2560,
  buttons_right=1611, overlaps_batteryhub=false`; evento `PlacementChanged(Full)`;
  hover e clique esquerdo em segmento (`HoverChanged`, `SegmentClicked(Cpu)`); clique
  direito abriu o menu nativo (“Abrir configurações”, “Atualizar agora”, separador, “Sair”)
  e Esc fechou; o clique em um item do menu não foi acionado ao vivo (mapeamento testado).
  Após matar o demo: `found=false`, exit 1 e nenhuma janela `MonitorDeBarra.*` órfã.
- **Captura visual da faixa:** recorte real da barra em `docs/screenshots/strip.png`
  (tema escuro, modo fake, dados da Tarefa 11). O tema claro real da barra não foi
  capturado (alternar `SystemUsesLightTheme` alteraria o Windows do usuário sem
  autorização); o demo `--light` e o teste de pixel
  `light_and_dark_themes_use_opposite_text_colors` cobrem as cores; o rodapé da Tarefa 9
  registra a ressalva de que o demo `--light` foi capturado sobre barra escura real.
- **Fallback e bandeja (Tarefas 9/11):** `taskbar_live` cobre `TrayOnly -> Hidden` em
  146 ms, retorno a `Full` em 10,25 s e encerramento seguro com menu aberto (`WM_CLOSE`
  sem travar; `shutdown` com menu aberto em 17,8 ms). Em modo fake com configs
  `tray_only` + `numeric`, `tray_only` + `single` e `taskbar_preferred`, o script da
  Tarefa 11 confirmou: faixa oculta em `TrayOnly` (`found=true, visible=false,
  parent_ok=true`), faixa visível em `taskbar_preferred` (`rect 1970,1400..2204,1432`),
  3 botões numéricos no overflow (“Clima: Céu limpo · 28 °C”, “CPU 52 °C”, “GPU 45 °C”),
  1 botão único com dica “GPU 45° · CPU 52° · Clima 28°” e ícone principal na faixa
  visível; após `WM_CLOSE`, 0 ícones remanescentes e 0 processos. Registro real
  (`HKCU\...\Run\MonitorDeBarra`) permaneceu ausente durante todos os casos fake.
- **Tema e foco:** `SystemUsesLightTheme=0` (barra escura) na máquina; troca de tema do
  painel verificada; troca de tema do Windows ao vivo não testada.
- **Menus/itens:** abrir/fechar menu nativo da bandeja e da faixa verificado; o clique
  real em itens específicos do menu (Abrir configurações, GPU/CPU/Clima, Atualizar agora,
  Sair) não foi automatizado ao vivo — apenas o mapeamento puro e o encaminhamento por
  eventos/backend em testes.

## Auxiliar de CPU — Tarefa 13 (sintético + CLI não elevada)

Status: implementação, testes sintéticos e caminho não elevado concluídos. A validação
manual com UAC, `winget`, SCM e `%ProgramFiles%` reais **não foi executada** nem simulada
como sucesso; depende de autorização explícita do usuário.

### Cobertura sintética (sem UAC, winget, SCM ou Program Files)

- `setup_cpu` (17): `service_bin_path_uses_program_files_cpu_helper`,
  `required_files_lists_helper_and_three_pawnio_files`,
  `missing_required_files_detects_complete_and_incomplete_package_layout`,
  `resolve_source_file_falls_back_to_repo_helper_pawnio_in_dev_layout`,
  `copy_helper_files_copies_required_and_optional_notice`,
  `remove_helper_dir_only_deletes_folders_with_our_files`,
  `failed_service_removal_preserves_helper_folder_and_reports_partial_removal`,
  `exit_code_to_status_maps_all_documented_codes`,
  `setup_error_maps_to_cli_exit_codes`, `setup_command_args_and_mode_parsing`,
  `setup_stage_labels_are_stable`, `winget_arguments_match_plan`,
  `find_winget_searches_path_then_local_appdata`,
  `wait_for_condition_uses_virtual_clock_until_timeout`,
  `reading_poll_accepts_ok_and_unsupported_and_times_out_on_publisher_errors`,
  `is_admin_returns_bool_without_panicking`,
  `setup_log_appends_stage_and_exit_lines_inside_config_dir`.
- `state` (3): `cpu_helper_commands_validate_to_helper_actions`,
  `plan_helper_request_handles_busy_noop_and_start`,
  `helper_status_from_reading_maps_ipc_results`.
- `backend` (6, com `MockPorts`): `activate_helper_marks_installing_launches_and_completes_after_finish`,
  `helper_exit_zero_maps_ipc_reading_to_status_and_keeps_ok`,
  `helper_exit_errors_publish_status_and_reply_internal_or_cancelled` (códigos 2, 3, 4, 5,
  6, 11, 1223, -1, -2, 1), `remove_helper_marks_removing_and_sets_not_installed_on_code_10`,
  `helper_requests_are_busy_while_pending_and_noop_when_already_in_target_state`,
  `helper_finish_after_disconnect_updates_state_and_stale_events_are_ignored`.
- `monitor-cputemp` (1): `module_candidates_prefer_installed_pawnio_subfolder`.

### Caminho real não elevado (Tarefa 13 em debug; repetido na Tarefa 14 em release)

`monitor-de-barra.exe --cpu-setup` e `--cpu-remove` com config temporária e sessão sem
privilégio retornaram `6`, sem criar janela, bandeja, painel ou processo residual, e
gravaram em `logs\setup.log` apenas `mode`, `stage=checking`, `error=not_admin` e
`code=6`. Nada tocou PawnIO, `winget`, SCM ou `%ProgramFiles%`. `monitor-cputemp.exe
--once` sem elevação terminou com código 1 e a mensagem de driver PawnIO ausente.

## Segurança de UAC e do sistema

- Nenhum prompt de UAC foi aberto ou aceito em nenhuma tarefa (1 a 14). Nenhuma
  instalação/remoção elevada, criação de serviço, instalação de driver ou cópia para
  `%ProgramFiles%` foi executada.
- Os fluxos elevados reais (`Ativar leitura da CPU`, `Remover auxiliar`, `winget`,
  Serviço `MonitorDeBarraCpu`, `monitor-cputemp.exe --once` elevado) usam fakes nos testes
  e só serão executados com o usuário presente e autorização explícita.
- A CLI `--cpu-setup`/`--cpu-remove` não elevada foi executada de propósito como teste
  negativo: retorna 6 antes de qualquer efeito.
- O registro real `HKCU\...\Run\MonitorDeBarra` foi ligado e desligado pela UI apenas na
  Tarefa 12 (com verificação de remoção ao final). Na Tarefa 14, smoke, medições e
  validações rodaram com `MONITOR_DE_BARRA_FAKE=1` ou com o caminho real sem salvar
  (`--hidden`, config temporária vazia); `Run` e `StartupApproved` permaneceram ausentes.
- O Explorer não foi reiniciado; nenhuma chave de tema ou configuração do Windows foi
  alterada.

## Empacotamento final

- `scripts/collect-licenses.ps1` → `LICENSES OK: 291 crates, 516 arquivos copiados` (+10
  `NOTICE.txt` para crates sem arquivo no pacote publicado; 12 textos canônicos +
  `licenses/INDEX.md` = 13 arquivos na raiz; 539 arquivos em `licenses/`).
- `scripts/package.ps1` → **PASS**: `dist/monitor-de-barra-v0.1.0-win-x64.zip`, **559
  entradas** (20 entradas originais + 539 de `licenses/`), três executáveis na raiz,
  `pawnio/`, `licenses/` e docs atualizados.
- Tamanho final do zip: **7.840.542 bytes**.
- SHA-256 final do zip: **`71996d13fb91986d6b61d1520e7063e044cb9814b46020d3da325767b309b3a2`**.
- O zip é gerado a partir deste commit; como um arquivo não pode conter o próprio
  SHA-256, esta seção no repositório registra o tamanho e o hash do arquivo entregue
  (a cópia interna de `docs/TESTING.md` no zip traz esta redação sem o hash).

## Pendências explícitas (não verificadas)

| Item | Situação | Observação |
|---|---|---|
| UAC real: instalar auxiliar | **Pendente** de autorização explícita | Clicar “Ativar leitura da CPU”, aceitar UAC, confirmar PawnIO via `winget`, serviço `MonitorDeBarraCpu` e UI passando por “Instalando…” até ativo |
| UAC real: `monitor-cputemp.exe --once` elevado e ±2 °C | **Pendente** | Comparar com Windows/HWiNFO/BatteryHub; confirmar atualização a cada 5 s na faixa |
| UAC real: cancelar e remover | **Pendente** | Cancelar UAC → “A instalação foi cancelada.”; remover → serviço e pasta do auxiliar somem, PawnIO permanece, UI volta a “Ativar leitura da CPU” |
| Reinício do Explorer (`TaskbarCreated`) | **Pendente** | Exige autorização; caminho implementado e compilado, não disparado ao vivo |
| Windows 10 22H2 | **Pendente** | Sem VM/PC real; fallback existe, faixa não prometida |
| Faixa sem vão com janela real ocupando o espaço | **Pendente** | Geometria e histerese cobertas por testes unitários e `taskbar_live` cobre `TrayOnly`; falta ocupar o vão ao vivo por 3 s e ver a volta em ≥10 s |
| BatteryHub com widget visível | **Pendente** | BatteryHub 1.1.5 instalado, mas `WirelessBatteryWidget` invisível nas sondagens; sobreposição real não exercitada |
| Intel GPU / AMD GPU | **Pendente / não suportado (Intel)** | Só RTX 5070 testada; Intel GPU fica `—` por design; AMD D3DKMT não testado nesta máquina |
| CPU Intel (módulo `IntelMSR.bin`) | **Pendente** | Fórmulas testadas unitariamente; sem hardware Intel nesta máquina |
| DPI 150% | **Pendente** | Testes unitários de escala 1,5/2,0 e manifest per-monitor v2; ao vivo só 100% |
| Dois monitores (barra secundária) e DPI diferente entre monitores | **Pendente** | Seleção de monitor, fallback do monitor ausente, arrasto e distâncias por monitor cobertos por testes unitários, de backend e de UI; falta validar ao vivo com 2+ monitores, barra `Shell_SecondaryTrayWnd` e DPI diferente entre telas |
| Identidade do monitor (`\\.\DISPLAYn`) após trocar cabos/portas, drivers ou topologia | **Limitação conhecida; validação pendente** | O Windows pode reatribuir `\\.\DISPLAYn`; a escolha salva e as posições por dispositivo podem então apontar para outro painel. Reselecione o monitor em Sistema → Posição dos indicadores → Monitor. A escolha aprovada no design usa o nome do dispositivo |
| Outras taxas de atualização | **Pendente** | Só 180 Hz medida; orçamento de CPU normalizado para 60 Hz |
| Tema claro real da barra / troca de tema do Windows | **Pendente** | Só barra escura (`SystemUsesLightTheme=0`) ao vivo; tema claro coberto por teste de pixel e demo `--light` (ressalva da Tarefa 9) |
| Alto Contraste e mudança de aparência do Windows ao vivo | **Pendente** | `Palette::high_contrast`/`resolve` testados; tema do painel trocado pela UI em fake, não com o Windows em Alto Contraste |
| Suspensão/retomada de energia ao vivo | **Pendente** | `Resumed` e refresh atrasado cobertos por testes; `WM_POWERBROADCAST` real não exercitado |
| Clique real em itens dos menus nativos (faixa e bandeja) | **Pendente** | Menus abertos/fechados ao vivo; seleção coberta por mapeamento puro/testes |
| Troca em tempo real para ícones numéricos/único pela UI | **Pendente** | Modos verificados em processos separados (Tarefa 11) e por testes; não houve clique ao vivo na UI observando os ícones da bandeja mudarem |
| Offline real (sem rede) e `Retry-After` real | **Pendente** | Testes unitários, cache e WinHTTP local cobrem; desligar a rede exige autorização |
| Reinstalar sobre instalação existente / atualização de versão | **Pendente** | Sem instalador; não testado sobrescrever pasta em uso |
| Narrador com áudio | **Pendente** | Processo iniciado e árvore UIA/AccessKit inspecionada; sem captura de áudio nesta sessão |
| `aria-disabled` em controles desabilitados | **Limitação da pilha oficial** | GPUI 0.3.0 não expõe `aria-disabled`; comportamento funcional de desabilitado ok |
| Orçamentos de memória/CPU | **PASS nos orçamentos finais confirmados pelo usuário em 28/12/2026; tetos originais não atingidos** | Orçamentos finais (controlador, 28/12/2026, confirmados pelo usuário em 28/12/2026): núcleo ≤ 10 MB privados (medido 8,07–8,46 MB, incluindo a execução de confirmação 8,46/32,97), ≤ 35 MB WS (31,4–33,0 MB), ≤ 0,8% de um núcleo (0,54–0,77%); painel ≤ 80 MB privados (75,4–76,0) e ≤ 60 MB WS (57,2–59,0). Os tetos originais (8 MB/25 MB/0,1%; painel 60→70 MB) não são atingidos; opções (painel Win32, probe em processo separado, GDI, cadência UIA maior) em `docs/PERF.md`. A rodada final de correções não alterou memória/CPU de forma material (mudanças de comportamento/UI/docs; faixa com um passe de alfa por repaint) |
| Assinatura de código / SmartScreen | **Não aplicável nesta versão** | Binários sem assinatura; aviso do SmartScreen pode aparecer |
