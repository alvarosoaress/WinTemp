# Monitor de Barra

Aplicativo portátil para Windows que mostra a temperatura da GPU, a temperatura da CPU
(opcional) e o clima atual em uma faixa discreta na barra de tarefas. Quando não há espaço
na barra, os dados passam para ícones na bandeja.

As configurações ficam em um painel próprio, aberto sob demanda em um processo separado. A
interface inicia em inglês e pode ser trocada para português do Brasil nas configurações.

[Privacidade](docs/PRIVACY.md) · [Arquitetura](docs/ARCHITECTURE.md) ·
[Testes](docs/TESTING.md) · [Desinstalação](docs/UNINSTALL.md) ·
[Desempenho](docs/PERF.md)

## Capturas

As imagens abaixo são de uma build anterior, com a interface em português do Brasil. A
versão atual inicia em inglês e permite alternar o idioma.

| Faixa na barra de tarefas | Painel, tema claro |
|---|---|
| ![Faixa na barra de tarefas](docs/screenshots/strip.png) | ![Painel na aba Painel, tema claro](docs/screenshots/panel-light.png) |

| Painel, tema escuro | Aba Clima |
|---|---|
| ![Painel na aba Painel, tema escuro](docs/screenshots/panel-dark.png) | ![Aba Clima com localização manual e clima atual](docs/screenshots/climate.png) |

![Aba Sistema com aparência, início com o Windows, temperatura da CPU e posição dos indicadores](docs/screenshots/system.png)

## Recursos

### Faixa na barra de tarefas

- Mostra GPU, CPU e clima na ordem escolhida, com separadores entre os indicadores.
- Cada indicador pode ficar visível ou oculto.
- Ícones vetoriais próprios para GPU e CPU: placa, ventoinha, processador, circuito,
  termômetro ou nenhum ícone. O clima pode usar o ícone automático da condição atual ou
  nenhum ícone.
- A cor do texto muda conforme a temperatura: atenção a partir de 80 °C e perigo a partir
  de 90 °C.
- Sem leitura válida, aparece `—` e o motivo fica na dica do indicador. O app não inventa
  valores nem mostra `0 °C`.
- Quando o espaço fica curto, a faixa tenta o modo compacto, sem os rótulos `GPU` e `CPU`.
- Clique esquerdo em um segmento abre o painel na aba correspondente: GPU e CPU abrem
  **Painel**; clima abre **Clima**.
- Arraste a faixa com o botão esquerdo para mudar a posição. A distância fica salva em DIP
  para cada monitor.
- Clique direito abre o menu com **Abrir configurações**, **Atualizar agora**,
  **Redefinir posição** e **Sair**.
- Passar o mouse mostra uma dica com a leitura completa, incluindo horário de atualização e
  aviso quando o clima está desatualizado.

### Bandeja e fallback

- Sem espaço na barra por 3 segundos, a faixa some e entram os ícones de fallback.
- O fallback pode usar um ícone numérico por indicador visível ou um único ícone com o
  valor mais quente.
- A volta automática para a barra exige 3 leituras válidas do mesmo modo em pelo menos
  10 segundos.
- O modo **Ícones da bandeja** fica ativo até você escolher **Na barra de tarefas**. Ao
  voltar, a faixa reaparece na hora no monitor escolhido, se houver espaço.
- O ícone principal abre o painel com clique esquerdo. O menu de contexto traz **Abrir
  configurações**, **GPU**, **CPU**, **Clima**, **Atualizar agora** e **Sair**; os três
  indicadores funcionam como itens marcáveis.
- Existe apenas uma instância principal por sessão. Abrir o app de novo traz o painel para
  a frente.

### Painel de configurações

O painel tem três abas.

**Painel**

- Prévia da faixa na barra de tarefas.
- Lista de indicadores com valor atual, estado, botões para mudar a ordem e interruptor de
  visibilidade.
