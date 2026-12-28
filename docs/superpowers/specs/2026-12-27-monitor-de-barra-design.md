# Monitor de Barra — documento de design

**Status:** design revisado; arquitetura de interface A aprovada em 27/12/2026. Implementado e validado na v0.1.0 (28/12/2026); evidências em `docs/TESTING.md` e `docs/PERF.md`.
**Data:** 27/12/2026
**Nome de trabalho:** Monitor de Barra (`monitor-de-barra`)
**Alvo:** Windows 10 e Windows 11, x64, em Rust.

## 1. Resumo

Aplicativo de bandeja que mostra três indicadores compactos na barra de tarefas do Windows:

`GPU 45°   CPU 52°   [ícone] 28°`

O painel de configurações roda em processo separado e só existe quando o usuário o abre. Em segundo plano ficam apenas o processo principal, a faixa de indicadores encaixada na barra de tarefas e um ícone de bandeja. O painel usa GPUI 0.3.0; não há Tauri, WebView2, HTML, CSS nem JavaScript.

A prioridade é a faixa visível na barra. Quando o Windows ou o layout do Explorer não permitirem encaixá-la, o app troca automaticamente para ícones individuais na área de notificação, desenhados com o valor dentro. Essa troca é avisada na interface e pode ser invertida à mão nas configurações.

## 2. O que a pesquisa mudou no projeto

Fatos que alteram decisões de arquitetura:

1. **O Windows não tem API pública para acrescentar segmentos de texto à barra de tarefas.** A área de notificação oficial (`Shell_NotifyIcon`) aceita ícone, dica e eventos de mouse, mas não um rótulo de texto ao lado do ícone. Widgets do Windows 11 ficam em um painel separado e não servem.
2. **O BatteryHub usa uma janela própria encaixada no Explorer.** No código público em Rust e nesta máquina, a faixa é uma janela `WS_CHILD` com `WS_EX_LAYERED` e `WS_EX_NOACTIVATE`, filha de `Shell_TrayWnd`. No Windows 11, a posição dos botões da barra é XAML e precisa ser medida por UI Automation (UIA) numa thread separada; os retângulos de `ReBarWindow32` e `MSTaskSwWClass` podem estar obsoletos. O Windows 11 desta máquina (build 26300, 2560×1440) tem bastante espaço entre os botões e a bandeja, e o BatteryHub 1.1.5 instalado mantém uma janela `WirelessBatteryWidget` de 57×48 px nessa barra.
3. **A técnica é sustentável, mas tem um risco sério.** Janela filha entre processos anexa as filas de entrada: se a nossa thread de UI bloquear, a barra de tarefas pode congelar, e vice-versa. O BatteryHub já causou travamento do Explorer ao rodar UIA na thread errada. A nossa UI nunca pode chamar UIA, driver, rede, disco ou `SendMessage` síncrono para o Explorer. UIA fica em thread própria, com snapshot e timeout. Também depende do layout do Explorer, então precisa de verificação periódica, recriação depois de reinício e fallback.
4. **O Windows não expõe temperatura de CPU em x86.** WMI/ACPI mostra zonas de firmware, que não são o die. Para ler os registradores é preciso um driver de kernel. O PawnIO é o caminho atual: o LibreHardwareMonitor 0.9.6 trocou o WinRing0 (com CVE e blocklist da Microsoft) por ele, e o BatteryHub o instala com winget e usa um auxiliar. O LHM tem a maior cobertura, mas é .NET; para duas temperaturas, um auxiliar nativo com os mesmos módulos assinados pesa muito menos.
5. **Temperatura de GPU pode ser lida sem SDK do fabricante.** A API gráfica do kernel (`D3DKMTQueryAdapterInfo` com `KMTQAITYPE_ADAPTERPERFDATA`) informa a temperatura de placas NVIDIA e AMD quando o driver a publica, como o BatteryHub 3.1 faz. A NVML é alternativa só para NVIDIA; o `nvml-wrapper` 0.13.0 ainda usa a função obsoleta de temperatura e carrega a DLL sob demanda. Placas Intel não publicam temperatura pelo D3DKMT.
6. **Clima gratuito e sem chave é viável.** A Open-Meteo fornece clima atual e geocodificação sem cadastro. A localização automática por IP pode ser feita sem chave, com precisão de cidade; a localização manual resolve privacidade e falha de detecção.
7. **O BatteryHub em Rust é uma referência de peso, não uma dependência.** Ele usa Win32 nativo, sem WebView, e mede cerca de 2 MB de memória e 0,03% de CPU em repouso. A interface e o código dele são GPL-3.0. Existe também o GeodeForge Taskbar System HUD, em Rust e MIT, como precedente público de overlay com UIA. Vamos estudar comportamento e APIs, sem copiar código GPL.
8. **O Windows 11 26H2 permite barra nas quatro bordas.** A versão desta máquina é 26H2. A primeira versão trata a barra principal horizontal, embaixo ou em cima; barra vertical, monitores secundários e shells alternativos caem no fallback. O Windows 10 22H2 está fora de suporte desde outubro de 2025 e é alvo de manutenção: só terá faixa se houver vão natural, sem redimensionar janelas do Explorer.
9. **GPUI 0.3.0 serve ao painel, não à faixa.** Os crates oficiais `gpui` e `gpui_platform` 0.3.0 (Apache-2.0, publicados em 09/12/2026) usam Win32, Direct3D 11 e DirectWrite no Windows, com acessibilidade via AccessKit. O backend só cria janelas top-level: não há `WS_CHILD`, `WS_EX_LAYERED` nem `UpdateLayeredWindow`, e não há ícone de bandeja. Além disso, o `Application` inicializa D3D11 e a thread de vsync já na abertura, mesmo sem janela. Por isso o painel GPUI roda em processo sob demanda, e a faixa e a bandeja continuam nativas em Win32/Direct2D. O `Application` do GPUI nunca é recriado dentro do mesmo processo; o processo do painel nasce e morre a cada abertura.

Os relatórios completos estão em `research/01-hardware.md`, `research/02-taskbar.md`, `research/03-weather.md` e `research/04-architecture-ui.md`. O relatório de arquitetura foi escrito antes desta revisão; a decisão vigente de interface é a deste documento.

## 3. Escopo

### Entra na primeira versão

- Três indicadores: temperatura da GPU, temperatura da CPU e clima atual (temperatura e ícone).
- Faixa na barra de tarefas principal, horizontal, com modo compacto quando faltar espaço.
- Fallback automático para ícones individuais na bandeja, e opção manual para usá-los sempre.
- Configuração de quais indicadores aparecem, ordem, intervalos, localização do clima, tema e início com o Windows.
- Painel de configurações em processo próprio (`monitor-de-barra-ui.exe`), com GPUI, aberto sob demanda e encerrado ao fechar, com três abas: Painel, Clima e Sistema.
- Auxiliar opcional para temperatura da CPU, instalado com uma confirmação de administrador.
- Cache local do último clima válido e estado claro para dados carregando, indisponíveis ou desatualizados.
- Sem telemetria. Nenhuma coleta além do necessário para clima e localização.

### Fica fora da primeira versão

- Histórico, gráficos, alertas e notificações.
- Outros sensores (uso de CPU/GPU, memória, disco, rede, ventoinhas).
- Barra de tarefas vertical, monitores secundários e tarefas em tela cheia com barra própria.
- Localização pelo serviço do Windows (`Geolocator`). Fica como opção futura; a primeira versão usa IP e localização manual.
- Suporte a Windows on ARM. A temperatura da CPU não teria o mesmo caminho; o app pode rodar, mas sem prometer esse indicador.
- Atualização automática, instalador MSIX e loja.
- Idiomas além de pt-BR. Os textos ficam centralizados para traduzir depois.

## 4. Abordagens comparadas

### 4.1 Integração com a barra de tarefas

| Abordagem | O que entrega | Limites | Veredito |
|---|---|---|---|
| A. Só ícones oficiais da bandeja | Funciona em qualquer shell; sem risco de layout; valores desenhados no ícone | Sem texto ao lado do ícone; ícones de 16 px dificultam ler números; Windows 11 esconde ícones novos no menu `^` | Fallback obrigatório, não solução principal |
| B. Janela em camadas filha de `Shell_TrayWnd` | Faixa com texto e ícones, visual mais próximo do BatteryHub; sem admin; sem injeção | Depende do layout do Explorer; exige posicionamento e recuperação; pode faltar espaço | **Recomendada** |
| C. DeskBand ou barra COM | API clássica de barras | Descontinuada; não funciona de forma confiável no Windows 11; mais código e registro COM | Descartada |
| D. Janela sempre no topo sobre a barra | Visual parecido; não mexe na árvore do Explorer | Cobre botões, briga com z-order, fica errada em fullscreen, autoocultar e monitores; parece sobreposta | Descartada |
| E. Widgets do Windows 11 | Integração oficial | Painel separado, não fica na barra; API e empacotamento diferentes | Não atende |

**Decisão proposta:** B com A como fallback. A faixa é uma janela própria, desenhada por nós, com alfa por pixel. Ela se posiciona no vão à esquerda da bandeja, desvia de outros widgets (incluindo o BatteryHub) e nunca cobre os botões de aplicativos. Sem vão para o formato completo, tenta o compacto. Sem vão por 3 segundos, esconde a faixa e liga os ícones da bandeja. Com `TaskbarPreferred`, a volta é automática depois de 3 snapshots válidos em pelo menos 10 s (histerese); `TrayOnly` manual fica na bandeja até o usuário trocar.

### 4.2 Sensores de hardware

