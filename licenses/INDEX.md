# Licenças de terceiros — índice

Gerado por `scripts/collect-licenses.ps1` a partir de `cargo tree --workspace --target x86_64-pc-windows-msvc --edges normal,build` e `cargo metadata`.

Crates de terceiros no grafo de build do Windows (dependências normais e de build, incluindo proc-macros): **291**.
Arquivos de licença/aviso copiados dos pacotes do cargo: **516**.

## Textos canônicos completos

- `Apache-2.0.txt` — Apache License 2.0
- `MIT.txt` — MIT License (template; o copyright de cada crate está no arquivo do crate)
- `BSD-2-Clause.txt`, `BSD-3-Clause.txt`, `ISC.txt`, `Zlib.txt`, `BSL-1.0.txt`, `0BSD.txt`, `MIT-0.txt`, `CC0-1.0.txt`, `Unlicense.txt`, `Unicode-3.0.txt`

## Expressões SPDX no grafo

| Expressão | Crates |
|---|---:|
| MIT OR Apache-2.0 | 148 |
| MIT | 39 |
| Apache-2.0 OR MIT | 23 |
| Unicode-3.0 | 22 |
| Apache-2.0 | 12 |
| MIT/Apache-2.0 | 10 |
| Unlicense OR MIT | 8 |
| BSD-3-Clause | 5 |
| MIT OR Apache-2.0 OR Zlib | 4 |
| Zlib OR Apache-2.0 OR MIT | 3 |
| Apache-2.0/MIT | 2 |
| BSD-2-Clause OR Apache-2.0 OR MIT | 2 |
| BSD-3-Clause OR Apache-2.0 | 2 |
| MIT OR Zlib OR Apache-2.0 | 2 |
| Zlib | 2 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 1 |
| 0BSD OR MIT OR Apache-2.0 | 1 |
| Apache-2.0 / MIT | 1 |
| Apache-2.0 OR BSL-1.0 | 1 |
| BSD-2-Clause | 1 |
| CC0-1.0 OR MIT-0 OR Apache-2.0 | 1 |
| ISC | 1 |

## Crates sem arquivo de licença no pacote publicado

- `accesskit 0.24.1` — MIT OR Apache-2.0 — The AccessKit contributors — https://github.com/AccessKit/accesskit
- `accesskit_consumer 0.38.0` — MIT OR Apache-2.0 — The AccessKit contributors — https://github.com/AccessKit/accesskit
- `accesskit_windows 0.34.0` — MIT OR Apache-2.0 — The AccessKit contributors — https://github.com/AccessKit/accesskit
- `lyon_geom 1.0.20` — MIT OR Apache-2.0 — Nicolas Silva <nical@fastmail.com> — https://github.com/nical/lyon
- `lyon_path 1.0.19` — MIT OR Apache-2.0 — Nicolas Silva <nical@fastmail.com> — https://github.com/nical/lyon
- `profiling 1.0.18` — MIT OR Apache-2.0 — Philip Degarmo <aclysma@gmail.com> — https://github.com/aclysma/profiling
- `profiling-procmacros 1.0.18` — MIT OR Apache-2.0 — Philip Degarmo <aclysma@gmail.com> — https://github.com/aclysma/profiling
- `seahash 4.1.0` — MIT — ticki <ticki@users.noreply.github.com>; Tom Almeida <tom@tommoa.me> — https://gitlab.redox-os.org/redox-os/seahash
- `svg_fmt 0.4.5` — MIT/Apache-2.0 — Nicolas Silva <nical@fastmail.com> — https://github.com/nical/rust_debug
- `taffy 0.16.1` — MIT — Alice Cecile <alice.i.cecile@gmail.com>; Johnathan Kelley <jkelleyrtp@gmail.com>; Nico Burns <nico@nicoburns.com> — https://github.com/DioxusLabs/taffy

Para esses crates, `crates/<nome>-<versão>/NOTICE.txt` registra autores, repositório e expressão SPDX; os textos canônicos ficam na raiz de `licenses/`.

## Crates