- Intervalo dos sensores: 2, 5 ou 10 segundos.
- Intervalo do clima: 15, 30 ou 60 minutos.
- Botão **Atualizar agora** e atalho `F5`.
- O clima tem um descanso de 5 minutos entre atualizações manuais. Durante o descanso, o
  botão continua habilitado, mostra a contagem regressiva ao lado e atualiza os sensores
  quando clicado.

**Clima**

- Cartão com condição atual, temperatura, localização, horário da última atualização e
  botão de nova tentativa quando não há dados.
- Localização por IP: só consulta provedores depois de escolher **Detectar por IP** e
  confirmar **Detectar**.
- Localização manual: busca de cidades por nome, com pelo menos 3 caracteres. Use as setas
  para escolher um resultado e `Enter` para confirmar.
- Opção para limpar a localização atual, com confirmação.
- Links de atribuição dos dados e serviços usados.

**Sistema**

- Tema da janela: Claro, Escuro ou Sistema.
- Idioma: English ou Português (Brasil).
- Ícones da GPU, da CPU e do clima, com prévia de cada opção.
- **Iniciar com o Windows**: grava a inicialização automática no registro do usuário.
- **Temperatura da CPU**: instala, remove ou tenta novamente o auxiliar opcional.
- **Posição dos indicadores**: escolha o monitor e o modo **Na barra de tarefas** ou
  **Ícones da bandeja**; escolha também o estilo do fallback.
- **Abrir logs**, botão **Privacidade** e links de atribuição.

### Idioma

- Inglês é o padrão, inclusive para configurações antigas sem o campo de idioma.
- Português do Brasil pode ser ativado em **Sistema → Aparência → Idioma**.
- A troca vale para o painel, a faixa, a bandeja, os menus de contexto, as dicas, o clima,
  a busca de cidades e as mensagens de erro. O app atualiza essas partes sem reiniciar.
- A escolha fica salva em `config.json` como `"language": "en"` ou `"language": "pt_br"`.
- A busca de cidades envia `language=en` ou `language=pt` à Open-Meteo.

### Posição na barra e monitores

- Em **Sistema → Posição dos indicadores → Monitor**, escolha **Principal** ou qualquer
  monitor detectado.
- Se o monitor escolhido for desconectado ou não tiver barra de tarefas, o painel avisa e a
  faixa usa o monitor principal. A escolha salva é mantida para quando o monitor voltar.
- Clique direito na faixa e escolha **Redefinir posição** para encostá-la de volta na
  bandeja.
- Em barras verticais ou orientações não suportadas, o app usa os ícones da bandeja.

### Clima e localização

- Usa a API pública da Open-Meteo, sem chave de API.
- A localização manual guarda nome, coordenadas, fuso e país da cidade escolhida.
- A localização por IP é opcional e passa por consentimento explícito. O app consulta
  `ipwho.is`, com fallback para `ipdata.free` e `freeipapi.com`.
- Com localização não definida, o app não consulta nenhum provedor de IP.
- O clima fica em cache local e usa backoff em falhas de rede. O IP não é gravado em log.

### Auxiliar de CPU e PawnIO (opcional)

GPU e clima funcionam sem o auxiliar. Sem ele, a CPU aparece como `—` e o painel explica
que o auxiliar não está instalado.

- **Ativar:** em **Sistema**, clique em **Ativar leitura da CPU**. O app pede UAC e executa
  `monitor-de-barra.exe --cpu-setup`.
- Se o PawnIO não existir, o `winget` instala o pacote oficial `namazso.PawnIO`. O auxiliar
  e os módulos são copiados para `%ProgramFiles%\Monitor de Barra\cpu-helper`.
- O serviço `MonitorDeBarraCpu` roda como `LocalSystem`, inicia com o Windows e publica a
  temperatura da CPU a cada 3 segundos.
- **Remover:** em **Sistema**, clique em **Remover auxiliar** e confirme. O app pede UAC e
  executa `monitor-de-barra.exe --cpu-remove`. O serviço e a pasta do auxiliar são
  removidos; o driver PawnIO permanece instalado.
