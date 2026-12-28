# Relatório 01: temperatura de CPU e GPU no Windows

Pesquisa em 27/12/2026, somente documental. Nenhum código de produção foi criado.

Legenda: **[F]** fato verificado em fonte primária, código-fonte ou API de registro consultada nesta data; **[I]** inferência ou recomendação. Colchetes remetem às fontes da seção 7.

## Resumo

- **[F]** Não há API pública, genérica e sem driver de kernel para temperatura de CPU Intel ou AMD no Windows 10/11. WMI/ACPI expõe zonas térmicas de firmware, não o die da CPU.[10][11]
- **[F]** NVML é a via nativa para GPU NVIDIA. O wrapper Rust `nvml-wrapper` 0.13.0 está ativo, mas sua API de alto nível usa a função de temperatura marcada como obsoleta e não expõe o hotspot (`NVML_TEMPERATURE_GPU_MAX`).[1][2][4]
- **[F]** O LibreHardwareMonitor (LHM) 0.9.6 dá a maior cobertura aberta para CPU Intel/AMD e GPU AMD/Intel/NVIDIA, mas é C#/.NET, depende do driver PawnIO para CPU e exige elevação para esses sensores.[13][14]
- **[I]** Recomendação: abordagem híbrida B, NVML nativo para GPU NVIDIA e helper .NET mínimo sobre LHM 0.9.6 para CPU e demais GPUs, atrás de pipe local somente leitura. Sem administrador, degradar de forma explícita.

## 1. APIs nativas por fabricante

### 1.1 NVIDIA: NVML