| Crate | Versão | Licença (SPDX) | Arquivos em `licenses/crates/<crate>-<versão>/` |
|---|---|---|---|
| `accesskit` | 0.24.1 | MIT OR Apache-2.0 | NOTICE.txt |
| `accesskit_consumer` | 0.38.0 | MIT OR Apache-2.0 | NOTICE.txt |
| `accesskit_windows` | 0.34.0 | MIT OR Apache-2.0 | NOTICE.txt |
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | LICENSE-0BSD, LICENSE-APACHE, LICENSE-MIT |
| `aho-corasick` | 1.1.5 | Unlicense OR MIT | COPYING, LICENSE-MIT, UNLICENSE |
| `anyhow` | 1.0.105 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `arrayref` | 0.3.9 | BSD-2-Clause | LICENSE |
| `arrayvec` | 0.7.9 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `async-channel` | 2.5.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `async-task` | 4.8.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `autocfg` | 1.5.2 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `backtrace` | 0.3.77 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `base64` | 0.23.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `bit_field` | 0.10.4 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `bytemuck` | 1.25.2 | Zlib OR Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT, LICENSE-ZLIB |
| `bytemuck_derive` | 1.12.1 | Zlib OR Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT, LICENSE-ZLIB |
| `byteorder` | 1.5.1 | Unlicense OR MIT | COPYING, LICENSE-MIT, UNLICENSE |
| `byteorder-lite` | 0.1.0 | Unlicense OR MIT | LICENSE-MIT, UNLICENSE |
| `bytes` | 1.12.2 | MIT | LICENSE |
| `cc` | 1.16.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `color_quant` | 1.1.0 | MIT | LICENSE |
| `concurrent-queue` | 2.5.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `convert_case` | 0.10.0 | MIT | LICENSE |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `crossbeam-deque` | 0.8.8 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `crossbeam-epoch` | 0.9.21 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `crossbeam-utils` | 0.8.23 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `darling` | 0.20.11 | MIT | LICENSE |
| `darling_core` | 0.20.11 | MIT | LICENSE |
| `darling_macro` | 0.20.11 | MIT | LICENSE |
| `data-url` | 0.3.2 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `derive_more` | 2.1.1 | MIT | LICENSE |
| `derive_more-impl` | 2.1.1 | MIT | LICENSE |
| `displaydoc` | 0.2.7 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `dunce` | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | LICENSE |
| `dyn-clone` | 1.0.20 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `either` | 1.19.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `embed-resource` | 3.0.12 | MIT | LICENSE |
| `enumn` | 0.1.14 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `equivalent` | 1.0.3 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `etagere` | 0.2.15 | MIT/Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `euclid` | 0.22.14 | MIT OR Apache-2.0 | COPYRIGHT, LICENSE-APACHE, LICENSE-MIT |
| `event-listener` | 5.4.2 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `event-listener-strategy` | 0.5.4 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `exr` | 1.74.3 | BSD-3-Clause | LICENSE.md |
| `fax` | 0.2.7 | MIT | LICENSE |
| `fdeflate` | 0.3.7 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `find-msvc-tools` | 0.1.18 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `flate2` | 1.2.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `float-cmp` | 0.9.0 | MIT | LICENSE |
| `flume` | 0.12.0 | Apache-2.0/MIT | LICENSE-APACHE, LICENSE-MIT |
| `fnv` | 1.0.7 | Apache-2.0 / MIT | LICENSE-APACHE, LICENSE-MIT |
| `foldhash` | 0.2.0 | Zlib | LICENSE |
| `fontdb` | 0.24.0 | MIT | LICENSE |
| `font-types` | 0.12.7 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `form_urlencoded` | 1.2.3 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures-channel` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures-core` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures-executor` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures-io` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures-macro` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures-sink` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures-task` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `futures-util` | 0.3.34 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `getrandom` | 0.3.4 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `getrandom` | 0.4.4 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `gif` | 0.14.2 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `gpui` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_derive_refineable` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_http_client` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_platform` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_platform_windows` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_refineable` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_renderer_d3d11` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_scheduler` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_shared_string` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_sum_tree` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui_util` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `gpui-macros` | 0.3.0 | Apache-2.0 | LICENSE-APACHE |
| `half` | 2.7.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `harfrust` | 0.12.0 | MIT | LICENSE |
| `hash32` | 0.3.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `hashbrown` | 0.16.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `hashbrown` | 0.17.2 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `heapless` | 0.9.4 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `heck` | 0.5.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `http` | 1.6.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `http-body` | 1.1.0 | MIT | LICENSE |
| `icu_collections` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_locale_core` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_locale_fallback` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_locale_fallback_data` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_normalizer` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_normalizer_data` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_properties` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_properties_data` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_provider` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_segmenter` | 2.4.0 | Unicode-3.0 | LICENSE |
| `icu_segmenter_data` | 2.4.0 | Unicode-3.0 | LICENSE |
| `ident_case` | 1.0.1 | MIT/Apache-2.0 | LICENSE |
| `idna` | 1.1.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `idna_adapter` | 1.2.2 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `image` | 0.25.10 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `imagesize` | 0.15.0 | MIT | LICENSE |
| `image-webp` | 0.2.5 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `indexmap` | 2.15.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `inventory` | 0.3.29 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `itertools` | 0.14.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `itoa` | 1.0.19 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `jiff` | 0.2.46 | Unlicense OR MIT | COPYING, LICENSE-MIT, UNLICENSE |
| `jiff-core` | 0.1.8 | Unlicense OR MIT | COPYING, LICENSE-MIT, UNLICENSE |
| `jiff-tzdb` | 0.1.10 | Unlicense OR MIT | COPYING, LICENSE-MIT, UNLICENSE |
| `jiff-tzdb-platform` | 0.1.3 | Unlicense OR MIT | COPYING, LICENSE-MIT, UNLICENSE |
| `kurbo` | 0.13.2 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `lebe` | 0.5.3 | BSD-3-Clause | LICENSE-BSD-3-Clause |
| `libc` | 0.2.192 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `libloading` | 0.8.9 | ISC | LICENSE |
| `libm` | 0.2.16 | MIT | LICENSE.txt |
| `litemap` | 0.8.3 | Unicode-3.0 | LICENSE |
| `lock_api` | 0.4.14 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `log` | 0.4.35 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `lyon_geom` | 1.0.20 | MIT OR Apache-2.0 | NOTICE.txt |
| `lyon_path` | 1.0.19 | MIT OR Apache-2.0 | NOTICE.txt |
| `memchr` | 2.8.4 | Unlicense OR MIT | COPYING, LICENSE-MIT, UNLICENSE |
| `memmap2` | 0.9.12 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `miniz_oxide` | 0.8.9 | MIT OR Zlib OR Apache-2.0 | LICENSE, LICENSE-APACHE.md, LICENSE-MIT.md, LICENSE-ZLIB.md |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 | LICENSE, LICENSE-APACHE.md, LICENSE-MIT.md, LICENSE-ZLIB.md |
| `moxcms` | 0.8.2 | BSD-3-Clause OR Apache-2.0 | LICENSE.md, LICENSE-APACHE.md |
| `multiversion` | 0.8.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `multiversion-macros` | 0.8.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `num_cpus` | 1.17.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `num-traits` | 0.2.19 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `nvml-wrapper` | 0.13.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `nvml-wrapper-sys` | 0.10.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `once_cell` | 1.21.4 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `parking` | 2.2.1 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT, LICENSE-THIRD-PARTY |
| `parking_lot` | 0.12.5 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `parking_lot_core` | 0.9.12 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `percent-encoding` | 2.3.2 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `pico-args` | 0.5.0 | MIT | LICENSE |
| `pin-project` | 1.2.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `pin-project-internal` | 1.2.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `pin-project-lite` | 0.2.19 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `png` | 0.18.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `pollster` | 0.4.0 | Apache-2.0/MIT | LICENSE-APACHE, LICENSE-MIT |
| `polycool` | 0.4.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `potential_utf` | 0.1.6 | Unicode-3.0 | LICENSE |
| `ppv-lite86` | 0.2.21 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `proc-macro2` | 1.0.113 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `profiling` | 1.0.18 | MIT OR Apache-2.0 | NOTICE.txt |
| `profiling-procmacros` | 1.0.18 | MIT OR Apache-2.0 | NOTICE.txt |
| `pxfm` | 0.2.4 | BSD-3-Clause OR Apache-2.0 | LICENSE.md, LICENSE-APACHE.md |
| `qoi` | 0.4.1 | MIT/Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `quick-error` | 2.0.1 | MIT/Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `rand` | 0.9.5 | MIT OR Apache-2.0 | COPYRIGHT, LICENSE-APACHE, LICENSE-MIT |
| `rand_chacha` | 0.9.0 | MIT OR Apache-2.0 | COPYRIGHT, LICENSE-APACHE, LICENSE-MIT |
| `rand_core` | 0.9.5 | MIT OR Apache-2.0 | COPYRIGHT, LICENSE-APACHE, LICENSE-MIT |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | LICENSE-APACHE.md, LICENSE-MIT.md, LICENSE-ZLIB.md |
| `rayon` | 1.12.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `rayon-core` | 1.13.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `read-fonts` | 0.41.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `ref-cast` | 1.0.27 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `ref-cast-impl` | 1.0.27 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `regex` | 1.13.2 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `regex-automata` | 0.4.19 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `regex-syntax` | 0.8.12 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `resvg` | 0.49.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `rgb` | 0.8.53 | MIT | LICENSE |
| `roxmltree` | 0.21.3 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `rustc_version` | 0.4.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `rustc-demangle` | 0.1.28 | MIT/Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `rustc-hash` | 2.1.5 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `ryu` | 1.0.23 | Apache-2.0 OR BSL-1.0 | LICENSE-APACHE, LICENSE-BOOST |
| `schemars` | 1.2.3 | MIT | LICENSE |
| `schemars_derive` | 1.2.3 | MIT | LICENSE |
| `scopeguard` | 1.2.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `seahash` | 4.1.0 | MIT | NOTICE.txt |
| `semver` | 1.0.28 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `serde_core` | 1.0.230 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `serde_derive` | 1.0.230 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `serde_derive_internals` | 0.30.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `serde_spanned` | 1.1.3 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `serde_urlencoded` | 0.7.1 | MIT/Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `sha1_smol` | 1.0.1 | BSD-3-Clause | AUTHORS, LICENSE |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `simd-adler32` | 0.3.10 | MIT | LICENSE.md |
| `simplecss` | 0.2.2 | Apache-2.0 OR MIT | AUTHORS, LICENSE-APACHE, LICENSE-MIT |
| `siphasher` | 1.0.6 | MIT OR Apache-2.0 | COPYING, LICENSE-APACHE, LICENSE-MIT |
| `skrifa` | 0.44.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `slab` | 0.4.12 | MIT | LICENSE |
| `slotmap` | 1.1.1 | Zlib | LICENSE |
| `smallvec` | 1.16.7 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `smol_str` | 0.3.7 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `spin` | 0.10.1 | MIT | LICENSE |
| `spin` | 0.9.9 | MIT | LICENSE |
| `stable_deref_trait` | 1.2.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `static_assertions` | 1.1.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `strict-num` | 0.1.1 | MIT | LICENSE |
| `strsim` | 0.11.1 | MIT | LICENSE |
| `strum` | 0.28.0 | MIT | LICENSE |
| `strum_macros` | 0.28.0 | MIT | LICENSE |
| `svg_fmt` | 0.4.5 | MIT/Apache-2.0 | NOTICE.txt |
| `svgtypes` | 0.16.2 | Apache-2.0 OR MIT | AUTHORS, LICENSE-APACHE, LICENSE-MIT |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `syn` | 3.0.12 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `synstructure` | 0.14.0 | MIT | LICENSE |
| `taffy` | 0.16.1 | MIT | NOTICE.txt |
| `target-features` | 0.1.6 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `thiserror` | 1.0.69 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `thiserror` | 2.0.26 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `thiserror-impl` | 1.0.69 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `thiserror-impl` | 2.0.26 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `tiff` | 0.11.3 | MIT | LICENSE |
| `tiny-skia` | 0.12.0 | BSD-3-Clause | LICENSE |
| `tiny-skia-path` | 0.12.0 | BSD-3-Clause | LICENSE |
| `tinystr` | 0.8.5 | Unicode-3.0 | LICENSE |
| `tinyvec` | 1.13.3 | Zlib OR Apache-2.0 OR MIT | LICENSE-APACHE.md, LICENSE-MIT.md, LICENSE-ZLIB.md |
| `toml` | 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `toml_datetime` | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `toml_parser` | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `toml_writer` | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `ttf-parser` | 0.25.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `unicode-bidi` | 0.3.18 | MIT OR Apache-2.0 | AUTHORS, COPYRIGHT, LICENSE-APACHE, LICENSE-MIT |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | LICENSE-APACHE, LICENSE-MIT, LICENSE-UNICODE |
| `unicode-script` | 0.5.9 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `unicode-segmentation` | 1.14.0 | MIT OR Apache-2.0 | COPYRIGHT, LICENSE-APACHE, LICENSE-MIT |
| `unicode-vo` | 0.1.0 | MIT/Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `url` | 2.5.9 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `usvg` | 0.49.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `utf_types` | 1.0.0 | Apache-2.0 OR MIT | COPYRIGHT, LICENSE-APACHE, LICENSE-MIT |
| `utf8_iter` | 1.1.0 | Apache-2.0 OR MIT | COPYRIGHT, LICENSE-APACHE, LICENSE-MIT |
| `uuid` | 1.30.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `version_check` | 0.9.5 | MIT/Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `vswhom` | 0.1.0 | MIT | LICENSE |
| `vswhom-sys` | 0.1.3 | MIT | LICENSE |
| `waker-fn` | 1.2.0 | Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-MIT |
| `web-time` | 1.1.0 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `weezl` | 0.1.12 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `which` | 8.0.7 | MIT | LICENSE.txt |
| `widestring` | 1.2.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `windows` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows` | 0.62.2 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-collections` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-collections` | 0.3.2 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-core` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-core` | 0.62.2 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-future` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-future` | 0.3.2 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-implement` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-implement` | 0.60.2 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-interface` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-interface` | 0.59.3 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-link` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-numerics` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-numerics` | 0.3.1 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-reference` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-registry` | 0.6.1 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-result` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-result` | 0.4.1 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-service` | 0.8.1 | MIT OR Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `windows-strings` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-strings` | 0.5.1 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-threading` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-threading` | 0.2.1 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `windows-time` | 0.101.0 | MIT OR Apache-2.0 | license-apache-2.0, license-mit |
| `winnow` | 1.0.5 | MIT | LICENSE-MIT |
| `winreg` | 0.56.0 | MIT | LICENSE |
| `wrapcenum-derive` | 0.4.1 | MIT/Apache-2.0 | LICENSE-APACHE, LICENSE-MIT |
| `writeable` | 0.6.4 | Unicode-3.0 | LICENSE |
| `xmlwriter` | 0.1.0 | MIT | LICENSE |
| `yoke` | 0.8.4 | Unicode-3.0 | LICENSE |
| `yoke-derive` | 0.8.4 | Unicode-3.0 | LICENSE |
| `zerocopy` | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-BSD, LICENSE-MIT |
| `zerocopy-derive` | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | LICENSE-APACHE, LICENSE-BSD, LICENSE-MIT |
| `zerofrom` | 0.1.8 | Unicode-3.0 | LICENSE |
| `zerofrom-derive` | 0.1.8 | Unicode-3.0 | LICENSE |
| `zerotrie` | 0.2.5 | Unicode-3.0 | LICENSE |
| `zerovec` | 0.11.9 | Unicode-3.0 | LICENSE |
| `zerovec-derive` | 0.11.7 | Unicode-3.0 | LICENSE |
| `zmij` | 1.0.23 | MIT | LICENSE-MIT |
| `zune-core` | 0.5.6 | MIT OR Apache-2.0 OR Zlib | LICENSE-APACHE, LICENSE-MIT, LICENSE-ZLIB |
| `zune-inflate` | 0.2.56 | MIT OR Apache-2.0 OR Zlib | LICENSE-APACHE, LICENSE-MIT, LICENSE-ZLIB |
| `zune-jpeg` | 0.5.19 | MIT OR Apache-2.0 OR Zlib | LICENSE-APACHE, LICENSE-MIT, LICENSE-ZLIB |