- Para remover o PawnIO depois, use `winget uninstall --id namazso.PawnIO --exact` se nenhum
  outro programa depender dele.
- O PawnIO é um driver de kernel de terceiros. Os módulos redistribuídos ficam em
  `helper\pawnio\` com `COPYING` e `NOTICE.md`.
- Diagnóstico, códigos de saída e remoção manual: [docs/UNINSTALL.md](docs/UNINSTALL.md).

### Privacidade

- Sem conta, telemetria, analytics ou histórico.
- Configuração, cache do clima e logs ficam em `%LOCALAPPDATA%\MonitorDeBarra`.
- O painel não lê disco, registro nem rede. Ele conversa com o processo principal por um
  named pipe restrito ao usuário atual.
- A lista completa de chamadas de rede e de como apagar cada dado está em
  [docs/PRIVACY.md](docs/PRIVACY.md).

## Requisitos

- Windows 11 x64. Alvo: 24H2, 25H2 e 26H2; validado em Windows 11 Pro build 26300 (26H2).
- Driver de vídeo compatível com Direct3D 11 para o painel. A faixa e os ícones da bandeja
  usam Direct2D em modo software (WARP) no processo principal.
- Windows 10 22H2 x64 tem caminho de fallback no código, mas não foi validado; a faixa na
  barra não é garantida nessa versão.
- O pacote é um zip portátil. Não há instalador, WebView2, .NET, Electron, HTML, CSS,
  JavaScript ou npm.
- O uso normal não pede administrador. Só a instalação ou remoção do auxiliar de CPU pede
  UAC.

## Como usar

### 1. Obter o app

Baixe o zip da release ou gere o pacote localmente:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build.ps1
powershell -ExecutionPolicy Bypass -File scripts/package.ps1
```

O script de pacote cria `dist\monitor-de-barra-v0.1.0-win-x64.zip`. Conteúdo principal:

```text
monitor-de-barra.exe       processo principal (Win32 nativo)
monitor-de-barra-ui.exe    painel de configurações (GPUI, aberto sob demanda)
monitor-cputemp.exe        auxiliar opcional de temperatura da CPU
pawnio\                    módulos AMDFamily17.bin, IntelMSR.bin, COPYING e NOTICE.md
licenses\                  licenças de terceiros e INDEX.md
README.md, LICENSE, THIRD-PARTY-NOTICES.md
docs\                      documentação técnica, privacidade, testes e capturas
```

### 2. Extrair e executar

