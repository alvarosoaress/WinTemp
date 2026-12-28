# Monitor de Barra

Aplicativo portátil para Windows que mostra a temperatura da GPU, a temperatura da CPU
(opcional) e o clima atual em uma faixa discreta na barra de tarefas. Quando não há espaço
na barra, os dados viram ícones numéricos na bandeja. As configurações ficam em um painel
próprio, aberto sob demanda, em um processo separado que fecha ao sair da janela.

Os screenshots abaixo são capturas reais do app em modo de dados de demonstração
(`MONITOR_DE_BARRA_FAKE=1`, valores fixos de 45 °C, 52 °C e 28 °C). O painel também foi
exercitado com dados reais (GPU por D3DKMT e clima da Open-Meteo); a captura da faixa é um
recorte real da barra de tarefas desta máquina (Windows 11 build 26300, 2560×1440).

| Faixa na barra (recorte real) | Painel, tema claro |
|---|---|
| ![Faixa na barra de tarefas](docs/screenshots/strip.png) | ![Painel na aba Painel, tema claro](docs/screenshots/panel-light.png) |

| Painel, tema escuro | Aba Clima |
|---|---|
| ![Painel na aba Painel, tema escuro](docs/screenshots/panel-dark.png) | ![Aba Clima com localização manual e clima atual](docs/screenshots/climate.png) |

![Aba Sistema com aparência, início com o Windows, temperatura da CPU e posição dos indicadores](docs/screenshots/system.png)

## O que faz

- **Faixa na barra:** mostra GPU, CPU e clima na ordem escolhida, com ícones vetoriais
  próprios (placa, ventoinha, termômetro, circuito, ícone do clima ou nenhum), separadores
  e cores de atenção a partir de 80 °C e de perigo a partir de 90 °C. Sem leitura, aparece
  `—` e o motivo na dica; nunca um valor inventado ou `0 °C`.
- **Posição na barra:** escolha o monitor em **Sistema → Posição dos indicadores →
  Monitor** (“Principal” ou qualquer monitor detectado). Segure o botão esquerdo na faixa e
  arraste para a esquerda ou direita; solte para salvar a distância em DIP, por monitor.
  Clique direito → “Redefinir posição” encosta a faixa de volta na bandeja. Se o monitor
  escolhido sumir ou não tiver barra de tarefas, a faixa vai para o monitor principal e
  volta quando ele reaparecer; a escolha salva é mantida.
- **Fallback para a bandeja:** sem vão por 3 s, a faixa some e entram ícones numéricos
  (um por indicador visível) ou um ícone único com o valor mais quente. A volta automática,
  quando o vão reaparece, exige 3 snapshots válidos do mesmo modo cobrindo pelo menos 10 s.
  O modo “Ícones da bandeja” fica na bandeja até você trocar; ao escolher “Na barra de
  tarefas”, a faixa volta na hora no monitor escolhido se houver vão.
- **Idioma:** inglês por padrão, com opção de português do Brasil em **Sistema →
  Aparência → Idioma**. A escolha vale para o painel, a faixa, a bandeja, os menus de
  contexto, as dicas e o clima, e fica salva em `config.json`.
- **Painel de configurações:** três abas (Painel, Clima, Sistema) para ordem e
  visibilidade dos indicadores, intervalos de sensores (2, 5 ou 10 s) e clima (15, 30 ou
  60 min), “Atualizar agora”, tema Claro/Escuro/Sistema, ícones da GPU/CPU/clima (incluindo
  nenhum ícone), “Iniciar com o Windows”, posição dos indicadores (barra/bandeja e
  monitor), estilo do fallback, localização manual ou por IP e o auxiliar de CPU.
- **Clima sem chave de API:** dados atuais da Open-Meteo; busca de cidades por nome; a
  localização por IP só é usada depois de você escolher “Detectar por IP” e confirmar
  “Detectar”. Com localização não definida, o app não consulta nenhum provedor de IP.
- **Bandeja e instância única:** uma instância principal por sessão; abrir o app de novo
  traz o painel para a frente. Clique esquerdo no ícone principal abre o painel; o menu de
  contexto tem “Abrir configurações”, “GPU”, “CPU”, “Clima”, “Atualizar agora” e “Sair”.
- **Sem telemetria:** sem conta, sem analytics e sem histórico. Detalhes em
  [docs/PRIVACY.md](docs/PRIVACY.md).

## Requisitos