**[F]** O NVML é uma API C, thread-safe, usada pelo `nvidia-smi`. A documentação foi atualizada em 18/12/2026 e diz que, além de data center, há suporte limitado a GPUs não data center mais novas, citando GeForce e RTX. No Windows, a DLL fica em `%ProgramW6432%\NVIDIA Corporation\NVSMI\` (driver padrão) ou em `\Windows\System32` (DCH).[1]

**[F]** `nvmlDeviceGetTemperatureV` vale para “todos os produtos”, retorna graus Celsius inteiros e devolve `NVML_ERROR_NOT_SUPPORTED` se o sensor não existir. `nvmlDeviceGetTemperature` está obsoleto. Para precisão maior há `nvmlDeviceGetFieldValues` com `NVML_FI_DEV_GPU_TEMP` (`double`).[2] O enum de `GetTemperatureV` tem `NVML_TEMPERATURE_GPU` (die) e `NVML_TEMPERATURE_GPU_MAX` (parte mais quente do die). Memória, quando exposta, usa outro campo de `GetFieldValues` (`NVML_FI_DEV_MEMORY_TEMP`); `NVML_TEMPERATURE_THRESHOLD_MEM_MAX` é apenas limiar. A disponibilidade de cada sensor depende de GPU, driver e versão do NVML.[3][4]

**[F]** `nvml-wrapper` 0.13.0 (31/08/2026, MIT OR Apache-2.0) carrega a DLL dinamicamente via `libloading`; inicializar uma vez e reutilizar. O alto nível só expõe `TemperatureSensor::Gpu` e chama a função obsoleta; não há método para `GetTemperatureV` ou `GPU_MAX`. `nvml-wrapper-sys` 0.10.0 tem binding para `GetTemperatureV`, mas não define a constante `NVML_TEMPERATURE_GPU_MAX`; hotspot exigiria chamar `GetTemperatureV` com o valor 1 via FFI, e temperatura de memória exigiria `GetFieldValues`. O README ainda cita NVML 12, defasagem documental.[4]

**[I]** NVML é a escolha para temperatura core da GPU NVIDIA. Hotspot deve ser opcional e tratado como não suportado por padrão. Suporte a GeForce é limitado; GPU desligada em notebook híbrido ou driver antigo pode falhar, então o probe é obrigatório em runtime. As consultas de temperatura não exigem administrador na documentação.

### 1.2 AMD

**GPU Radeon (ADLX).** **[F]** O ADLX é o SDK moderno da AMD; o repositório oficial adotou MIT em commit de 09/12/2026, a documentação atual é v2.0 e exige Windows 10+ com driver compatível.[5] `IADLXGPUMetrics::GPUTemperature` retorna a borda do die (“Edge Temperature”); `GPUHotspotTemperature` retorna o hotspot; `IADLXGPUMetrics1::GPUMemoryTemperature` retorna a memória. Cada métrica tem consulta de suporte em `IADLXGPUMetricsSupport` e nem toda GPU/driver oferece todas. O ADLX não fornece temperatura de CPU.[5] O runtime `amdadlx64.dll` acompanha o driver de vídeo. O repositório oficial traz amostras Rust e a crate `amd-adlx` 0.1.0 (FFI crua, MIT, não publicada no crates.io na consulta). A crate comunitária `adlx-lite` 1.0.0 (23/10/2026, MIT) embrulha 28 das 165 interfaces, incluindo temperatura, hotspot e suporte; é nova e precisa de auditoria.[5][16]

**CPU Ryzen (Ryzen Master Monitoring SDK).** **[F]** A AMD chama o SDK de “padrão ouro” para métricas Ryzen, somente leitura, incluindo temperatura. A versão listada em 27/12/2026 é 3.1.1.5478, 89 MB, lançada em 01/07/2026 para Windows 10/11 x64. `GetCPUParameters` deve ser chamado no máximo uma vez por segundo para não sobrecarregar a SMU, e ferramentas semelhantes não devem rodar juntas. A página não detalha redistribuição; o download exige EULA não revisado nesta pesquisa. Relatos de terceiros citam driver assinado e elevação, não confirmados em fonte oficial.[6] A AMD publicou o aviso AMD-SB-9004: permissões padrão incorretas no diretório do SDK (CVE-2024-21945, CVSS 7.3) permitiam escalação local.[6]

**RyzenAdj.** **[F]** Projeto ativo (commit em 17/11/2026), LGPL-3.0, exige administrador no Windows e serve para limites de energia, não como API de telemetria. O repositório traz `WinRing0x64.sys` em `win32/`; os crates `libryzenadj` 0.15.0 (2024) e `ryzenadj-sys` 0.1.0 embrulham essa biblioteca.[7] A blocklist de drivers vulneráveis da Microsoft contém entradas `Deny` para hashes de WinRing0, e o CVE-2020-14979 descreve leitura/escrita arbitrária de memória pelo driver.[7]

**[I]** Para CPU Ryzen, o RMSDK é o caminho oficial, mas licença indefinida, instalação de driver e histórico de permissões tornam-no arriscado para a primeira versão. LHM com PawnIO é mais pragmático. Para GPU Radeon, ADLX é uma alternativa nativa viável, mas cobre só a GPU.

### 1.3 Intel

**CPU.** **[F]** O Intel Power Gadget está oficialmente descontinuado; a Intel recomenda o PCM como substituto, mas o PCM mede desempenho e energia, não temperatura do die.[8] **[I]** Não foi encontrada API pública oficial da Intel para temperatura de CPU no Windows. A leitura prática usa MSRs do sensor térmico digital via driver de kernel, como fazem LHM (PawnIO) e Core Temp (driver próprio, freeware, sem SDK).[13]

**GPU (IGCL).** **[F]** O Intel Graphics Control Library é uma API C oficial; binários como `ControlLib.dll` vêm com o driver gráfico, e cabeçalhos e wrapper ficam no GitHub. Telemetria e temperatura são limitadas a aplicações 64 bits por restrição do Level Zero. `ctlEnumTemperatureSensors`, `ctlTemperatureGetProperties` e `ctlTemperatureGetState` retornam °C; `ctl_temp_sensors_t` inclui máximo global, da GPU e da memória, além de mínimos. Para telemetria, `CTL_INIT_FLAG_USE_LEVEL_ZERO` é “geralmente necessária”.[9] A licença Intel (10/07/2021) permite uso e redistribuição apenas em plataformas Intel, com avisos preservados e sem engenharia reversa de binários.[9] O LHM 0.9.6 adicionou telemetria IGCL para GPUs integradas Intel; há relatos de uso em Arc. Não há crate Rust oficial da Intel.

**[I]** IGCL serve como otimização futura, não como base do MVP; a cobertura varia por geração e driver.

### 1.4 ACPI/WMI

**[F]** `Win32_TemperatureProbe` não entrega leitura em tempo real: a Microsoft afirma que `CurrentReading` não é populado pelas implementações atuais do WMI.[10] Zonas térmicas ACPI são entidades abstratas de firmware que agrupam dispositivos geradores de calor, e a temperatura de `_TMP` ou de um driver “pode ser o valor real de um sensor ou um valor extrapolado baseado em vários sensores”.[11] Contadores PDH de “Thermal Zone Information” expõem essas mesmas zonas em Kelvin.

**[F]** `MSAcpi_ThermalZoneTemperature` (`root\WMI`) é lido em décimos de Kelvin. No `sysinfo` 0.40.5 para Windows, o único componente criado chama-se “Computer” e vem dessa classe; não há leitura de MSR, NVML ou ADLX.[12]

**[I]** A classe pode não existir, retornar erro ou valor fixo em desktops, e em notebooks pode representar carcaça, VRM ou zona composta. Não deve ser exibida como “CPU”. No máximo é diagnóstico, e não serve para o indicador principal.

## 2. LibreHardwareMonitor e alternativas

### 2.1 LibreHardwareMonitor

**Licença e versões.** **[F]** Monitora temperatura, ventoinhas, tensões, carga e clocks de placas-mãe, CPUs Intel/AMD, GPUs NVIDIA/AMD/Intel, discos e rede. Licença MPL 2.0; Aga.Controls é BSD e módulos PawnIO são LGPL 2.1. Derivado do Open Hardware Monitor. A biblioteca oficial no NuGet é `LibreHardwareMonitorLib` 0.9.6.[13] O release estável mais recente é v0.9.6, de 14/02/2026: ZIP de 6,33 MB para .NET Framework embutido no Windows (`net472`) e ZIP de 8,48 MB que exige runtime .NET 10 instalado. A biblioteca compila para `net472`, `netstandard2.0`, `net8.0`, `net9.0` e `net10.0`. O branch master (commit de 27/12/2026, prévias 0.9.7 no NuGet, sem release estável) inclui `net11.0` e passou a usar HAWK (BlackSharp.Driver) como driver padrão, com PawnIO como opção.[13]

**Driver, admin e antivírus.** **[F]** O 0.9.5 trocou WinRing0 por PawnIO. No 0.9.6 o app WinForms tem manifesto `requireAdministrator`, embute `PawnIO_setup.exe` e módulos PawnIO para CPU AMD/Intel, LPC, SMBus e Ryzen SMU. Quem usa só `LibreHardwareMonitorLib` precisa instalar o PawnIO separadamente; a biblioteca não instala o driver. O PawnIO é driver de kernel; a edição oficial é assinada e a open source é GPL-2.0 com exceção para clientes que usam IOCTL. Módulos são LGPL 2.1.[13][14] Builds até 0.9.4 usavam WinRing0 e sofreram detecção do Defender em 2025; o mantenedor orientou migrar para PawnIO. Ainda assim, antivírus, anti-cheat e políticas corporativas podem bloquear qualquer driver de kernel.[15] **[I]** Instaladores e executáveis sem assinatura de código tendem a acionar o SmartScreen; assinar helper e instalador reduz esse atrito.

**Servidor web.** **[F]** HTTP opcional, desligado por padrão, porta 8085, autenticação desligada por padrão. Ao ligar com IP `?`, o código não acha a interface e cai para `+`, escutando em todas as interfaces. Serve `/data.json` e `/metrics`; os valores vêm do cache da UI, sem atualizar o hardware. O 0.9.6 não tem proteção CSRF e aceita `POST /Sensor`; o master adicionou bloqueio cross-site.[13] Não usar como IPC do produto.

**API, cobertura e custo.** **[F]** A API pública (`Computer`, `IHardware`, `ISensor`) existe, mas o projeto está em 0.x e muda: driver, recursos e TFMs mudaram entre 0.9.4 e o master; não há promessa formal de estabilidade.[13] A cobertura é ampla, não universal: cada release adiciona placas, controladoras EC e GPUs específicas. Não há benchmark oficial de memória/CPU. A issue #1653 relata que consultar temperatura de GPU NVIDIA em notebook acorda a GPU e leva o processo `System` a cerca de 10% de CPU; seguia aberta e reproduzia em prévia do 0.9.5.[15]

**[I]** Use a biblioteca em helper próprio, nunca o servidor web. Isole o LHM atrás de interface, fixe a versão e trate como dependência de risco médio.

### 2.2 Alternativas

| Alternativa | Situação **[F]** | Uso **[I]** |
|---|---|---|
| Open Hardware Monitor | Último commit em 27/12/2020, tags até 0.9.6, sem releases no GitHub, MPL 2.0, usa WinRing0.[17] | Não usar. Abandonado e com driver bloqueado. |
| HWiNFO Shared Memory | Autor confirma: SHM gratuito para de funcionar após 12 h e precisa reativação manual; Pro remove o limite; uso comercial exige licença comercial.[18] | Só backend opcional para quem tem HWiNFO Pro. |
| HWMonitor (CPUID) | Freeware, sem API documentada. | Não integrar. |
| AIDA64 | Pago; compartilha sensores via memória `AIDA64_SensorValues`, Registro, WMI e RTSS (Extreme, Engineer, Business).[19] | Opcional para licenciados; não redistribuível. |
| Sidebar Diagnostics | App C# WPF GPL-3.0, usa LHM e exige administrador.[20] | Referência de produto, não biblioteca. |
| Core Temp | Freeware com driver próprio; sem SDK público encontrado. | Não integrar. |

## 3. Crates Rust relevantes

Versões e datas da API do crates.io em 27/12/2026.

| Crate | Versão / data | Licença | Cobertura real |
|---|---|---|---|
| `nvml-wrapper` | 0.13.0, 31/08/2026 | MIT OR Apache-2.0 | GPU NVIDIA, temperatura core; sem hotspot no alto nível.[4] |
| `nvml-wrapper-sys` | 0.10.0, 31/08/2026 | MIT OR Apache-2.0 | FFI cru; tem `GetTemperatureV`, sem constante `GPU_MAX`.[4] |
| `adlx-lite` | 1.0.0, 23/10/2026 | MIT | GPU AMD via ADLX, com temperatura, hotspot e suporte; novo, auditar.[16] |
| `lhm-service` / `lhm-client` / `lhm-sys` | estáveis 0.2.0 / 0.3.0 / 0.1.1 (2025); versões de jun/2026 yanked | MIT | Serviço Windows + pipe + bridge C# NativeAOT sobre LHM; repo ativo, últimas publicações yanked. Referência de arquitetura.[21] |
| `sysinfo` | 0.40.5, 30/11/2026 | MIT | CPU, RAM, discos, rede; em Windows, `Components` lê só zona ACPI, não CPU/GPU.[12] |
| `wmi` / `windows` | 0.18.4 (27/03/2026) / 0.101.0 (30/11/2026) | MIT OR Apache-2.0 | WMI genérico e Win32; inventário, pipe, serviço e FFI, não sensores de die.[23] |
| `lm-sensors` | 0.7.0, 06/12/2026 | MIT | Somente Linux; inútil no Windows.[23] |
| `libryzenadj` / `ryzenadj-sys` | 0.15.0 (2024) / 0.1.0 (2026) | LGPL-3.0 / MPL-2.0 | RyzenAdj; herdam WinRing0, admin e foco em tuning. Evitar.[23] |
| `win-hw-sensors` | 0.1.0, 24/12/2026 | MIT OR Apache-2.0 | Três commits, 7 downloads; carrega NVAPI/NVML/IGCL e HWiNFO SHM, mas para CPU lista só carga e clocks, sem temperatura.[22] |

## 4. Comparativo das abordagens

| Critério | A. Tudo via LHM | B. NVML + LHM | C. APIs nativas | D. HWiNFO/AIDA64/OEM WMI |
|---|---|---|---|---|
| Cobertura | Alta para CPU e GPU, dependente de modelo | Alta; NVIDIA mais confiável | GPU nas três marcas; CPU Intel sem SDK; CPU AMD via RMSDK | HWiNFO amplo, mas 12 h no grátis; AIDA64 pago; OEM fragmentado |
| Peso | Helper .NET + driver | Helper .NET + NVML leve no app | Rust + drivers/SDK por fabricante | Processo de terceiro pesado |
| Complexidade | Média | Média-alta: dois backends e fallback | Alta: três FFIs, drivers e licenças | Baixa no SHM, alta para múltiplos OEMs |
| Admin/serviço | Sim para CPU; UAC uma vez | Sim para CPU; GPU NVIDIA sem elevação | RMSDK e CPU exigem elevação | Sim, ferramenta de terceiro roda elevada |
| Confiabilidade | Boa cobertura; risco no polling NVIDIA do LHM | Melhor para NVIDIA; mais código próprio | Oficial onde existe; fraca em CPU Intel | HWiNFO é referência, mas limite e custo pesam |
| Licença | MPL 2.0 + GPL/LGPL do PawnIO | Idem A; wrapper permissivo | ADLX MIT; IGCL restrito a Intel; RMSDK incerto | Proprietária e paga |
| Manutenção | Upstream ativo, migrando para HAWK | Upstreams ativos, integração própria | Três fornecedores e wrappers jovens | Depende de terceiros |

## 5. Recomendação técnica

**[I] Arquitetura principal (B):**

1. **App Rust sem elevação.** GPU NVIDIA via `nvml-wrapper` 0.13.0 fixado, NVML inicializado uma vez em thread dedicada. Ler `temperature(TemperatureSensor::Gpu)`; hotspot e VRAM ficam fora do MVP. Falha ou `NotSupported` cai para o helper. Nunca chamar `nvidia-smi` por ciclo.
2. **Helper .NET próprio e mínimo com LHM 0.9.6.** Serviço Windows (ou tarefa elevada no logon) sem UI, habilitando só `IsCpuEnabled` e `IsGpuEnabled`; desligar armazenamento, rede, controladora e placa-mãe. Uma atualização por ciclo em thread única e snapshot com timestamp. Não usar o app LHM, a porta 8085 nem `lhm-service` como dependência pronta.
3. **Instalação em duas etapas.** UAC uma vez para instalar helper e PawnIO (ou orientar instalação oficial). Se recusado, o app segue sem admin: mostra NVIDIA via NVML, futuramente AMD/Intel via ADLX/IGCL, e marca CPU como indisponível. Nunca pedir UAC a cada abertura.
4. **IPC local restrito.** Pipe nomeado com ACL para o usuário interativo, apenas mensagens “obter último snapshot”. Sem comandos de escrita, mudança de opções ou atualização sob demanda. Validar tamanho e origem; timeout curto; se o helper cair, manter NVML, reiniciar com backoff e descartar snapshot velho.
5. **Seleção e fallback.** CPU: “CPU Package” ou “Core (Tctl/Tdie)”, depois “Core Max”; GPU: sensor “Core”; descartar valores não numéricos ou implausíveis (0 °C fixo, >125 °C). Guardar identificador estável, não só o nome. Sem leitura, mostrar “—” e motivo; nunca usar ACPI como CPU.
6. **Frequência e orçamento.** Helper a 1 Hz com carga ou perto do limite, 3–5 s em ócio, 10 s ou pausa com sessão bloqueada/suspensão, com atualização imediata ao acordar. NVML a 1 Hz. Metas de aceite a medir: helper ocioso <0,5% de CPU e working set <100 MB; são metas, não medições. Evoluir ADLX/IGCL para GPU só depois de medir; a CPU continuará dependendo de helper/driver.

## 6. Riscos e mitigações

| Risco | Base | Mitigação |
|---|---|---|
| AV, anti-cheat ou blocklist bloquearem o driver | WinRing0 tem CVE e está na blocklist; PawnIO é assinado, mas é kernel driver.[7][14] | Usar LHM 0.9.6+ com PawnIO; nunca embarcar WinRing0; testar com HVCI/Defender/anticheat; oferecer modo sem driver. |
| Cobertura irregular | Sensores variam por placa/EC e o suporte GeForce é limitado.[13][1] | Matriz de testes desktop/notebook; detecção em runtime; fallback explícito. |
| Consumo ao consultar GPU NVIDIA | Issue #1653 relata despertar da GPU e ~10% no processo System.[15] | Não consultar GPU NVIDIA pelo LHM; usar NVML; hotspot opcional. |
| Superfície privilegiada | Helper roda elevado; web do LHM 0.9.6 escuta em todas as interfaces e não tem CSRF.[13] | Sem HTTP; pipe local com ACL e somente leitura; código mínimo e revisão de segurança. |
| Runtime .NET e fragilidade de build | ZIP .NET 10 exige runtime; helper é processo extra; versões do `lhm-service` foram yanked.[13][21] | Helper `net472` (runtime embutido) ou .NET 10 autocontido; fixar versões; testar NativeAOT só em POC; assinar binários. |
| Licenças e supply chain | MPL exige fonte dos arquivos cobertos; PawnIO é GPL-2.0; módulos LGPL 2.1; IGCL é restrito a Intel; RMSDK não confirmado; site `librehardwaremonitor.com` não é oficial.[13][9][6] | Avisos e oferta de fonte das partes cobertas; helper separado do app Rust; revisão jurídica; baixar só do GitHub oficial, fixar hash e gerar SBOM. |

## 7. Fontes

Todas acessadas em 27/12/2026.

1. NVIDIA, NVML API Reference Guide: https://docs.nvidia.com/deploy/nvml-api/latest/nvml-api-reference.html
2. NVIDIA, Device Queries: https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceQueries.html
3. NVIDIA, Device Enums: https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceEnums.html
4. `nvml-wrapper`: https://crates.io/crates/nvml-wrapper ; https://github.com/rust-nvml/nvml-wrapper ; https://github.com/rust-nvml/nvml-wrapper/blob/main/nvml-wrapper/src/device.rs ; https://github.com/rust-nvml/nvml-wrapper/blob/main/nvml-wrapper/src/enum_wrappers/device.rs
5. ADLX: https://github.com/GPUOpen-LibrariesAndSDKs/ADLX ; https://gpuopen.com/manuals/adlx/adlx-sdk-references/adlx-interfaces/performance-monitoring/iadlxgpumetrics/gputemperature/ ; https://gpuopen.com/manuals/adlx/adlx-sdk-references/adlx-interfaces/performance-monitoring/iadlxgpumetrics/
6. AMD, Ryzen Master Monitoring SDK e AMD-SB-9004: https://www.amd.com/en/developer/ryzen-master-monitoring-sdk.html ; https://www.amd.com/en/resources/product-security/bulletin/amd-sb-9004.html
7. RyzenAdj, NVD e blocklist Microsoft: https://github.com/FlyGoat/RyzenAdj ; https://nvd.nist.gov/vuln/detail/CVE-2020-14979 ; https://learn.microsoft.com/en-us/windows/security/application-security/application-control/app-control-for-business/design/microsoft-recommended-driver-block-rules ; https://aka.ms/VulnerableDriverBlockList
8. Intel Power Gadget: https://www.intel.com/content/www/us/en/developer/articles/tool/power-gadget.html
9. Intel IGCL: https://github.com/intel/drivers.gpu.control-library ; https://github.com/intel/drivers.gpu.control-library/blob/master/License.txt ; https://intel.github.io/drivers.gpu.control-library/Control/api.html
10. Microsoft, Win32_TemperatureProbe: https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/win32-temperatureprobe
11. Microsoft, Windows thermal design guide: https://learn.microsoft.com/en-us/windows-hardware/design/device-experiences/design-guide
12. sysinfo: https://crates.io/crates/sysinfo ; https://github.com/GuillaumeGomez/sysinfo/blob/master/src/windows/component.rs
13. LibreHardwareMonitor: https://github.com/LibreHardwareMonitor/LibreHardwareMonitor ; https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/tag/v0.9.6 ; https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/tree/v0.9.6 ; https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/master/LICENSE ; https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/master/THIRD-PARTY-NOTICES.txt ; https://www.nuget.org/packages/LibreHardwareMonitorLib/0.9.6
14. PawnIO: https://pawnio.eu/ ; https://github.com/namazso/PawnIO
15. LHM issues: https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1653 ; https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/issues/1873
16. adlx-lite: https://crates.io/crates/adlx-lite
17. Open Hardware Monitor: https://github.com/openhardwaremonitor/openhardwaremonitor
18. HWiNFO Forum: https://www.hwinfo.com/forum/threads/important-changes-to-hwinfo64-coming-soon.7092/
19. AIDA64, External Applications: https://www.aida64.com/user-manual/hardware-monitoring/external-applications?language_content_entity=en
20. Sidebar Diagnostics: https://github.com/ArcadeRenegade/SidebarDiagnostics
21. lhm-service: https://crates.io/crates/lhm-service ; https://crates.io/crates/lhm-client ; https://crates.io/crates/lhm-sys ; https://github.com/jacobtread/lhm-service
22. win-hw-sensors: https://crates.io/crates/win-hw-sensors ; https://github.com/latence-labs/win-hw-sensors
23. Outras crates: https://crates.io/crates/wmi ; https://crates.io/crates/windows ; https://crates.io/crates/lm-sensors ; https://crates.io/crates/libryzenadj