| Abordagem | Cobertura | Peso e dependências | Veredito |
|---|---|---|---|
| A. Tudo via LibreHardwareMonitor | CPU Intel/AMD e GPU NVIDIA/AMD/Intel, variando por placa | Helper .NET 0.9.6 (net472 ou runtime .NET 10), elevação, PawnIO, MPL 2.0; cobertura ampla | Não para o núcleo; candidato a fonte estendida futura |
| B. NVML + helper .NET com LHM | NVIDIA bem coberta por NVML; CPU e outras GPUs por LHM | Dois backends; helper .NET sempre ativo; mesmo peso e licenças de A; LHM pode acordar GPU NVIDIA (issue #1653) | Descartada na v1 por peso e superfície |
| C. Nativo: D3DKMT para GPU + auxiliar PawnIO próprio para CPU | GPU NVIDIA e AMD quando o driver publica; CPU AMD Zen e Intel Core; Intel GPU e CPUs não suportadas ficam `—` | Sem .NET; auxiliar pequeno como serviço; PawnIO e UAC uma vez; NVML só como reserva NVIDIA | **Recomendada** |
| D. SDKs de fabricante (NVML, ADLX, IGCL, Ryzen Master) | NVIDIA, AMD e Intel, cada um no seu escopo | NVML 0.13 usa função obsoleta no alto nível; ADLX é nova; IGCL é restrita a Intel; Ryzen Master tem licença indefinida e histórico de CVE | Fora da v1; NVML apenas como reserva |
| E. Memória compartilhada de HWiNFO, Core Temp ou Afterburner | Depende de outro app aberto | Nenhum driver nosso, mas exige software de terceiro; HWiNFO grátis para após 12 h | Opcional no futuro, não serve como base |

**Decisão proposta:** C. A GPU usa D3DKMT como fonte principal; se não houver leitura em uma GPU NVIDIA, tenta NVML carregada sob demanda, sem inicializar nada quando D3DKMT responde. A CPU usa um auxiliar pequeno, instalado como serviço do Windows, que executa os módulos assinados do PawnIO e publica a temperatura em memória compartilhada. Sem o auxiliar, o indicador de CPU mostra `—` e explica como ativar.

**Por que não LHM na v1.** O LHM 0.9.6 é a maior cobertura aberta, mas exige .NET e um helper sempre ativo; o servidor HTTP dele não é seguro para IPC e não seria usado. Para duas temperaturas, um auxiliar nativo com os mesmos módulos PawnIO pesa uma fração. A limitação fica explícita: GPU Intel e modelos fora dos módulos AMD/Intel não têm leitura na v1. Se isso virar requisito, o caminho é um backend LHM opcional, isolado atrás de `SensorProvider`, e não trocar o núcleo.

**Fatos que sustentam a escolha:** o LHM 0.9.6 trocou o WinRing0 pelo PawnIO; o WinRing0 tem CVE e está na blocklist da Microsoft. O `nvml-wrapper` 0.13.0 usa a função obsoleta `nvmlDeviceGetTemperature` e não expõe hotspot; a NVML só entra como reserva de temperatura core. `sysinfo` no Windows lê apenas zona ACPI e não serve como temperatura de CPU. Zonas ACPI/WMI nunca serão exibidas como CPU.

### 4.3 Interface desktop

| Abordagem | Peso em segundo plano | Com o painel aberto | Qualidade visual e acessibilidade | Custo e riscos | Veredito |
|---|---|---|---|---|---|
| A. GPUI 0.3.0 em processo separado, sob demanda | Zero de GPUI; só o processo principal nativo | 75,4–76,0 MB privados e 57,2–59,0 MB de working set no painel completo (piso do GPUI 0.3.0 + D3D11: 63,6–69,9 MB privados) | Alta: Direct3D 11, DirectWrite, AccessKit, tema próprio; widgets, foco, IME e título são feitos à mão | Pré-1.0; API pode quebrar; sem biblioteca de componentes oficial; `fxc.exe` no build release; janela visível agenda quadros a cada vsync | **Escolhida e aprovada** |
| B. GPUI no processo principal desde o boot | ~20 MB privados, D3D11 e thread de vsync ativos mesmo sem janela | Igual a A | Igual a A | Menos IPC, mas carrega GPU e renderizador em repouso; vazamento de ciclo de vida do `Application` no Windows (issue #515) | Rejeitada |
| C. Tauri 2.13 + WebView2 | 1,5–5 MB privados no host | 95–130 MB e processos WebView2 | Alta com HTML semântico e UIA | WebView2, Tauri e disciplina para destruir a janela | Rejeitada pelo usuário |
| D. Slint 1.19.1 | 5–15 MB | 33–61 MB em benchmark de dois monitores | Fluent padrão, AccessKit | Licença GPLv3, royalty-free com atribuição ou comercial; ecossistema menor | Não escolhida |
| E. Win32 nativo + Direct2D/DirectWrite | Zero | 15–45 MB (estimativa) | Alta com muito trabalho; controles, foco, IME e UIA manuais | Maior custo de UI e acessibilidade | Plano B se o spike de GPUI furar as metas |
| F. egui/eframe, Iced, Dioxus, WinUI 3 via `windows-reactor` | Variado | 97–152 MB ou preview | Variada | Acessibilidade fraca, runtime em preview ou visual de ferramenta | Não |
| G. GPUI também na faixa da barra | Zero | — | — | O backend Windows do GPUI 0.3.0 não cria janela `WS_CHILD` nem em camadas, não posiciona em `Shell_TrayWnd` e não tem `UpdateLayeredWindow` | Inviável |

**Decisão (aprovada em 27/12/2026):** A. O processo principal (`monitor-de-barra.exe`) é Win32 nativo e cuida de bandeja, faixa, sensores, clima, configuração e instância única. O painel é outro executável (`monitor-de-barra-ui.exe`), iniciado pelo principal quando o usuário abre as configurações e encerrado quando a última janela fecha. Os dois falam por um named pipe restrito ao usuário atual.

O painel usa os crates oficiais `gpui = "=0.3.0"` e `gpui_platform = "=0.3.0"`, sem `gpui-pre` e sem `gpui-component` (o componente depende de um snapshot comunitário e traz mais de 120 mil linhas). O processo principal nunca carrega GPUI, D3D11 de interface nem o renderizador. O painel nunca é escondido: fechar a última janela encerra o processo; o principal usa um job object com `KILL_ON_JOB_CLOSE` e um pedido de encerramento gracioso para não deixar órfão.

O GPUI 0.3.0 tem duas limitações conhecidas que a arquitetura contorna:

- Janela visível agenda quadros a cada vsync e uma janela minimizada/oculta podia continuar redesenhando (~3% de um núcleo). A correção de janela oculta/minimizada ficou no `main` depois do 0.3.0. No nosso caso a janela é fechada e o processo morre; enquanto o painel estiver aberto e visível, o custo de CPU ocioso será medido no spike.
- Criar e destruir `Application` no mesmo processo no Windows vaza threads, handles e memória (issue #515, correção ainda aberta no PR #824). Por isso cada abertura cria um processo novo e nunca recicla o `Application`.

**Decisões desta revisão para essas limitações:** o painel não tem botão Minimizar (`is_minimizable: false`) e a barra de título só oferece Fechar. Se o shell forçar a minimização (por exemplo, Win+D), um verificador de 1 s consulta `IsIconic` pelo HWND e trata como fechar para a bandeja: remove a janela e encerra o processo. Assim nunca existe janela minimizada viva com o redesenho extra do 0.3.0; reabre-se pela bandeja. Por isso o portão da Tarefa 2 mede o painel visível e ocioso, não minimizado.

**Metas e gatilho de troca (orçamentos finais):** o processo principal fica em até 10 MB privados (alvo 8 MB), 35 MB de working set (alvo 32 MB) e 0,8% de um núcleo em repouso (alvo 0,6%, com a cadência UIA de 2 s); o processo do painel fica em até 80 MB privados (alvo 75 MB) e 60 MB de working set, abre em até 600 ms no percentil 95, termina em até 3 s depois de fechar e consome até 2% de um núcleo em 60 Hz quando ocioso. A validação final mediu, em release: núcleo 8,07–8,46 MB privados, 31,4–33,0 MB de working set e 0,54–0,77% de um núcleo (≈0,03–0,05% do total em 16 threads) com Direct2D em modo software (WARP) e UIA em cache; painel 75,4–76,0 MB privados, 57,2–59,0 MB de working set, 330 ms p95 e 0,20–0,51% de um núcleo a 60 Hz. Os tetos anteriores (8 MB/25 MB/0,1% no núcleo; 60→70 MB no painel) foram revistos porque o piso oficial do GPUI 0.3.0 + D3D11 é 63,6–69,9 MB privados e a UIA de 2 s no próprio processo custa ~0,47% de um núcleo. Se uma mudança futura furar estes orçamentos, a decisão volta para o usuário: painel Win32 nativo, probe UIA em processo separado, renderizador GDI ou cadência UIA maior com mudança explícita da validade. Não será feito fork do GPUI nem troca silenciosa.

### 4.4 Clima e localização

| Abordagem | Chave | Observações | Veredito |
|---|---|---|---|
| Open-Meteo + IP + geocodificação Open-Meteo | Nenhuma | Clima atual e busca de cidade sem cadastro; 10 mil chamadas/dia no plano grátis não comercial; dados CC BY 4.0; sem SLA | **Recomendada** para uso pessoal |
| MET Norway Locationforecast | Nenhuma, mas exige `User-Agent` com contato | Global, permite uso comercial, cache mínimo de 3 h fora dos países nórdicos; símbolos próprios | Reserva condicionada a contato real do projeto |
| OpenWeatherMap | Sim | 60 chamadas/min e 1 mi/mês no grátis; mais cadastro e gestão de segredo | Não |
| Visual Crossing | Anônimo proibido em app distribuído | Exige backend ou aprovação escrita | Não |
| wttr.in | Nenhuma | Sem limites, SLA ou termos de dados confiáveis; histórico de quedas | Não |
| Serviço de localização do Windows | Não | Funciona em desktop desempacotado, mas exige `RequestAccessAsync`, configurações de privacidade e envia dados a Microsoft, HERE e Skyhook | Fora da primeira versão; opt-in futuro |

**Decisão proposta:** Open-Meteo para clima e busca de cidade; localização automática por IP com cache de 24 horas e provedores reserva (`ipwho.is`, depois `ipdata.free`, depois `freeipapi.com`); localização manual sempre disponível. A localização automática só é ativada depois de uma escolha explícita na primeira execução, com aviso de que o IP é visto pelo serviço de geolocalização.

A Open-Meteo é gratuita para uso não comercial, com atribuição CC BY 4.0. Se o app virar comercial, a fonte precisa mudar para o plano pago da Open-Meteo ou para a MET Norway. A MET Norway é uma reserva global sem chave, mas exige um `User-Agent` com contato real do projeto e cache mínimo de 3 h fora dos países nórdicos; ela só entra quando o projeto tiver uma URL ou e-mail válido para identificar o app. Sem esse contato, a primeira versão fica só com a Open-Meteo e com a localização manual.

## 5. Arquitetura recomendada

### 5.1 Visão de processos

```
Processo principal (monitor-de-barra.exe)
  Thread de controle (Win32)
    Janela oculta "MonitorDeBarra.Control"
    Bandeja nativa (Shell_NotifyIcon), menu e instância única
    Aplica planos de ícones e repassa comandos ao coordenador
  Coordenador (thread própria, canais std)
    AppState, validação, snapshot, fila de persistência
  Thread da barra (Win32 dedicada)
    Janela oculta "MonitorDeBarra.Host": timer, TaskbarCreated, energia
    Faixa "MonitorDeBarra.Strip": filha de Shell_TrayWnd
    Direct2D -> DIB pré-multiplicado -> UpdateLayeredWindow
    Nunca chama UIA, rede, driver, disco ou SendMessage ao Explorer
  Worker UIA
    Apartamento COM próprio; snapshot de geometria a cada 2 s
    Publica snapshot por canal; não toca em janela nem desenha
  Threads de trabalho
    Sensores: D3DKMT/NVML + memória compartilhada da CPU
    Clima: WinHTTP, localização por IP, geocodificação, cache e backoff
    Persistência: config.json atômico, .bak e quarentena
  Servidor do painel (thread própria)
    named pipe do usuário atual, job object e processo filho da UI

Processo do painel (monitor-de-barra-ui.exe), sob demanda
  GPUI 0.3.0 (Direct3D 11 + DirectWrite + AccessKit)
  Janela de configurações com três abas
  Cliente do named pipe; sai ao fechar a última janela

Serviço auxiliar (monitor-cputemp.exe), opcional
  LocalSystem
  PawnIO (módulos AMD/Intel) -> temperatura -> memória compartilhada

Driver PawnIO, opcional
  Instalado pelo winget pelo fluxo elevado de ativação da CPU
```

Nenhuma dessas partes compartilha janelas. O coordenador é o único dono do estado e conversa por canais com a bandeja, a faixa, os workers e o servidor do painel. A thread da barra recebe apenas um sinal `PostMessageW(WM_APP_COMMAND)` e lê o modelo de um canal; nunca recebe chamadas síncronas. O worker UIA só entrega `GeometrySnapshot` para a thread da barra. O painel fala apenas com o coordenador pelo named pipe, nunca com a thread da barra nem com o Explorer.

O processo principal não usa runtime assíncrono: são threads dedicadas e canais `std::sync::mpsc`. A thread da barra é um laço Win32 clássico, sem `await`, sem I/O e sem alocação por quadro. O painel usa o executor do próprio GPUI mais uma thread bloqueante para o pipe.

### 5.2 Módulos

| Módulo | Responsabilidade | Não faz |
|---|---|---|
| `domain` | Tipos e regras: indicador, leitura, condição do tempo, formatação | Não acessa Windows, rede nem disco |
| `config` | Estrutura versionada, padrões, validação, carga e gravação atômica | Não decide layout |
| `config_store` | Ler, validar, aplicar padrões e gravar configuração e cache | Não conhece UI |
| `net` | Cliente HTTP (WinHTTP), timeout, cabeçalhos, erros tipados | Não conhece clima |
| `weather` | Clima atual (Open-Meteo), localização por IP em cadeia, busca de cidade, cache e backoff | Não desenha; não usa chave |
| `sensors` | Cadeia de fontes, intervalo, estado e leitura da GPU e da CPU | Não instala driver |
| `cpu_ipc` | Layout da memória compartilhada, seqlock e validação | Não lê registradores |
| `platform::taskbar::host` | Janela oculta, mensagem `TaskbarCreated`, timer de 1 s, energia | Não contém regra de negócio |
| `platform::taskbar::probe` | Worker UIA e leitura de janelas filhas; publica snapshot de geometria | Não desenha nem posiciona |
| `platform::taskbar::placement` | Função pura de posição, compacto e oculto | Não chama Windows |
| `platform::taskbar::strip` | Janela filha em camadas; pintura, mouse, dica, clique | Não decide o que é um dado válido |
| `platform::tray` | Ícone único, ícones numéricos de fallback e menu nativo (`Shell_NotifyIconW` + `TrackPopupMenuEx`) | Não desenha a faixa |
| `platform::single_instance` | Mutex `Local\MonitorDeBarra.Instance`; segunda instância avisa a primeira pelo nome da janela de controle | Não usa plugin nem arquivo de trava |
| `platform::panel` | Inicia `monitor-de-barra-ui.exe`, job object `KILL_ON_JOB_CLOSE`, pipe, foco e encerramento gracioso | Não conhece regra de negócio |
| `platform::autostart` | Valor em `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; lê estado efetivo | Não usa tarefa agendada |
| `platform::theme` | Tema do sistema, cor de destaque, DPI e métricas para a faixa e a bandeja | — |
| `render` | Direct2D/DirectWrite, superfície DIB, ícones vetoriais, visão da faixa, ícones da bandeja | Não posiciona janela nem lê dados |
| `ui_ipc` (core) | Tipos do protocolo, `AppSnapshot`, comandos, respostas, enquadramento JSON com tamanho máximo | Não abre pipe nem processo |
| `ui_transport` (core) | Servidor e cliente de named pipe, SDDL do usuário atual, timeout de conexão, leitura e escrita bloqueantes | Não interpreta comandos |
| `backend` | Coordenador: `AppState`, valida, aplica comandos, serializa persistência, gera snapshots e decide redesenho | Não cria janelas nem acessa o registro diretamente |
| `workers` | Threads de sensores, clima e persistência, com canais e parada limpa | Não tocam a faixa nem o painel |
| `ui` (`crates/ui`) | Painel GPUI: janela, barra de título, temas, widgets, três abas, estado visual e cliente do pipe | Não guarda regra de negócio, não lê disco, registro ou rede |
| `setup_cpu` | Fluxo elevado para instalar e remover o auxiliar e o serviço | Não roda no processo normal |
| `app` | Monta threads, janela de controle, bandeja, faixa e painel; trata flags de linha de comando | — |

### 5.3 Contratos principais

```rust
enum IndicatorKind { Gpu, Cpu, Weather }

enum ReadingState {
    Loading,
    Ok { value_c: f32, at_unix_ms: i64 },
    Stale { value_c: f32, at_unix_ms: i64 },
    Unavailable(UnavailableReason),
    Error,
}

enum UnavailableReason {
    NeedsSetup, DriverMissing, UnsupportedHardware, NoReading, NeedsLocation, Offline,
}

trait SensorProvider: Send {
    fn kind(&self) -> IndicatorKind;
    fn sample(&mut self) -> Result<f32, SensorError>;
}

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>, // Retry-After, RateLimit-Reset, ...
    body: Vec<u8>,
}

trait HttpClient: Send + Sync {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse, HttpError>;
}

struct StripModel {
    segments: Vec<IndicatorView>, // ordem, ícone, texto, estado
}

struct GeometrySnapshot {
    taskbar: isize,
    orientation: Orientation, // HorizontalBottom, HorizontalTop, VerticalLeft, VerticalRight, Unsupported
    bar: Rect,
    tray_left: i32,
    occupied: Vec<(i32, i32)>, // faixas em pixels físicos, relativas ao cliente da barra
    buttons_right: i32,
    captured_at: Instant,
}
```

O protocolo do painel fica em `monitor-core::ui_ipc`, com JSON precedido de `u32` little-endian com o tamanho e teto de 1 MiB por quadro:

```rust
enum UiClientMessage {
    Hello { protocol_version: u32, pid: u32, tab: Option<PanelTab> },
    Command { id: u64, command: UiCommand },
}

enum UiServerMessage {
    Welcome { protocol_version: u32, snapshot: AppSnapshot },
    Snapshot(AppSnapshot),
    CommandResult { id: u64, result: Result<UiValue, UiError> },
    ProtocolMismatch { supported: u32 },
    Focus,
    Shutdown,
}

enum UiCommand {
    SetIndicatorVisible { kind: IndicatorKind, visible: bool },
    MoveIndicator { kind: IndicatorKind, delta: i8 },
    SetRefresh { kind: RefreshKind, value: u32 },
    SetTheme { theme: Theme },
    SetTrayMode { mode: TrayMode },
    SetFallbackIconMode { mode: FallbackIconMode },
    SetStartup { enabled: bool },
    UseIpLocation,
    SetManualLocation { place: Place },
    ClearLocation,
    SearchPlaces { query: String },
    RefreshNow { kind: Option<IndicatorKind> },
    OpenExternal { url: String },
    OpenLogs,
    ActivateCpuHelper,
    RemoveCpuHelper,
}
```

`AppSnapshot` é tipado em Rust dos dois lados: versão do app, `SaveStatus`, `ConfigLoadStatus`, `Config`, `indicators: Vec<IndicatorView>`, `readings`, `weather`, `helper`, `placement_mode`, `first_run`, `attribution_links` e, depois da Tarefa 11, `startup_effective`. O painel não recebe HTML nem executa comandos arbitrários: cada comando é validado no coordenador.

`RefreshNow` nunca falha só porque o clima está em descanso: devolve `UiValue::Refreshed { sensors_updated: bool, weather_updated: bool, weather_retry_after_secs: Option<u64> }`. O limite de 5 min vale só para chamadas ao provedor de clima; GPU e CPU podem ser lidas na hora e pedidos repetidos de sensor são coalescidos pela thread de sensores. `weather_updated` significa que a tentativa de clima foi iniciada, não que a rede respondeu.

A colocação é uma função pura, testável sem Windows:

```rust
struct PlacementInput {
    bar: Rect,
    tray_left: i32,
    buttons_right: i32,
    occupied: Vec<(i32, i32)>,
    orientation: Orientation,
    snapshot_age_ms: u64,
}

struct Placement { x: i32, y: i32, width: i32, height: i32, mode: PlacementMode }

fn place(
    input: &PlacementInput,
    full: Size,
    compact: Size,
    bar_height: i32,
    scale: f32,
) -> Placement;
```

### 5.4 Fluxo dos sensores

1. O `SensorService`, na thread de sensores, acorda no intervalo configurado (padrão 5 s, opções 2, 5 e 10 s) e aceita um pedido de leitura imediata por canal.
2. Para GPU, consulta D3DKMT uma vez por ciclo, sem exigir trabalho recente da GPU. Um valor entre 10 e 110 °C vira leitura `Ok`. Valor 0, ausente ou fora da faixa conta como falha.
3. Depois de duas falhas de D3DKMT em uma máquina com GPU NVIDIA, o serviço carrega a NVML uma vez e passa a tentar NVML antes de desistir. A NVML nunca é carregada quando D3DKMT está funcionando. Uma GPU Intel ou uma leitura impossível vira `Unavailable(UnsupportedHardware)` ou `Unavailable(NoReading)`.
4. Para CPU, lê a memória compartilhada a cada ciclo. Valida magia, versão, seqlock e idade máxima de 15 s. Status do auxiliar vira `Ok`, `Unavailable(NeedsSetup)`, `DriverMissing`, `UnsupportedHardware` ou erro específico.
5. Só envia evento ao coordenador quando algum valor ou estado muda. O coordenador recalcula o `StripModel` e o snapshot; a thread da barra redesenha só o segmento afetado.
6. Depois de duas falhas seguidas, o valor anterior vira `—` com estado indisponível. Antes disso, mantém o último valor bom com aviso de leitura atrasada na dica.
7. Em falha persistente, o serviço aumenta o intervalo até 60 s, com backoff 5 s, 15 s, 60 s, e volta ao normal no primeiro sucesso. Ao voltar da suspensão, força uma leitura imediata.

### 5.5 Fluxo do clima

1. Ao iniciar, carrega o cache local. Se houver dado, mostra na hora; se estiver vencido, atualiza em segundo plano.
2. Localização: na primeira execução, a aba Clima pergunta como localizar, com “Detectar por IP”, “Escolher cidade” e, no futuro, “Usar localização do Windows”. O clima não consulta IP antes dessa escolha.
3. Localização automática: reutiliza a última localização por 24 h. Depois disso, consulta `ipwho.is`; em falha, `ipdata.free`; em falha, `freeipapi.com`. Arredonda latitude e longitude para duas casas, salva cidade, região, país, fuso e origem, e nunca salva o IP. Falha mantém a última localização conhecida.
4. Clima: chama a Open-Meteo com latitude, longitude, `current=temperature_2m,weather_code,is_day`, `timezone=auto` e `timeformat=unixtime`. O `unixtime` evita erro de horário de verão; o fuso IANA vem na resposta. Sem chave.
5. Sucesso valida faixas e código, normaliza o snapshot, grava o cache de forma atômica e atualiza a UI. Intervalo padrão: 30 min; opções: 15, 30 e 60 min. O `current` da Open-Meteo muda a cada 15 min, então 30 min é suficiente e gera cerca de 48 chamadas por dia, longe do limite de 10 mil.
6. Falha agenda nova tentativa com jitter: 1, 2, 5, 15, 30 e 60 min, até 30 min. Uma nova tentativa imediata do clima só acontece em “Atualizar agora”, no máximo uma vez a cada 5 min. O limite não se aplica às leituras locais de GPU e CPU, que podem ser atualizadas na hora e são coalescidas pela thread de sensores; o botão “Atualizar agora” do painel e o item da bandeja sempre atualizam os sensores e tentam o clima respeitando o descanso. Depois de três falhas seguidas, o circuito fica aberto por 30 min e o app usa o cache.
7. Cache: TTL de 30 min para tentar atualizar; acima de 2 h o estado vira `Stale`; acima de 24 h vira muito antigo. A faixa continua mostrando o último valor, e a dica (faixa e bandeja) e a aba Clima mostram “Atualizado às HH:mm”; para dados velhos, a dica traz também “Desatualizado” ou “Muito desatualizado” (a aba Clima mostra a idade relativa).
8. Sem cache e sem rede, mostra `—` e ícone desconhecido. Sem localização, o clima pede configuração na aba Clima.
9. Busca manual: após 500 ms sem digitar e com pelo menos 3 caracteres, consulta a geocodificação da Open-Meteo com `count=5&language=pt&format=json`; mostra cidade, estado e país; a escolha é salva com coordenadas e nome. Sem resultado, mostra “Nenhuma cidade encontrada” e permite editar a busca; nenhum outro provedor é consultado.
10. Atribuição perto do clima: “Dados meteorológicos: Open-Meteo.com (CC BY 4.0)” com link; se `ipdata.free` for usado, “IP geolocation by ipdata.co”; na busca, “Open-Meteo Geocoding / GeoNames”.

### 5.6 Fluxo de configuração e início

- Arquivo: `%LOCALAPPDATA%\MonitorDeBarra\config.json`, `schema_version` 1, JSON legível.
- Gravação atômica em thread de persistência: arquivo temporário na mesma pasta, `sync_all`, troca de nome e cópia `.bak` da última versão boa. A UI nunca espera o disco. Se a leitura falhar, tenta `.bak`; se também falhar, renomeia o arquivo para `config.corrompido-<timestamp>.json`, usa padrões e avisa sem bloquear. Versão futura do schema abre em leitura, sem sobrescrever.
- Mudanças valem na hora. Não existe botão “Aplicar”. Se a gravação falhar, a configuração anterior continua valendo e a UI mostra o erro.
- Instância única por sessão com mutex `Local\MonitorDeBarra.Instance`. Segunda instância sem `--autostart`/`--hidden` avisa a janela `MonitorDeBarra.Control` da primeira para abrir o painel e sai; com flag, sai em silêncio. `--cpu-setup` e `--cpu-remove` são tratados antes do mutex para poderem rodar com o app já aberto.
- Início com o Windows: valor em `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` com `--autostart`. O estado efetivo também considera `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run`: se o Windows desabilitou a entrada pelo Gerenciador de Tarefas (valor binário com primeiro byte ímpar, como `0x03` ou `0x07`), o switch aparece desligado mesmo com o valor em `Run`. Ligar grava `Run` e remove o valor em `StartupApproved`; desligar remove os dois. Nesse modo não abre janela. Ao abrir pelo atalho ou executável sem flag, o app inicia em segundo plano e abre o painel; a primeira execução abre já na aba Clima. `--hidden` inicia sem painel.
- Onde fica: `%LOCALAPPDATA%\MonitorDeBarra\` para configuração, cache do clima e logs. É dado da máquina, não deve viajar em perfil móvel; por isso não usamos `%APPDATA%` em roaming.
- Comunicação com o painel: named pipe `\\.\pipe\MonitorDeBarra.Ui.v1.<SID>` com SDDL só para `SYSTEM` e o usuário atual, `PIPE_REJECT_REMOTE_CLIENTS`, uma conexão por vez e quadros JSON de até 1 MiB. O painel manda `Hello` com versão do protocolo, PID e aba; o coordenador responde `Welcome` com o snapshot. Divergência de versão ou PID encerra a conexão. Todo comando é validado no coordenador.
- Processo do painel: `monitor-de-barra-ui.exe` fica ao lado do principal. O principal o cria suspenso, atribui a um job object com `KILL_ON_JOB_CLOSE` e só então retoma. Ao abrir com o painel já aberto, manda `Focus`. Ao fechar a última janela, o painel sai; desconexão do pipe avisa o coordenador. Sair pelo menu envia `Shutdown`, espera até 1 s e encerra o job se preciso. Fechar o painel libera memória e D3D11; o app continua na bandeja. Sair fica no menu da bandeja.

### 5.7 Auxiliar de CPU

**Por que serviço e não tarefa agendada.** O BatteryHub usa uma tarefa sem gatilho, executada como SYSTEM e iniciada sob demanda. Funciona, mas exige ACL específica na tarefa e mais código de ciclo de vida. Um serviço pequeno, com início automático, é mais simples de instalar, diagnosticar e remover. O custo é um processo de cerca de 2 MB sempre ativo e leitura a cada 3 s, mesmo com o app fechado. Para a primeira versão, essa troca vale.

**Instalação, tudo em um único UAC:**

1. A pessoa clica em “Ativar leitura da CPU”. O app explica o que será instalado.
2. O app relança a si mesmo com `runas` e o argumento `--cpu-setup`.
3. A instância elevada verifica se o dispositivo PawnIO existe. Se não, executa `winget install --id namazso.PawnIO --exact --silent --accept-package-agreements --accept-source-agreements`. Se o winget falhar, retorna o link de instalação manual.
4. Copia `monitor-cputemp.exe` e os módulos `AMDFamily17.bin` e `IntelMSR.bin` para `%ProgramFiles%\Monitor de Barra\cpu-helper\`, com licenças e avisos.
5. Cria o serviço `MonitorDeBarraCpu`, início automático, conta LocalSystem, dependência do PawnIO, e o inicia.
6. O app normal acompanha o processo elevado e relê o estado do auxiliar.

**Remoção:** para e remove o serviço, apaga a pasta do auxiliar. O driver PawnIO permanece instalado, porque pode ser usado por outros programas; a interface diz isso com clareza.

**Memória compartilhada:** `Global\MonitorDeBarraCpuTemp_v1`, seção criada pelo serviço com SYSTEM tendo controle total e usuários interativos tendo somente leitura. Estrutura com magia, versão, seqlock, status, temperatura em décimos de grau e horário UTC. O leitor rejeita magia errada, versão diferente, leitura rasgada ou idade acima de 15 s.

**Leitura dos sensores:** o auxiliar abre `\\?\GLOBALROOT\Device\PawnIO`, carrega `AMDFamily17.bin` e, se recusado, `IntelMSR.bin`. Em AMD Zen, pega o mutex global `Access_PCI` e chama `ioctl_read_smn` no registro `0x00059800`, aplicando a fórmula pública do Tctl/Tdie e os descontos conhecidos dos modelos 1600X, 1700X, 1800X, 2700X e Threadripper 19xx/29xx. Em Intel, lê `MSR_TEMPERATURE_TARGET` (`0x1A2`) e `IA32_PACKAGE_THERMAL_STATUS` (`0x1B1`) com `ioctl_read_msr`. A instrução `EXECUTE` recebe o nome da função e um argumento de 64 bits. Valores fora de 1–125 °C são descartados. O helper também aceita `--once` para diagnóstico elevado no terminal.

**Formato do auxiliar:** o processo principal nunca abre o dispositivo PawnIO. O serviço só lê e publica; não aceita comandos, não abre rede e não mantém arquivo de log próprio. Falhas de leitura aparecem no status da memória compartilhada e no `--once`; falhas de início do serviço ficam no log de Serviços do Windows. “Abrir logs” no painel mostra só os logs do processo principal em `%LOCALAPPDATA%\MonitorDeBarra\logs`.

**Módulos e licença:** os módulos do PawnIO são LGPL-2.1-or-later, redistribuídos sem alteração, com `COPYING` e aviso de fonte. O PawnIO é instalado pelo winget, não embutido no app. O código do app não é derivado do BatteryHub.

### 5.8 Ciclo de vida da faixa

- A faixa é uma única janela filha de `Shell_TrayWnd`, com `WS_CHILD | WS_CLIPSIBLINGS` e `WS_EX_LAYERED | WS_EX_NOACTIVATE`, criada na thread da barra. Recebe pintura por `UpdateLayeredWindow`. Não há três janelas; os três indicadores são segmentos desenhados e testados por posição dentro dela.
- O worker UIA roda em thread própria, em apartamento COM dedicado. A cada 2 s com a faixa ativa (5 s em fallback), mede os elementos da barra (`StartButton`, botões de tarefa, `WidgetsButton`, ícones do sistema) e as janelas filhas de outros programas, e publica um `GeometrySnapshot` com horário. A thread da barra só lê o último snapshot; nunca chama UIA.
- A thread da barra nunca faz chamada síncrona ao Explorer, não usa `SendMessage` para janelas de outro processo, não acessa rede, disco, driver ou sensores. Se o snapshot estiver ausente ou com mais de 4 s, não cria nem move a faixa; após 3 s sem posição válida, entra o fallback.
- Cálculo do vão: borda esquerda da bandeja menos largura da faixa; limite esquerdo é a maior borda direita ocupada por botões, widgets ou outras janelas, mais uma folga. Se um widget de terceiro (por exemplo, o BatteryHub) ocupar o espaço, a faixa fica à esquerda dele. Nunca cobre botões, relógio ou ícones.
- Sem vão para o formato completo, remove rótulos e separadores e usa só ícones e números. Sem vão para o compacto por 3 s, entra o fallback.
- Histerese de colocação (`PlacementStabilizer`, função pura): a passagem para `Hidden` exige candidato `Hidden` contínuo por 3 s; a volta para `Full`/`Compact` exige 3 snapshots consecutivos do mesmo modo válido cobrindo pelo menos 10 s. Qualquer snapshot que quebre a sequência zera a contagem. `TrayOnly` força `Hidden` na hora; ao voltar para `TaskbarPreferred`, o host aplica o próximo snapshot fresco na hora (se não houver vão, continua oculto) e a recuperação automática posterior segue a regra normal. Isso impede piscar entre faixa e bandeja perto do limite de espaço.
- Em `TaskbarCreated` (Explorer reiniciado), recria a faixa e limpa órfãs da mesma classe. O timer de 1 s confere se a janela ainda existe e se continua filha da barra atual.
- Em mudança de tema, DPI ou borda, recalcula e redesenha. Em `PBT_APMSUSPEND`, pausa a pintura; em retomada, espera 2 s e força uma leitura e um novo snapshot.
- Em tela cheia, a faixa some junto com a barra. A borda é recalculada para baixo ou cima; barra vertical (esquerda/direita), monitores secundários, Start11 e layouts desconhecidos caem no fallback na primeira versão.
- Em `WM_SETTINGCHANGE` de tema, lê `SystemUsesLightTheme`; a faixa segue o tema da barra, não o seletor da janela.

### 5.9 Fallback por ícones da bandeja

- Modo automático: entra depois de 3 s sem posição para a faixa, UIA indisponível ou shell desconhecido. Com `TaskbarPreferred`, o fallback por falta de espaço é temporário: o probe continua a cada 5 s e a faixa volta sozinha quando o candidato válido se mantém por 3 snapshots em pelo menos 10 s (histerese da seção 5.8).
- Modo manual: o usuário escolhe “Ícones da bandeja” (`TrayOnly`) nas configurações e fica neles até escolher “Na barra de tarefas”; ao voltar, a faixa aparece na hora no monitor escolhido se houver vão (sem esperar a histerese automática de 10 s).
- **Padrão no fallback:** um ícone 32×32 por indicador visível, com glifo e número desenhados, e dica com valor completo. É a alternativa mais próxima dos indicadores independentes e o que o BatteryHub faz. O ícone principal do app não aparece nesse modo para não duplicar.
- **Opção “Ícone único”:** um só ícone com dica `GPU 45° · CPU 52° · Clima 28°`; clique esquerdo abre o painel na aba Painel, clique direito abre o menu. Serve para quem acha três ícones demais.
- Quando nenhum indicador está visível, o ícone principal aparece para dar acesso ao painel e ao menu.
- Clique esquerdo em um ícone numérico abre as configurações na aba do indicador; clique direito abre o menu completo (mostrar/ocultar indicadores, atualizar agora, abrir configurações, sair).
- Os ícones são atualizados só quando o valor ou o estado muda. São recriados em `TaskbarCreated`.
- Como o Windows 11 esconde ícones novos no menu `^`, a janela de configurações explica onde ativá-los e oferece o modo “Ícone único”.

## 6. Interface e experiência

### 6.1 Direção visual

Inspiração no Windows 11, sem parecer painel de diagnóstico. Superfície neutra, cartões claros, tipografia Segoe UI Variable com queda para Segoe UI, um único estilo de botão primário, toggles no lugar de caixas de seleção, cantos arredondados, cor de destaque do sistema. Sem vidro, sem gradientes chamativos, sem métricas decorativas.

| Token | Claro | Escuro |
|---|---|---|
| Fundo | `#F3F3F3` | `#202020` |
| Superfície | `#FFFFFF` | `#2B2B2B` |
| Superfície secundária | `#FAFAFA` | `#323232` |
| Borda | `#E5E5E5` | `#3D3D3D` |
| Texto | `#1B1B1B` | `#FFFFFF` |
| Texto secundário | `#5D5D5D` | `#C8C8C8` |
| Destaque | cor do Windows, queda `#0F6CBD` | cor do Windows, queda `#60CDFF` |
| Atenção | `#9D5D00` | `#FFB74D` |
| Perigo | `#C42B1C` | `#FF6B5E` |

Na faixa, o texto segue o tema da barra: `#1A1A1A` no claro e `#FFFFFF` no escuro. Fundo transparente, realce suave no item sob o ponteiro. Temperaturas a partir de 80 °C usam cor de atenção; a partir de 90 °C, cor de perigo. A cor nunca é o único sinal: a dica traz o texto e o estado.

O seletor Claro/Escuro/Sistema vale para a janela de configurações. A faixa sempre segue o tema da barra do Windows (`SystemUsesLightTheme`), porque texto claro sobre barra clara ficaria ilegível. A cor de destaque da janela vem do Windows, com queda para `#0F6CBD` no claro e `#60CDFF` no escuro.

### 6.2 Janela de configurações

Tamanho lógico de 600×680 DIP, mínimo 520×560, altura limitada pela área útil menos 48 DIP; sem botão maximizar nem minimizar (`is_minimizable: false`; o GPUI 0.3.0 não expõe flag de maximizar, e a barra de título própria não oferece o botão). Barra de título própria de 40 DIP, arrastável, com ícone, título “Monitor de Barra” e botão Fechar; bordas redimensionáveis. Fundo sólido, sem Mica nem vidro; o tema escolhido controla a janela inteira, inclusive a barra de título. Conteúdo com margem de 24 DIP. Se faltar altura, o corpo rola na vertical; nunca corta controles. O botão de fechar e `Esc` fecham a janela; `Alt+F4` continua funcionando pelo Windows. Se o shell forçar minimização (Win+D), o painel trata como fechar para a bandeja e encerra o processo; reabre-se pela bandeja.

```
+----------------------------------------------------+
|  ( Painel )   Clima     Sistema                    |
+----------------------------------------------------+
|  Prévia na barra de tarefas                        |
|  +----------------------------------------------+  |
|  |                    GPU 45°  CPU 52°  ☀ 28°  |  |
|  +----------------------------------------------+  |
|                                                    |
|  Indicadores                                       |
|  +----------------------------------------------+  |
|  | ≡  GPU   Temperatura da GPU   45 °C    [on] |  |
|  | ≡  CPU   Temperatura da CPU   52 °C    [on] |  |
|  | ≡  ☀    Clima                 28 °C    [on] |  |
|  +----------------------------------------------+  |
|                                                    |
|  Atualização                                       |
|  Sensores          ( 2 s ) ( 5 s ) ( 10 s )        |
|  Clima             ( 15 min ) ( 30 min ) ( 60 min )|
|                         [ Atualizar agora ]        |
+----------------------------------------------------+
```

Aba **Clima**:

```
+----------------------------------------------------+
|  Agora em São Paulo, SP                            |
|  ☁  Chuva fraca                         24 °C     |
|  Atualizado às 14:32                               |
|                                                    |
|  Localização                                       |
|  ( Detectar por IP )   ( Escolher cidade )         |
|  A detecção usa seu IP para estimar a cidade.      |
|  O provedor de localização vê seu IP e a           |
|  localização é aproximada.              [Detectar] |
|                                                    |
|  ou, no modo manual:                               |
|  Cidade                                            |
|  [ Buscar cidade...                             ]  |
|  Resultados: São Paulo, SP, Brasil · São Paulo...  |
|                                                    |
|  Dados meteorológicos: Open-Meteo.com (CC BY 4.0)  |
+----------------------------------------------------+
```

Na primeira execução, a janela abre na aba Clima com as duas opções e nenhuma chamada de rede de localização foi feita ainda. O usuário escolhe “Detectar por IP” ou “Escolher cidade”. Só depois de “Detectar por IP” o app consulta `ipwho.is`.

Aba **Sistema**:

```
+----------------------------------------------------+
|  Aparência        ( Claro ) ( Escuro ) ( Sistema ) |
|                                                    |
|  Inicialização                                     |
|  Iniciar com o Windows                       [on]  |
|  Abre em segundo plano, sem janela.                |
|                                                    |
|  Temperatura da CPU                                |
|  O Windows não expõe a temperatura da CPU.         |
|  O auxiliar usa o driver assinado PawnIO.          |
|  [ Ativar leitura da CPU ]                         |
|                                                    |
|  Posição dos indicadores                           |
|  ( Na barra de tarefas )  ( Ícones da bandeja )    |
|  Se a barra não tiver espaço:                      |
|  ( Ícones numéricos )  ( Ícone único )             |
|                                                    |
|  Sobre · Privacidade · Open-Meteo                  |
+----------------------------------------------------+
```

O painel não tem botão “Salvar”: cada mudança é aplicada na hora e confirmada por um aviso curto “Salvo” ou por um erro inline. O rodapé da aba Sistema mostra a versão e abre a pasta de logs. O tema Claro/Escuro/Sistema vale para a janela inteira, inclusive a barra de título; a faixa segue a barra do Windows.

### 6.3 Estados

| Situação | Faixa | Janela |
|---|---|---|
| Primeira leitura | `—` no segmento | Texto “Lendo…” na linha, sem tela vazia |
| GPU/CPU sem leitura | `—` esmaecido | Linha “Sem leitura” e motivo; na CPU, botão de ativação |
| Auxiliar não instalado | `CPU —` | Explica o que é e oferece “Ativar leitura da CPU” |
| Clima sem localização | ícone desconhecido e `—` | Aba Clima pede localização, com busca em foco |
| Offline com cache | último valor; dica diz “desatualizado há X min” | Aviso discreto com hora da última atualização |
| Offline sem cache | `—` | Aviso e botão “Tentar novamente” |
| Faixa sem espaço, UIA indisponível ou shell desconhecido | some em 3 s; ícones na bandeja | Aviso “Modo alternativo: ícones da bandeja” |
| Temperatura alta | texto em atenção ou perigo | Linha correspondente com a mesma cor |

Textos em pt-BR, diretos, sem termos como “telemetria de sensores” na tela principal. Exemplo de erro: “Não foi possível falar com o serviço de clima. Vamos tentar de novo em 2 min.”

### 6.4 Teclado e acessibilidade

- Acessibilidade pelo AccessKit do GPUI: cada controle tem `.id` estável (itens usam o `kind` ou o índice dos dados, nunca a posição), papel AccessKit (`TabList`, `Tab`, `TabPanel`, `Switch`, `Button`, `RadioButton`, `TextInput`), nome por `.aria_label` e estado por `.aria_selected`/`.aria_toggled`/`.aria_value`. Textos decorativos não entram na árvore.
- Tab e Shift+Tab percorrem abas, controles e linhas na ordem visual (`.tab_stop(true)` e tratamento de Tab no root). Setas trocam abas e opções segmentadas; Espaço/Enter acionam botões e interruptores; Esc fecha; Ctrl+1/2/3 trocam de aba; F5 atualiza. Sem atalho global na v1.
- Foco visível com anel de 2 DIP na cor de destaque, nunca só mudança de fundo. Alvos de pelo menos 32×32 DIP, 44 DIP nas ações principais. O botão da barra de título tem nome “Fechar”; não há botão Minimizar.
- Contraste mínimo 4,5:1 para texto; a cor de destaque é ajustada se não atingir contraste com o texto do botão. Em Alto Contraste do Windows (`SPI_GETHIGHCONTRAST`), usar cores do sistema (`GetSysColor`) e manter o anel de foco. Sem animações decorativas; nenhuma transição é necessária para entender estado.
- Anúncios para leitor de tela em nós `Role::Status`/`Role::Alert` atualizados só em “Salvo”, erros e mudança de estado; nunca a cada leitura de 5 s.
- A faixa nativa não substitui o painel: leituras completas, localização e configuração ficam no painel acessível. O Narrador precisa operar as três abas sem mouse.
- O campo de busca de cidade é um `TextInput` próprio sobre `EntityInputHandler` do GPUI, com foco, cursor, seleção, copiar/colar, IME e acentos. A base segue o exemplo oficial `input.rs` do GPUI (Apache-2.0), com atribuição; não usar campo só de desenho.

## 7. Estrutura inicial do projeto

```
monitor-de-barra/
├─ Cargo.toml                      # workspace
├─ Cargo.lock
├─ rust-toolchain.toml
├─ crates/
│  ├─ core/                        # biblioteca sem UI
│  │  ├─ Cargo.toml
│  │  └─ src/
│  │     ├─ lib.rs
│  │     ├─ domain.rs              # indicadores, leituras, WMO, formatação, PlacementMode
│  │     ├─ config.rs              # Config, padrões, validação, schema
│  │     ├─ config_store.rs        # carga, backup, escrita atômica
│  │     ├─ net.rs                 # WinHTTP + HttpResponse
│  │     ├─ ui_ipc.rs              # protocolo, AppSnapshot, comandos, enquadramento
│  │     ├─ ui_transport.rs        # servidor e cliente de named pipe
│  │     ├─ cpu_ipc.rs             # memória compartilhada, seqlock
│  │     ├─ weather/
│  │     │  ├─ mod.rs              # orquestração, cache, backoff
│  │     │  ├─ open_meteo.rs
│  │     │  ├─ geocode.rs
│  │     │  ├─ geolocate.rs        # ipwho.is -> ipdata.free -> freeipapi
│  │     │  └─ cache.rs
│  │     └─ sensors/
│  │        ├─ mod.rs              # SensorProvider, SensorService
│  │        ├─ service.rs
│  │        ├─ gpu_d3dkmt.rs
│  │        ├─ gpu_nvml.rs
│  │        └─ cpu_client.rs
│  ├─ app/                         # binário monitor-de-barra.exe (Win32 nativo)
│  │  ├─ Cargo.toml
│  │  ├─ build.rs                  # ícone e versão do executável
│  │  └─ src/
│  │     ├─ main.rs                # flags antes do mutex: --cpu-setup, --cpu-remove
│  │     ├─ lib.rs                 # run(): monta controle, backend, painel e barra
│  │     ├─ control.rs             # janela oculta, mensagens, bandeja e comandos
│  │     ├─ state.rs               # AppState, snapshot, regras de comando
│  │     ├─ backend.rs             # coordenador, fila de persistência, broadcasts
│  │     ├─ workers/
│  │     │  ├─ mod.rs
│  │     │  ├─ sensors.rs          # thread de sensores
│  │     │  ├─ weather.rs          # thread de clima e busca de cidades
│  │     │  └─ persistence.rs      # thread de config.json
│  │     ├─ tray.rs                # Shell_NotifyIconW, ícones e menu
│  │     ├─ setup_cpu.rs           # --cpu-setup / --cpu-remove elevados
│  │     ├─ platform/
│  │     │  ├─ mod.rs
│  │     │  ├─ autostart.rs        # HKCU Run + leitura efetiva
│  │     │  ├─ panel.rs            # processo da UI, job object, pipe e foco
│  │     │  ├─ single_instance.rs  # mutex e aviso à janela de controle
│  │     │  ├─ theme.rs            # tema, destaque, DPI
│  │     │  └─ taskbar/
│  │     │     ├─ mod.rs           # canal do backend para a thread da barra
│  │     │     ├─ host.rs          # janela oculta, timer, TaskbarCreated
│  │     │     ├─ probe.rs         # worker UIA + janelas filhas
│  │     │     ├─ placement.rs     # geometria pura
│  │     │     └─ strip.rs         # janela em camadas, mouse, dica
│  │     └─ render/
│  │        ├─ mod.rs
│  │        ├─ d2d.rs              # Direct2D/DirectWrite + DIB
│  │        ├─ icons.rs            # ícones vetoriais
│  │        ├─ strip_view.rs       # visão da faixa e desenho
│  │        └─ tray_icon.rs        # RGBA/HICON dos ícones numéricos
│  ├─ ui/                          # binário monitor-de-barra-ui.exe (GPUI 0.3.0)
│  │  ├─ Cargo.toml
│  │  ├─ build.rs                  # ícone e versão do executável
│  │  ├─ assets/icons/*.svg        # ícones vetoriais próprios (MIT)
│  │  └─ src/
│  │     ├─ main.rs                # --tab, application(), QuitMode::LastWindowClosed
│  │     ├─ lib.rs
│  │     ├─ assets.rs              # AssetSource dos SVGs
│  │     ├─ panel_app.rs           # entidade raiz, atalhos, título, abas e evento do pipe
│  │     ├─ pipe_client.rs         # cliente do named pipe em thread própria
│  │     ├─ theme.rs               # paletas, destaque, alto contraste
│  │     ├─ view_model.rs          # estado visual e regras puras
│  │     ├─ widgets/
│  │     │  ├─ mod.rs
│  │     │  ├─ titlebar.rs         # arrastar, fechar
│  │     │  ├─ button.rs
│  │     │  ├─ switch.rs
│  │     │  ├─ segmented.rs
│  │     │  ├─ tabs.rs
│  │     │  ├─ text_input.rs       # EntityInputHandler, seleção e IME
│  │     │  └─ toast.rs
│  │     └─ views/
│  │        ├─ mod.rs
│  │        ├─ panel.rs
│  │        ├─ climate.rs
│  │        └─ system.rs
│  └─ cputemp/                     # binário monitor-cputemp.exe
│     ├─ Cargo.toml
│     └─ src/
│        ├─ main.rs                # serviço; --once para diagnóstico
│        ├─ service.rs             # ciclo SCM, status, parada
│        └─ pawnio.rs              # AMD Zen / Intel MSR via PawnIO
├─ helper/
│  └─ pawnio/
│     ├─ AMDFamily17.bin
│     ├─ IntelMSR.bin
│     ├─ COPYING
│     └─ NOTICE.md
├─ assets/
│  ├─ app-icon.png
│  └─ app.ico
├─ scripts/
│  ├─ make-icons.ps1               # gera PNG/ICO simples sem dependência externa
│  ├─ build.ps1                    # fmt, clippy, testes e release
│  ├─ package.ps1                  # zip com os três exes, módulos e licenças
│  ├─ inspect-taskbar.ps1
│  ├─ capture-window.ps1
│  ├─ smoke.ps1
│  └─ measure-perf.ps1
└─ docs/
   ├─ ARCHITECTURE.md
   ├─ PRIVACY.md
   ├─ TESTING.md
   ├─ PERF.md
   └─ UNINSTALL.md
```

Dependências previstas, travadas no `Cargo.lock`: `windows = 0.101` para Win32, WinHTTP, Direct2D, DirectWrite, UIA, D3DKMT, Shell e named pipes; `serde` e `serde_json`; `nvml-wrapper = "=0.13.0"` opcional para GPU NVIDIA; `windows-service = 0.8` só no auxiliar; no painel, `gpui = "=0.3.0"`, `gpui_platform = "=0.3.0"`, `async-channel = "2.5"`, `raw-window-handle = "0.6"` (conferir `IsIconic`) e `windows = 0.101` apenas para tema, cor de destaque e alto contraste (além dos tipos do núcleo). O GPUI traz `windows 0.62` internamente; os tipos `windows 0.101` do app e do núcleo não cruzam a fronteira do painel. Não há Tauri, WebView2, tokio, Node, npm nem bundler. O build release do painel exige `fxc.exe` do Windows SDK; os `build.rs` de app e ui embutem ícone e versão com `embed-resource`. `gpui-pre`, `gpui-component` e forks não oficiais do GPUI estão proibidos.

## 8. Estratégia de testes

### Unitários

- Formatação de temperatura, arredondamento, símbolo de grau, estado indisponível e limites de cor (80 °C e 90 °C).
- Mapeamento dos 29 códigos WMO documentados pela Open-Meteo (incluindo 97, tempestade forte) para condição, ícone e rótulo em pt-BR; código desconhecido cai em “Condição não identificada”.
- Horário local e formatação de “Atualizado às HH:mm” com `unixtime` e deslocamento UTC, inclusive em virada de horário de verão.
- Configuração: padrões, limites, ordem dos indicadores, JSON desconhecido, versão futura em leitura, `.bak`, arquivo corrompido e falha de gravação.
- Colocação: vão grande, compacto, sem vão, widget de terceiro no caminho, snapshot vencido, DPI 100/125/150/200%, barra embaixo e em cima, barra vertical tratada como fallback, histerese de 3 s para cair e 3 snapshots/10 s para voltar, alternância sem piscar.
- Backoff do clima com jitter, circuito aberto, regras de cache/idade e `Retry-After`.
- Parsers com respostas reais gravadas: Open-Meteo, `ipwho.is`, `ipdata.free`, `freeipapi.com`, geocodificação e casos de erro.
- Seqlock e validação da memória compartilhada da CPU; conversão de décimos de grau da GPU e filtro de valores plausíveis.
- `AppState`: aplicar configuração, gerar snapshot, diff de indicadores, fila de persistência (não aplicar antes de `SaveResult(Ok)`), erro mantendo o config anterior e supressão de repintura quando o texto não muda; “Atualizar agora” sempre atualiza sensores e só respeita os 5 min no clima; `StartupApproved` desabilitado aparece como inicialização desligada.
- Protocolo do painel: comandos válidos e inválidos, intervalos fora da faixa, cidade vazia, localização não escolhida, URL fora da allowlist, limite de 5 min do “Atualizar agora” com relógio injetado e fila de até 16 mudanças de configuração.
- `ui_ipc`/`ui_transport`: ida e volta de cada mensagem, quadro truncado ou acima de 1 MiB, JSON inválido, versão diferente, PID diferente, segundo cliente recusado, desconexão e reconexão.
- `view_model` do painel: aba inicial (Clima na primeira execução; argumento `--tab` vence), atalhos de aba, debounce e mínimo de 3 caracteres da busca, resultado de busca associado ao pedido certo, “Salvo” só quando o timestamp/sequência muda, erro inline, estados do auxiliar e descanso do clima exibido como texto secundário em “Atualizar agora” (o botão permanece habilitado; só desabilita com pedido pendente).
- Tema: contraste do destaque ajustado para 4,5:1, paletas claro/escuro e escolha de cores do alto contraste.

### Integração

- Cliente WinHTTP contra servidor local em `127.0.0.1`, com respostas boas, erro HTTP, `Retry-After`, JSON inválido e timeout.
- Serviço de clima com relógio e cliente falsos: sucesso, falha, cache vencido, localização manual, troca de localização, consentimento de IP.
- Serviço de sensores com provedores falsos: transição para indisponível, recuperação, somente redesenhar o que mudou.
- Cliente da CPU lendo memória compartilhada criada pelo teste, inclusive versão errada e leitura rasgada.
- Colocação a partir de snapshots UIA gravados nesta máquina, incluindo a janela do BatteryHub como bloco ocupado.
- Named pipe real entre `UiServer` e `UiClient`: `Hello`/`Welcome`, comando e `CommandResult`, snapshot, `Focus` e `Shutdown`; fechar o cliente avisa o servidor; servidor recusa PID ou versão errados.
- Ciclo de vida do painel GPUI: abrir, fechar e reabrir 20 vezes; cada abertura é um `monitor-de-barra-ui.exe` novo; depois de fechar não sobra processo, pipe ou janela. Matar o processo principal com o painel aberto não deixa UI órfã (job object). Matar o painel não derruba o principal; a próxima abertura cria outro.

### Testes no Windows real

- Executar o app e conferir por script que `MonitorDeBarra.Strip` existe, está visível, é filho de `Shell_TrayWnd` e não cruza os botões nem o widget do BatteryHub. Conferir também que o snapshot UIA encontrou os botões e a bandeja nesta build 26300.
- Build release do painel com `fxc.exe` do Windows SDK e abertura em GPU Direct3D 11 real; se faltar `fxc.exe`, o build falha com mensagem clara e `GPUI_FXC_PATH` documentado.
- Capturas do painel nos temas claro e escuro e da faixa nos temas da barra; 100% e, se autorizado, 150% de escala. Conferir barra de título própria, arrastar, fechar, redimensionar, foco e que Win+D fecha o painel em vez de deixá-lo minimizado.
- Matar e reabrir o processo: instância única, faixa sem duplicatas, segunda instância abre o painel.
- Reinício do Explorer: pedir autorização antes de testar nesta máquina, pois interrompe a área de trabalho por alguns segundos. Se não for autorizado, fica como pendência declarada.
- Auxiliar de CPU: instalar com UAC, conferir leitura contra o valor de outro monitor, remover e confirmar que serviço, arquivos e memória compartilhada sumiram. Enquanto o UAC não for aprovado, o teste usa memória sintética e o item fica marcado como pendente.
- Desempenho: medir em release o processo principal em repouso (memória e CPU em 60 s), o painel aberto (memória, CPU ocioso em 20 s e taxa de atualização real), o tempo de abertura em 5 tentativas (p95) e o tempo até o `monitor-de-barra-ui.exe` sumir depois de fechar. Metas na seção 9. Confirmar que não há `monitor-de-barra-ui.exe` nem `msedgewebview2` em repouso.
- Sem rede: validar por testes com cliente falso e, se o usuário permitir, desligando a rede por alguns segundos.
- Acessibilidade: navegação só de teclado, foco visível, campo de busca com acentos e colagem, e leitura com o Narrador em um fluxo de cada aba.

### Limites de validação

- Não há máquina Windows 10 disponível. O código terá fallback e caminho para Windows 10, mas a confirmação real depende de teste em VM ou máquina física.
- Barra vertical, monitores secundários e Windows 11 com taskbar em cima não existem nesta máquina; a lógica será testada com snapshots sintéticos e a barra em cima fica para validação manual se houver como mudar a posição.
- Teclas de acessibilidade com leitor de tela exigem verificação manual com o Narrador.
- Não vamos reiniciar o Explorer nem instalar driver sem autorização explícita.

## 9. Metas não funcionais

| Requisito | Meta mensurável |
|---|---|
| Memória em segundo plano | processo principal (núcleo, bandeja e faixa) com até 10 MB privados (alvo 8 MB) e 35 MB de working set (alvo 32 MB) em repouso; nenhum `monitor-de-barra-ui.exe` após 3 s de fechar o painel |
| Painel de configurações | processo da UI com até 80 MB privados (alvo 75 MB) e 60 MB de working set, abertura em até 600 ms no p95 e saída em até 3 s depois de fechar |
| CPU em repouso | processo principal com até 0,8% de um núcleo em média (alvo 0,6%; ≈0,05% do total em 16 threads), mantida a UIA a cada 2 s; sem redesenho quando nada muda |
| CPU com painel aberto e ocioso | até 2% de um núcleo em 60 Hz; medir na taxa de atualização real; com o painel fechado, zero |
| CPU ao ler sensores | um ciclo curto a cada 5 s; UIA a cada 2 s; sem laço ocupado |
| Inicialização | processo principal pronto e faixa visível em até 1 s depois de entrar na sessão; nenhuma janela no boot; painel só sob demanda |
| Rede | clima a cada 30 min por padrão (48 chamadas/dia); localização por IP a cada 24 h; “Atualizar agora” do clima no máximo a cada 5 min; sensores são locais e não contam para esse limite |
| Privacidade | sem telemetria, sem histórico, sem registro de IP ou coordenadas exatas em log; IP só é consultado após escolha explícita |
| Robustez | recupera faixa e ícone após reinício do Explorer; não mostra valor inventado; UIA travada não congela a UI |
| Configuração | sobrevive a reinício, atualização e arquivo corrompido |
| Licenças | avisos de terceiros no app e no pacote |

## 10. Riscos e mitigações

| Risco | Probabilidade | Impacto | Mitigação |
|---|---|---|---|
| Deadlock entre a janela filha e o Explorer | Média | Alto | Thread da barra mínima e sem bloqueios; UIA em worker; nada de `SendMessage` ao Explorer; timeout de snapshot; fallback em 3 s; teste de estresse |
| Layout do Explorer muda e a faixa some ou cobre botões | Média | Alto | Snapshot UIA tolerante, verificação a cada segundo, posição conservadora, fallback para bandeja em 3 s |
| UIA falha, demora ou muda de árvore no Windows 11 | Média | Alto | Worker isolado, snapshot com horário, timeout, nunca herdar geometria de `ReBarWindow32` no Win11; fallback |
| Sem vão na barra (muitos apps, tela pequena, Windows 10 alinhado à esquerda) | Alta em alguns PCs | Médio | Modo compacto e fallback; nunca cobrir botões |
| GPUI 0.3.0 agenda quadros a cada vsync com a janela visível e pode custar 1–2% de um núcleo ocioso | Alta | Médio | Painel em processo separado e fechado quando não está em uso; medir na Tarefa 2 com a taxa real; se passar de 2% em 60 Hz, parar e decidir painel Win32 nativo; não aplicar fork do GPUI sem aprovação |
| GPUI é pré-1.0 e quebra API entre versões menores | Alta | Médio | Fixar `=0.3.0` em `gpui` e `gpui_platform`; todo uso de GPUI isolado em `crates/ui`; atualizar em tarefa própria com capturas e testes; proibir `gpui-pre`, `gpui-component` e forks não oficiais |
| Criar e destruir `Application` no mesmo processo vaza recursos no Windows (issue #515) | Média | Alto | Um `Application` por processo do painel; fechar a última janela encerra o processo; job object `KILL_ON_JOB_CLOSE`; nunca reciclar o processo da UI |
| Painel fica órfão ou trava ao fechar | Baixa | Médio | Job object, `Shutdown` gracioso, timeout de 1 s e encerramento do job; o principal detecta desconexão do pipe e pode abrir outro processo; testar 20 ciclos e matar o principal com o painel aberto |
| Direct3D 11 indisponível ou driver instável derruba o painel | Baixa | Médio | Requisito documentado; principal detecta saída precoce do filho e mostra `MessageBoxW` explicando; faixa e bandeja continuam funcionando; medir no Windows 10/VM quando houver |
| Build release do GPUI falha sem `fxc.exe` | Média no primeiro build | Médio | `scripts/build.ps1` verifica o Windows SDK/fxc e documenta `GPUI_FXC_PATH`; CI local valida release |
| Named pipe do painel é atacado ou recebe lixo | Baixa | Alto | Nome com SID do usuário, SDDL só `SYSTEM` + usuário atual, `PIPE_REJECT_REMOTE_CLIENTS`, uma conexão, PID e versão conferidos, quadro máximo de 1 MiB, JSON tipado, comandos revalidados no coordenador; a UI não acessa registro, disco nem rede diretamente |
| Controles próprios do GPUI quebram teclado ou leitor de tela | Média | Médio | Papéis AccessKit, `.tab_stop(true)`, foco visível, ativação por Enter/Espaço, IDs estáveis, teste com Narrador; campo de busca sobre `EntityInputHandler` com IME e colagem |
| Instalar driver e serviço exige administrador e pode assustar | Alta | Alto | Ação explícita, explicação curta, UAC único, remoção fácil; app funciona sem para GPU e clima |
| UAC indisponível durante o desenvolvimento | Alta | Médio | Testar IPC com memória sintética; teste real só com autorização; declarar pendência |
| Driver ou módulo não cobre certa CPU, ou Intel GPU não reporta | Média | Médio | Estado “não suportado” e `—`; registrar modelos testados; backend LHM opcional fica como caminho futuro, sem entrar no núcleo |
| D3DKMT não informa temperatura com GPU em repouso ou placa Intel | Média | Médio | NVML como reserva em NVIDIA; estado indisponível claro; não inventar valor |
| Auxiliar nativo ter bug em CPU Intel não testada | Média | Médio | Fórmula MSR pública, teste unitário da conversão, `--once` para diagnóstico; marcar Intel como “implementado, não validado nesta máquina” até relato em hardware real |
| APIs de clima ou localização mudam de limite ou saem do ar | Média | Médio | Adaptador isolado, timeout de 8 s, cache normalizado, backoff com jitter e circuito aberto, localização manual, atribuição do provedor ativo |
| Open-Meteo grátis ser usado em app comercial | Baixa | Médio | Licença registrada no README e em Sobre; troca para plano pago ou MET Norway antes de distribuir comercialmente |
| Muitas requisições por configuração errada | Baixa | Médio | Limites mínimos: 2 s para sensores, 15 min para clima, 24 h para localização por IP; “Atualizar agora” do clima no máximo a cada 5 min; pedidos repetidos de sensor são coalescidos |
| Visual “quase Fluent” ou técnico demais | Média | Médio | Tokens Fluent, três abas, sem gráficos nem jargão; revisão visual com capturas e texto curto |
| Leitor de tela não entender a interface | Baixa | Médio | Papéis e nomes AccessKit, foco visível, anúncios só em mudança de estado; teste com Narrador |
| Antivírus ou SmartScreen reclamarem de executável sem assinatura e serviço SYSTEM | Média | Médio | Setup transparente, sem persistência oculta, remoção limpa; assinatura de código antes de distribuir |
| Conflito com BatteryHub ou outros widgets | Baixa | Baixo | Tratar janelas filhas desconhecidas como ocupadas no worker UIA; testar com o BatteryHub instalado |
| Windows 10 divergir do 11 | Média | Médio | Fallback para bandeja; teste em VM antes de declarar suporte fechado |
| Vazamento de memória no redesenho, no painel ou no processo filho | Baixa | Médio | Sem alocação por quadro na faixa; um processo novo por abertura do painel; job object; medir 60 s em repouso e 20 ciclos de abrir/fechar |

## 11. Decisões para aprovação

1. **Barra:** janela em camadas filha de `Shell_TrayWnd`, com worker UIA separado; fallback automático em 3 s para ícones numéricos na bandeja, com opção de ícone único.
2. **Interface (aprovada em 27/12/2026 — arquitetura A):** núcleo, bandeja e faixa em Win32/Direct2D; painel de configurações em `monitor-de-barra-ui.exe` com GPUI 0.3.0 oficial (`gpui` + `gpui_platform` exatos), iniciado sob demanda e encerrado ao fechar a última janela; comunicação por named pipe do usuário atual; job object contra órfãos. Sem Tauri, WebView2, HTML, CSS ou JavaScript. Metas finais (revisadas após medições de 28/12/2026): processo principal ≤10 MB privados (alvo 8 MB), ≤35 MB working set (alvo 32 MB) e ≤0,8% de um núcleo em repouso com UIA a cada 2 s; painel ≤80 MB privados (alvo 75 MB) e ≤60 MB working set; abertura ≤600 ms p95; painel ocioso ≤2% de um núcleo em 60 Hz; nenhum `monitor-de-barra-ui.exe` após 3 s de fechar. Medido: núcleo 8,07–8,46 MB privados / 31,4–33,0 MB WS / 0,54–0,77% de um núcleo com D2D software e UIA em cache; painel 75,4–76,0 MB privados / 57,2–59,0 MB WS / 330 ms p95 / 0,20–0,51% a 60 Hz. Se uma mudança futura furar esses orçamentos, decidir com o usuário entre painel Win32 nativo, probe em processo separado, renderizador GDI ou cadência UIA maior; sem fork do GPUI.
3. **CPU:** auxiliar nativo opcional como serviço do Windows, com módulos PawnIO para AMD Zen e Intel, instalado com PawnIO via winget em um único UAC. A autorização para usar UAC nesta máquina será pedida explicitamente antes da Tarefa 13; até lá, os testes usam memória sintética.
4. **GPU:** D3DKMT como fonte principal, NVML sob demanda só como reserva NVIDIA. Sem LHM na v1; Intel GPU e CPUs fora dos módulos ficam como “não suportado”.
5. **Clima:** Open-Meteo mais localização por IP em cadeia (`ipwho.is` → `ipdata.free` → `freeipapi.com`) e busca manual, sem chave, com consentimento explícito na primeira execução. Uso pessoal não comercial; se virar comercial, trocar a fonte ou pagar o plano.
6. **Projeto:** criar o repositório em `C:\Users\Alvaro\Apps\monitor-de-barra`, com nome de trabalho “Monitor de Barra”.
7. **Windows 10:** entregar com fallback e caminho de código, mas declarar suporte confirmado só depois de teste em Windows 10 real ou VM. A faixa só aparece se houver vão natural; não vamos redimensionar `ReBarWindow32` do Explorer na v1.

Com a arquitetura A aprovada, o próximo passo é revisar o plano atualizado em `docs/superpowers/plans/2026-12-27-monitor-de-barra.md` e só então executar as tarefas pequenas, com testes e commits. A Tarefa 2 é um portão: mede o GPUI em release antes de qualquer trabalho de clima, sensores ou painel completo.