- Windows 11 x64 (alvo: 24H2, 25H2 e 26H2; validado nesta máquina com Windows 11 Pro build
  26300, 26H2) com driver de vídeo compatível com Direct3D 11 para o painel. A faixa e os
  ícones da bandeja usam Direct2D em modo software (WARP) no processo principal, sem
  carregar o driver D3D11 da GPU.
- Windows 10 22H2 x64 tem caminho de fallback no código, mas não foi validado; a faixa na
  barra não é prometida nessa versão.
- Não usa WebView2, .NET, Electron, HTML, CSS, JavaScript ou npm. Não há instalador: o
  pacote é um zip portátil.
- O uso normal não pede administrador. O auxiliar de CPU é o único componente opcional
  que instala driver/serviço e exige UAC.

## Como usar o zip

1. Extraia `monitor-de-barra-v0.1.0-win-x64.zip` para uma pasta sua. O conteúdo é:

   ```text
   monitor-de-barra.exe       processo principal (Win32 nativo, sem GPUI)
   monitor-de-barra-ui.exe    painel de configurações (GPUI 0.3.0, aberto sob demanda)
   monitor-cputemp.exe        auxiliar opcional de temperatura da CPU (serviço PawnIO)
   pawnio\                    módulos AMDFamily17.bin, IntelMSR.bin, COPYING e NOTICE.md
   licenses\                  textos completos das licenças de terceiros e INDEX.md (291 crates)
   README.md, LICENSE, THIRD-PARTY-NOTICES.md
   docs\UNINSTALL.md, docs\PRIVACY.md, docs\ARCHITECTURE.md, docs\TESTING.md, docs\PERF.md
   docs\screenshots\... (5 capturas)
   ```