1. Extraia o zip para uma pasta sua.
2. Mantenha os três executáveis e a pasta `pawnio\` juntos na mesma pasta.
3. Execute `monitor-de-barra.exe`.

Sem argumentos, o app inicia em segundo plano e abre o painel. As flags disponíveis são:

```text
--hidden                 inicia sem abrir o painel
--autostart              inicia sem painel; usado pelo início com o Windows
--tab painel|clima|sistema  escolhe a aba inicial do painel
--cpu-setup              instala o auxiliar de CPU (uso interno, com UAC)
--cpu-remove             remove o auxiliar de CPU (uso interno, com UAC)
```

Não abra `monitor-de-barra-ui.exe` diretamente. Ele só conecta ao processo principal; sem
ele, mostra uma mensagem de aviso e sai.

Os executáveis não têm assinatura digital de código nesta versão. O SmartScreen pode
mostrar um aviso na primeira execução.

### 3. Primeira execução

- Na primeira vez, o painel abre na aba **Clima** porque ainda não há localização definida.
- Escolha **Detectar por IP** e confirme **Detectar**, ou escolha **Escolher cidade** e
  digite pelo menos 3 caracteres do nome.
- Depois que uma localização está definida, as próximas aberturas começam na aba **Painel**.
- O clima é atualizado a cada 30 minutos por padrão. **Atualizar agora** e `F5` atualizam
  GPU e CPU na hora e tentam o clima respeitando o descanso de 5 minutos.

### 4. Atalhos do painel

- `Tab` e `Shift+Tab`: percorrem os controles.
- Setas: trocam abas e opções segmentadas.
- `Enter` ou `Espaço`: ativam o controle focado.
- `Ctrl+1`, `Ctrl+2`, `Ctrl+3`: abrem as abas Painel, Clima e Sistema.
- `F5`: atualiza sensores e tenta atualizar o clima.
- `Esc` ou o botão Fechar: fecham o painel e encerram o processo da interface.

O painel não tem botão de minimizar. Clicar fora não fecha a janela. Se o shell forçar a
minimização, como em `Win+D`, o painel fecha. O tamanho inicial é 600×680 DIP e o mínimo é
520×560 DIP.

### 5. Trocar o idioma

1. Abra o painel.
2. Vá em **Sistema → Aparência → Idioma** (em inglês: **System → Appearance → Language**).
3. Escolha **Português (Brasil)** ou **English**.

A troca é salva e aplicada na hora.

### 6. Iniciar com o Windows

Ative **Iniciar com o Windows** em **Sistema**. O app grava a entrada do usuário no
registro e inicia com `--autostart`, sem abrir o painel.

### 7. Atualizar ou remover

- **Atualizar:** feche o app, substitua os arquivos pela versão nova e abra de novo. Não há
  instalador nem migração de pasta.
- **Remover o app:** feche o app, remova a pasta extraída e, se quiser apagar os dados,
  remova `%LOCALAPPDATA%\MonitorDeBarra`. Se o auxiliar de CPU estiver instalado, remova-o
  antes pelo painel ou siga [docs/UNINSTALL.md](docs/UNINSTALL.md).

## Compilar do código-fonte

Requisitos de build:

- Rust 1.101.0, fixado em `rust-toolchain.toml`, com `rustfmt` e `clippy`.
- Toolchain MSVC x64.
- Windows SDK 10 com `fxc.exe` para compilar o painel GPUI em release.

Se `fxc.exe` não estiver no `PATH`, defina o caminho:

```powershell
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
```

Scripts do repositório:

```powershell
# fmt, clippy, testes do workspace e build release; para no primeiro erro.
powershell -ExecutionPolicy Bypass -File scripts/build.ps1

# Monta dist\stage e gera dist\monitor-de-barra-v0.1.0-win-x64.zip.
powershell -ExecutionPolicy Bypass -File scripts/package.ps1

# Smoke seguro em modo fake e pasta temporária: faixa, painel, job object e saída.
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1

# Desempenho em release. -Fake é opcional; -ConfigDir isola a configuração.
powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 -Seconds 20 -OpenAttempts 5 -ConfigDir "$env:TEMP\mdb-perf"
```

### Modo de demonstração

Defina `MONITOR_DE_BARRA_FAKE=1` para usar dados falsos: GPU 45 °C, CPU 52 °C e clima
28 °C, sem rede. Use `MONITOR_DE_BARRA_CONFIG_DIR` para apontar para uma pasta temporária.
Nesse modo o app não altera o registro real.

```powershell
$env:MONITOR_DE_BARRA_FAKE = '1'
$env:MONITOR_DE_BARRA_CONFIG_DIR = "$env:TEMP\mdb-demo"
.\target\release\monitor-de-barra.exe
```

## Estrutura do repositório

```text
crates\core\       domínio, configuração, persistência, clima, sensores e protocolo do painel
crates\app\        processo principal Win32, bandeja, faixa, coordenador e worker do clima
crates\ui\         painel de configurações em GPUI e textos de interface
crates\cputemp\    auxiliar de temperatura da CPU e serviço PawnIO
docs\              arquitetura, privacidade, testes, desempenho, desinstalação e capturas
scripts\           build, empacotamento, smoke, medição de desempenho e utilitários
helper\pawnio\     módulos redistribuídos do PawnIO e avisos de licença
```

## Testes e validação

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1
```

O smoke usa o build release e uma pasta temporária. Ele verifica a faixa, a abertura e o
fechamento do painel, o job object ao encerrar o processo principal e a saída graciosa.

