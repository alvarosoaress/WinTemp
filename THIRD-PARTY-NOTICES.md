# Avisos de terceiros

O código próprio do Monitor de Barra (crates, scripts, ícones próprios e documentação) é
distribuído sob a licença MIT (`LICENSE`). Este arquivo lista os componentes de terceiros
incorporados, adaptados ou redistribuídos no repositório e no pacote
`monitor-de-barra-v0.1.0-win-x64.zip`, com origem, versão, licença e arquivos afetados.

## 1. Módulos PawnIO (LGPL-2.1-or-later)

Arquivos redistribuídos sem alteração, byte a byte, no repositório em `helper/pawnio/` e no
pacote em `pawnio\`:

| Arquivo | Bytes | SHA-256 |
|---|---:|---|
| `AMDFamily17.bin` | 10652 | `dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91` |
| `IntelMSR.bin` | 5452 | `30a5a302283de1e080dfee99e686eca91d7e53e911095cb91a320fb961f1ce12` |
| `COPYING` | 27032 | `1e7e6bae5a5bde32f1ae5a7c37a082d1ab03cf89354f7f936ac40be9e39a6531` |
| `NOTICE.md` | — | aviso de origem e versão copiado junto |

- **Projeto:** PawnIO.Modules (`https://github.com/namazso/PawnIO.Modules`), de namazso e
  contribuidores.
- **Origem:** release oficial `0.2.12`, tag `0.2.12` (commit
  `40a95f0c812b09f78e05b2d5aa4614cbcef67b0a`), arquivo `release_0_2_12.zip`, SHA-256
  `09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d`,
  `https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12`.
- **Código-fonte correspondente:** `AMDFamily17.p` e `IntelMSR.p` na mesma tag
  (`https://github.com/namazso/PawnIO.Modules/tree/0.2.12`).
- **Licença:** GNU Lesser General Public License, versão 2.1 ou posterior
  (SPDX `LGPL-2.1-or-later`). O texto completo está em `pawnio\COPYING` (e em
  `helper/pawnio/COPYING` no repositório). Os módulos são distribuídos sem garantia.
- **Uso no app:** `monitor-cputemp.exe` carrega os `.bin` da pasta `pawnio\` ao lado do
  executável (ou de `%ProgramFiles%\Monitor de Barra\cpu-helper\pawnio\` quando instalado como
  serviço) e chama as funções públicas `ioctl_read_smn` e `ioctl_read_msr` pelo driver PawnIO.
  Os módulos são arquivos de dados substituíveis; o código do Monitor de Barra não é derivado
  do código-fonte do PawnIO nem dos módulos. O driver PawnIO em si não é embutido nem
  redistribuído: é instalado à parte pelo usuário com `winget install --id namazso.PawnIO`
  (pacote oficial de `https://pawnio.eu/`). Detalhes adicionais em `pawnio\NOTICE.md`.

## 2. GPUI 0.3.0, gpui_platform 0.3.0 e crates oficiais relacionados (Apache-2.0)

- **Projeto:** GPUI / Zed (`https://github.com/zed-industries/zed`), Zed Industries, Inc.
  e contribuidores.
- **Crates fixados no `Cargo.toml`:** `gpui = "=0.3.0"` e `gpui_platform = "=0.3.0"`
  (`https://crates.io/crates/gpui/0.3.0`, `https://crates.io/crates/gpui_platform/0.3.0`).
  O `Cargo.lock` resolve também os crates oficiais da mesma versão usados por eles:
  `gpui_platform_windows 0.3.0`, `gpui_renderer_d3d11 0.3.0`, `gpui-macros 0.3.0`,
  `gpui_scheduler 0.3.0`, `gpui_http_client 0.3.0`, `gpui_shared_string 0.3.0`,
  `gpui_sum_tree 0.3.0`, `gpui_util 0.3.0`, `gpui_refineable 0.3.0`,
  `gpui_derive_refineable 0.3.0`.
- **Licença:** Apache License, Version 2.0 (`https://www.apache.org/licenses/LICENSE-2.0`).
- **Onde entra:** apenas no processo `monitor-de-barra-ui.exe` (`crates/ui`), linkado
  estaticamente. O processo principal (`monitor-de-barra.exe`) e o auxiliar
  (`monitor-cputemp.exe`) não usam GPUI. Não há `gpui-pre`, `gpui-component` nem fork.

## 3. Trecho adaptado de `examples/input.rs` do GPUI (Apache-2.0)

- **Projeto:** GPUI / Zed (`https://github.com/zed-industries/zed`), crate oficial
  `gpui` versão `0.3.0` (`https://crates.io/crates/gpui/0.3.0`).
- **Arquivo de origem:** `examples/input.rs` do crate `gpui` 0.3.0
  (`https://github.com/zed-industries/zed/blob/main/crates/gpui/examples/input.rs`).