2. Mantenha os três executáveis e a pasta `pawnio\` juntos na mesma pasta. O
   `monitor-de-barra-ui.exe` é encontrado ao lado do executável principal; o auxiliar
   procura `pawnio\` ao lado dele. Não abra o painel diretamente: ele só conecta ao
   processo principal e, sem ele, mostra “Abra o Monitor de Barra pela bandeja” e sai.
3. Execute `monitor-de-barra.exe`. Sem argumentos, ele inicia em segundo plano e abre o
   painel. `--hidden` e `--autostart` iniciam sem painel; `--autostart` é o valor gravado
   no registro do Windows.
4. Os executáveis não têm assinatura digital de código nesta versão; o SmartScreen pode
   exibir um aviso na primeira execução.

## Primeira execução

- Na primeira vez, o painel abre na aba **Clima** porque ainda não há localização. Para
  usar a localização aproximada por IP, escolha “Detectar por IP”, leia o aviso e clique
  em “Detectar”; isso autoriza a consulta a `ipwho.is`, com fallback para `ipdata.free` e
  `freeipapi.com`. Para localização manual, escolha “Escolher cidade” e digite pelo menos
  3 caracteres do nome (por exemplo, “São Paulo”). Depois que uma localização está
  definida, as próximas aberturas começam na aba **Painel** (ou na aba passada em
  `--tab painel|clima|sistema`).
- O clima é atualizado a cada 30 min por padrão. “Atualizar agora” e F5 atualizam GPU e
  CPU na hora e tentam o clima, respeitando um descanso de 5 min para o clima; durante o
  descanso, o botão continua habilitado, mostra o tempo restante como texto secundário
  (“Clima em descanso · 4:59”) e o clique atualiza os sensores e informa “Sensores
  atualizados; clima em descanso”.
- O painel não tem botão de minimizar. Fechar a janela (botão Fechar ou Esc) encerra o
  `monitor-de-barra-ui.exe`; clicar fora não o fecha. Se o shell forçar minimização
  (Win+D, por exemplo), o painel trata como fechar e encerra o processo. A janela não pode
  ser redimensionada abaixo de 520×560 DIP; ela abre em 600×680 DIP.
- Teclado: Tab/Shift+Tab percorrem os controles, setas trocam abas e opções, Enter/Espaço
  ativam, Ctrl+1/2/3 trocam de aba, F5 atualiza e Esc fecha.
- A faixa é uma janela filha da barra de tarefas. Clique nos segmentos para abrir a aba
  correspondente (GPU/CPU → Painel, clima → Clima); segurar e arrastar a faixa a move ao
  longo da barra (soltar salva a distância por monitor); clique direito abre o menu nativo,
  com “Redefinir posição”; passar o mouse mostra a dica com a leitura completa.
- Em **Sistema → Posição dos indicadores → Monitor**, escolha “Principal” ou um monitor
  detectado. Se o monitor escolhido não estiver conectado ou não tiver barra de tarefas, o
  painel avisa e a faixa usa o monitor principal, mantendo a escolha salva para quando ele
  voltar.

## Auxiliar de CPU e PawnIO (opcional)

GPU e clima funcionam sem o auxiliar; sem ele, a CPU aparece como `—` e o painel explica
que o auxiliar não está instalado.

- **Ativar:** na aba **Sistema**, clique em “Ativar leitura da CPU”. O app pede UAC e
  executa `monitor-de-barra.exe --cpu-setup`. Se o PawnIO ainda não existir, o `winget`
  instala o pacote oficial `namazso.PawnIO`; o auxiliar e os módulos são copiados para
  `%ProgramFiles%\Monitor de Barra\cpu-helper` e o serviço `MonitorDeBarraCpu`
  (início automático, conta `LocalSystem`) passa a publicar a temperatura a cada 3 s. Se
  o `winget` não puder ser usado ou o PawnIO não aparecer, a ativação falha com código 2
  e nada é declarado como instalado.
- **Remover:** em **Sistema**, “Remover auxiliar” pede UAC e executa
  `monitor-de-barra.exe --cpu-remove`; o serviço e a pasta do auxiliar são removidos, mas
  o driver PawnIO permanece instalado. Para removê-lo também, use
  `winget uninstall --id namazso.PawnIO --exact` se nenhum outro programa depender dele.
- O PawnIO é um driver de kernel de terceiros (LGPL-2.1-or-later nos módulos; os módulos
  redistribuídos estão em `pawnio\` com `COPYING` e `NOTICE.md`). O app não baixa
  executáveis de terceiros; só chama o `winget` oficial.
- Passo a passo manual, códigos de saída e diagnóstico: [docs/UNINSTALL.md](docs/UNINSTALL.md).

> A instalação e a remoção reais com UAC, `winget`, SCM e leitura da CPU em ±2 °C ainda
> não foram executadas nesta máquina; os fluxos estão cobertos por testes com fakes e
> listados como pendência em [docs/TESTING.md](docs/TESTING.md).

## Privacidade

Sem telemetria ou analytics. O app grava configuração, cache do clima e, só se você usar
a CLI `--cpu-setup`/`--cpu-remove` (com ou sem elevação), `setup.log`, tudo em
`%LOCALAPPDATA%\MonitorDeBarra`. A localização por IP
só é consultada após consentimento explícito e as coordenadas de IP são arredondadas para
2 casas decimais antes de serem guardadas; o IP não é registrado em log. O painel não lê
disco, registro nem rede: fala com o coordenador por um named pipe restrito ao usuário
atual. Lista completa de chamadas de rede e de como limpar cada dado em
[docs/PRIVACY.md](docs/PRIVACY.md).

## Limitações conhecidas

- **GPU Intel não é suportada.** A leitura usa D3DKMT (funciona em NVIDIA e AMD quando o
  driver publica a temperatura) e NVML apenas como reserva em NVIDIA. Placas Intel
  mostram `—`.
- **CPUs fora dos módulos PawnIO mostram `—`.** Os módulos incluídos cobrem AMD Zen
  (`AMDFamily17.bin`) e Intel (`IntelMSR.bin`); a leitura em CPU Intel está implementada
  por fórmulas públicas, mas não foi validada em hardware nesta máquina.
- **Windows 10 22H2 não confirmado.** Existe caminho de fallback, sem promessa de faixa e
  sem validação em VM ou PC real.
- **Barra vertical, Start11 e ARM64 ficam fora da v1.** A faixa é posicionada em uma das
  barras de tarefas horizontais (inferior ou superior) do monitor escolhido no painel; em
  barras verticais ou orientação não suportada, o app cai para os ícones da bandeja. Não
  há build ARM64.
- **Identidade do monitor por `\\.\DISPLAYn`.** O Windows pode reatribuir esse nome ao
  trocar cabos ou portas, drivers ou a topologia de telas; o monitor escolhido e as
  posições salvas por dispositivo podem então apontar para outro painel. Nesse caso,
  selecione o monitor de novo em **Sistema → Posição dos indicadores → Monitor**. O
  design aprovado usa o nome do dispositivo de exibição, sem identificador estável de
  hardware.
- **Validação manual pendente:** instalação/remoção real do auxiliar com UAC, reinício do
  Explorer, suspensão/retomada ao vivo, DPI 150%, dois monitores com DPI diferente e barra
  secundária ao vivo, taxa de atualização diferente de 180 Hz, tema claro real da barra,
  Alto Contraste ao vivo e Narrador com áudio. Veja a matriz em
  [docs/TESTING.md](docs/TESTING.md).
- **GPUI fixado em `=0.3.0`.** O painel usa os crates oficiais `gpui` e `gpui_platform`
  0.3.0 (pré-1.0), sem forks. O processo do painel só existe enquanto a janela está aberta.
- **Consumo (orçamentos finais confirmados pelo usuário em 28/12/2026):** depois
  de trocar a faixa e a bandeja para Direct2D em modo software (WARP) e usar leitura UIA em
  cache, o processo principal mediu 8,07–8,46 MB privados (teto 10 MB, alvo 8 MB),
  31,4–33,0 MB de working set (teto 35 MB, alvo 32 MB) e 0,54–0,77% de um núcleo em repouso
  (teto 0,8%, alvo 0,6%, mantida a UIA a cada 2 s; cerca de 0,05% do total em 16 threads). O
  painel mediu 75,4–76,0 MB privados (teto 80 MB, alvo 75 MB) e 57,2–59,0 MB de working set
  (teto 60 MB). Os tetos iniciais (8 MB/25 MB/0,1% no núcleo; 60–70 MB no painel) foram
  revistos após medições reais — o piso do GPUI 0.3.0 oficial + D3D11 é 63,6–69,9 MB e a
  UIA de 2 s no mesmo processo custa ~0,47% de um núcleo. Números, causas e opções para
  quem quiser limites mais apertados (painel Win32 nativo, probe em processo separado,
  renderizador GDI ou cadência UIA maior) estão em [docs/PERF.md](docs/PERF.md).
- **Binários sem assinatura** nesta versão e **clima da Open-Meteo** no plano gratuito é
  destinado a uso não comercial.
- **Reinstalar sobre uma instalação existente** é só substituir os arquivos com o app
  fechado; não há instalador nem migração testada de pasta.

## Compilar do código-fonte

Requisitos de build:

- Rust 1.101.0 (fixado em `rust-toolchain.toml`, com `rustfmt` e `clippy`; `rust-version =
  "1.101"` no `Cargo.toml`; o GPUI 0.3.0 usa recursos estáveis que não compilam em
  toolchains anteriores) e toolchain MSVC x64.
- Windows SDK 10 com `fxc.exe` (compilador de shaders do Direct3D). O build release do
  GPUI exige `fxc.exe`. Se ele não estiver no `PATH`, defina `GPUI_FXC_PATH` com o
  caminho completo, por exemplo:

  ```powershell
  $env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
  ```

Scripts na raiz do repositório:

```powershell
# Confere fxc.exe (PATH, GPUI_FXC_PATH ou Windows Kits 10), roda fmt, clippy,
# testes do workspace e compila em release; para no primeiro erro.
powershell -ExecutionPolicy Bypass -File scripts/build.ps1