A matriz completa de testes, os itens cobertos por fakes e as validações manuais pendentes
estão em [docs/TESTING.md](docs/TESTING.md).

## Limitações conhecidas

- **GPU Intel não é suportada.** A leitura usa D3DKMT para NVIDIA e AMD quando o driver
  publica a temperatura, com NVML como reserva em NVIDIA. Placas Intel mostram `—`.
- **CPUs fora dos módulos PawnIO mostram `—`.** Os módulos incluídos cobrem AMD Zen
  (`AMDFamily17.bin`) e Intel (`IntelMSR.bin`). A leitura em CPU Intel está implementada,
  mas não foi validada em hardware nesta máquina.
- **Windows 10 22H2 não foi confirmado.** Existe fallback no código, sem promessa de faixa
  e sem validação em VM ou PC real.
- **Barra vertical, Start11 e ARM64 ficam fora desta versão.** Em barras verticais ou
  orientações não suportadas, o app usa os ícones da bandeja. Não há build ARM64.
- **Identidade do monitor por `\\.\DISPLAYn`.** Cabos, portas, drivers ou mudanças de
  topologia podem fazer o Windows reatribuir esse nome. Se o monitor ou as posições salvas
  apontarem para outro painel, selecione o monitor de novo em **Sistema → Posição dos
  indicadores → Monitor**.
- **Validação manual pendente:** instalação e remoção reais do auxiliar com UAC e `winget`,
  reinício do Explorer, suspensão e retomada ao vivo, DPI 150%, dois monitores com DPI
  diferente, barra secundária ao vivo, taxa de atualização diferente de 180 Hz, tema claro
  real da barra, Alto Contraste ao vivo e Narrador com áudio.
- **GPUI fixado em `=0.3.0`.** O painel usa os crates oficiais `gpui` e `gpui_platform`
  0.3.0, sem forks. O processo do painel existe apenas enquanto a janela está aberta.
- **Consumo:** o processo principal foi medido em 8,07–8,46 MB privados, 31,4–33,0 MB de
  working set e 0,54–0,77% de um núcleo em repouso. O painel foi medido em 75,4–76,0 MB
  privados e 57,2–59,0 MB de working set. Números, causas e opções estão em
  [docs/PERF.md](docs/PERF.md).
- **Binários sem assinatura** nesta versão.
- **Open-Meteo:** o plano gratuito é destinado a uso não comercial.
- **Sem instalador.** Reinstalar sobre uma versão existente é substituir os arquivos com o
  app fechado.

## Problemas comuns

- **CPU aparece como `—`:** o auxiliar de CPU não está instalado ou o processador não é
  suportado. Abra **Sistema → Temperatura da CPU** para ver o motivo e instalar.
- **GPU aparece como `—`:** o driver não publicou a temperatura ou a placa é Intel, que não
  é suportada.
- **Clima não aparece:** defina uma localização na aba **Clima**. Se já houver localização,
  verifique a conexão e use **Atualizar agora**.
- **Faixa sumiu:** o app pode ter entrado em fallback para a bandeja. Clique no ícone da
  bandeja ou escolha **Na barra de tarefas** em **Sistema → Posição dos indicadores**.
- **Painel não abre:** verifique se o processo principal `monitor-de-barra.exe` está
  rodando. O painel não funciona sozinho.
- **SmartScreen:** os binários não são assinados. Confirme que baixou o zip da origem
  correta antes de executar.

## Licença

Código próprio sob licença MIT (`LICENSE`).

Componentes de terceiros e atribuições em `THIRD-PARTY-NOTICES.md`: GPUI e gpui_platform
0.3.0 e o exemplo `input.rs` adaptado (Apache-2.0), módulos PawnIO
(LGPL-2.1-or-later, com `pawnio\COPYING` e `pawnio\NOTICE.md`), crates Rust de suporte e
dados da Open-Meteo (CC BY 4.0), GeoNames e ipdata.co.