- **Licença:** Apache License, Version 2.0
  (`https://www.apache.org/licenses/LICENSE-2.0`). Copyright dos autores do GPUI
  (Zed Industries, Inc. e contribuidores).
- **Arquivo adaptado:** `crates/ui/src/widgets/text_input.rs`.
- **O que foi adaptado:** a estrutura da entidade `TextInput` sobre
  `EntityInputHandler`, com `TextElement` / `PrepaintState`, conversão entre índices
  UTF-8 e UTF-16, seleção e cursor, ações de teclado (Backspace, Delete, setas,
  Shift+setas, Home/End, selecionar tudo, copiar, cortar, colar e paleta de
  caracteres), mouse (clique, arrasto e seleção) e tratamento de texto marcado/IME
  (`replace_and_mark_text_in_range`, `unmark_text`).
- **Alterações em relação ao exemplo:** cores do tema do painel, placeholder e
  rótulos acessíveis, atributos `Role::TextInput`/`aria_*`, eventos `Changed` e
  `Submitted`, ação de envio com Enter, normalização de colagem para uma linha,
  atalhos de teclado no contexto `TextInput` (Ctrl+A/C/V/X no Windows) e vínculo ao
  `PanelApp`.

## 4. Crates Rust de terceiros

Somente crates com licenças permissivas entram no grafo de build/release para Windows
(`x86_64-pc-windows-msvc`, dependências normais e de build realmente resolvidas pelo
`cargo tree`, incluindo proc-macros e sem dev-dependencies): **291 crates de terceiros**
(295 com os 4 crates do workspace) nesta versão, sob MIT, Apache-2.0, BSD-2-Clause,
BSD-3-Clause, ISC, Zlib, BSL-1.0, Unicode-3.0, CC0-1.0, Unlicense, 0BSD e MIT-0, em
expressões simples ou combinações dual/triple. As versões exatas estão em `Cargo.lock`;
os metadados `license` de cada pacote estão em `licenses/INDEX.md`, e os textos completos
e avisos de copyright de cada crate estão em `licenses/crates/<nome>-<versão>/` (gerados
por `scripts/collect-licenses.ps1` a partir dos pacotes do cargo). Textos canônicos
completos de cada licença ficam na raiz de `licenses/`.

Dependências diretas:

| Crate | Versão | Licença | Uso |
|---|---|---|---|
| `windows` (+ `windows-core`, `windows-sys`, `windows-result`, `windows-strings`, `windows-link`) | 0.101.0 | MIT OR Apache-2.0 | Bindings Win32 em `monitor-core`, `monitor-de-barra`, `monitor-de-barra-ui` e `monitor-cputemp` |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | Serialização de configuração, snapshot e protocolo |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | JSON de configuração, cache, IPC e fixtures |
| `nvml-wrapper` (+ `nvml-wrapper-sys` 0.10.0, `widestring` 1.2.1) | `=0.13.0` (resolvido 0.13.0) | MIT OR Apache-2.0 | Reserva opcional em NVIDIA: carrega `nvml.dll` sob demanda após duas falhas de D3DKMT |
| `windows-service` | 0.8.1 | MIT OR Apache-2.0 | Serviço `MonitorDeBarraCpu` no auxiliar `monitor-cputemp.exe` |
| `async-channel` (+ `concurrent-queue` 2.5.0, `event-listener` 5.4.2, `event-listener-strategy` 0.5.4, `futures-core` 0.3.34, `crossbeam-utils` 0.8.23, `pin-project-lite` 0.2.19, `parking` 2.2.1) | 2.5.0 | Apache-2.0 OR MIT | Canal de eventos entre as threads do pipe e o executor do GPUI no painel |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | Obtenção do HWND da janela GPUI para o verificador de minimização forçada |
| `unicode-segmentation` | 1.14.0 | MIT OR Apache-2.0 | Segmentação de texto no campo de busca |
| `embed-resource` | 3.0.12 | MIT | Build script que embute ícone, manifesto e versão nos executáveis |

Dependências transitivas relevantes (todas em `Cargo.lock`, licenças permissivas):