# Monta dist\stage e gera dist\monitor-de-barra-v0.1.0-win-x64.zip, conferindo
# os arquivos obrigatorios e listando o conteudo do zip.
powershell -ExecutionPolicy Bypass -File scripts/package.ps1

# Smoke seguro em modo fake e pasta temporaria: faixa, abertura/fechamento do
# painel, job object ao matar o principal e saida graciosa. Nunca usa UAC.
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1

# Desempenho em release (-Fake opcional; -ConfigDir isola a configuracao).
powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5 -ConfigDir "$env:TEMP\mdb-perf"
```

Para o modo de demonstração com dados falsos, defina `MONITOR_DE_BARRA_FAKE=1` e
`MONITOR_DE_BARRA_CONFIG_DIR` apontando para uma pasta temporária; nesse modo não há rede
nem alteração do registro real. Documentação técnica: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/TESTING.md](docs/TESTING.md), [docs/PERF.md](docs/PERF.md),
[docs/PRIVACY.md](docs/PRIVACY.md), [docs/UNINSTALL.md](docs/UNINSTALL.md).

## Licença

Código próprio sob licença MIT (`LICENSE`). Componentes de terceiros e atribuições em
`THIRD-PARTY-NOTICES.md`: GPUI/gpui_platform 0.3.0 e o exemplo `input.rs` adaptado
(Apache-2.0), módulos PawnIO (LGPL-2.1-or-later, com `pawnio\COPYING` e `pawnio\NOTICE.md`),
crates Rust de suporte e dados da Open-Meteo (CC BY 4.0), GeoNames e ipdata.co.