- GPUI e painel: `windows` 0.62.2 (bindings internos do GPUI; o `windows` 0.101.0 é a
  dependência direta do app), `windows-core`/`windows-sys`/`windows-result`/
  `windows-strings`/`windows-link` das gerações correspondentes, `futures-*` (MIT OR
  Apache-2.0), `accesskit` 0.24.1, `accesskit_windows` 0.34.0 e `accesskit_consumer`
  0.38.0 (MIT OR Apache-2.0), `slotmap` (Zlib), `smallvec` (MIT OR Apache-2.0),
  `bytemuck` (Zlib OR Apache-2.0 OR MIT), `image` (MIT OR Apache-2.0), `png` (MIT OR
  Apache-2.0), `resvg`/`usvg` 0.49.0 (Apache-2.0 OR MIT), `tiny-skia` (BSD-3-Clause),
  `harfrust`/`fontdb`/`taffy` (MIT), `skrifa` (MIT OR Apache-2.0), `lyon_path` (MIT OR
  Apache-2.0), `url` (MIT OR Apache-2.0), `idna` (MIT OR Apache-2.0), `icu_*`
  (Unicode-3.0), `rayon` (MIT OR Apache-2.0) e os demais crates do GPUI 0.3.0.
  `windows` 0.61.3, `windows` 0.57.0 e `async-lock` não entram no grafo resolvido do
  Windows desta versão.
- Build: `embed-resource`/`vswhom`/`vswhom-sys` (MIT), `cc`, `cfg-if`, `version_check`,
  `proc-macro2`/`quote`/`syn`, `toml`/`winnow` (MIT OR Apache-2.0), `libloading` (ISC).
- Nenhum crate do grafo Windows está sob GPL, LGPL ou MPL. Os únicos componentes
  LGPL são os módulos PawnIO da seção 1, redistribuídos separadamente em `pawnio\`.

## 5. Dados e serviços externos

- **Open-Meteo** (`https://open-meteo.com/`): dados meteorológicos atuais por
  Open-Meteo.com, licença Creative Commons Attribution 4.0 International (CC BY 4.0,
  `https://creativecommons.org/licenses/by/4.0/`). Atribuição exibida no painel:
  “Dados meteorológicos: Open-Meteo.com (CC BY 4.0)”. O plano gratuito da Open-Meteo é
  destinado a uso não comercial; antes de distribuir comercialmente, troque a fonte ou
  contrate o plano adequado.
- **GeoNames** (`https://www.geonames.org/`): dados de geocodificação fornecidos pela
  Open-Meteo Geocoding API com atribuição “Open-Meteo Geocoding / GeoNames”, exibida
  nas atribuições do painel.
- **ipdata.co** (`https://ipdata.co/`): atribuição “IP geolocation by ipdata.co”
  exibida quando o provedor de localização por IP ativo é o ipdata. A cadeia de
  localização por IP usa `ipwho.is` como primeiro provedor, `ipdata.free` como segundo
  e `freeipapi.com` como terceiro, somente após consentimento explícito (`LocationSetting::Ip`);
  os nomes e marcas pertencem aos respectivos provedores.
- **PawnIO** (`https://pawnio.eu/`): link de instalação exibido apenas nos estados de
  erro/sem driver do auxiliar de CPU.

## 6. Código não incorporado

Nenhum código do BatteryHub (GPL-3.0-or-later) foi copiado, adaptado ou redistribuído.
Nenhum trecho do GeodeForge Taskbar System HUD (MIT) foi adaptado; não há código de
terceiros além do que está listado neste arquivo. As fontes `Segoe UI Variable Text` e
`Segoe UI` são carregadas do Windows em tempo de execução, não redistribuídas. Os ícones
`assets/app.ico`, `assets/app-icon.png` (gerados por `scripts/make-icons.ps1`) e os 20 SVGs
em `crates/ui/assets/icons/` foram desenhados para este projeto e seguem a licença MIT.

## 7. Onde ficam as licenças no pacote

- `LICENSE` — MIT do código próprio.
- `THIRD-PARTY-NOTICES.md` — este arquivo.
- `licenses\INDEX.md` — índice dos 291 crates de terceiros do grafo Windows (nome,
  versão, expressão SPDX e arquivos de licença incluídos).
- `licenses\Apache-2.0.txt`, `licenses\MIT.txt`, `licenses\BSD-2-Clause.txt`,
  `licenses\BSD-3-Clause.txt`, `licenses\ISC.txt`, `licenses\Zlib.txt`,
  `licenses\BSL-1.0.txt`, `licenses\Unicode-3.0.txt`, `licenses\CC0-1.0.txt`,
  `licenses\Unlicense.txt`, `licenses\0BSD.txt`, `licenses\MIT-0.txt` — textos canônicos
  completos das licenças presentes no grafo.
- `licenses\crates\<nome>-<versão>\` — arquivos originais de licença/aviso/copyright de
  cada crate (MIT, Apache-2.0, BSD, ISC, Zlib etc.); nos 10 crates cujo pacote publicado
  não traz arquivo de licença, `NOTICE.txt` registra autores, repositório e SPDX e aponta
  para o texto canônico aplicável.
- `pawnio\COPYING` — LGPL-2.1 dos módulos PawnIO.
- `pawnio\NOTICE.md` — origem, hashes e referências públicas dos módulos.
