# Privacidade

O Monitor de Barra não tem telemetria, analytics, conta de usuário nem histórico de
localização. As leituras de GPU e CPU ficam na memória e não saem do computador. O app só
faz rede para o clima, a localização por IP escolhida por você e a busca de cidades, nos
domínios listados abaixo. Fora disso, só há duas ações iniciadas por você: clicar em um
link da allowlist (abre o navegador padrão) e ativar o auxiliar de CPU (executa o `winget`,
que consulta as fontes configuradas nele).

## Dados locais

Pasta padrão: `%LOCALAPPDATA%\MonitorDeBarra` (a variável `MONITOR_DE_BARRA_CONFIG_DIR`
pode apontar para outra pasta).

| Arquivo | Conteúdo | Observações |
|---|---|---|
| `config.json` (+ `.bak` e `.tmp` temporários) | Indicadores visíveis e ordem, intervalos (2/5/10 s; 15/30/60 min), tema, posição (barra ou bandeja), monitor escolhido (`primary` ou `specific` com o nome do dispositivo, ex. `\\.\DISPLAY2`), distâncias por monitor em DIP, estilo do fallback, `with_windows` e o ajuste de localização (`unset`, `ip` ou `manual`) | No modo manual guarda nome, estado, país, latitude, longitude, fuso e origem do lugar. Escrita atômica e versionada. |
| `config.corrompido-<timestamp>.json` | Cópia do `config.json` que não pôde ser lido | Criada só quando há corrupção; o original nunca é apagado sem cópia. |
| `weather-cache.json` (+ `weather-cache.json.tmp` transitório) | Último lugar resolvido, clima atual (temperatura, código do tempo, dia/noite, horário de observação, fuso, provedor) e os horários `located_at_unix`/`fetched_at_unix` | Cache local; não há histórico de previsões. O `.tmp` existe só durante a escrita atômica e é renomeado por cima do cache. |
| `logs\setup.log` | Apenas o que a CLI `--cpu-setup`/`--cpu-remove` registra: horário Unix, modo, etapa, categoria de erro e código de saída | Escrito também quando a CLI roda sem elevação e falha (ex.: `error=not_admin`, código 6). Sem IP, coordenadas, caminhos pessoais ou mensagens do sistema. O app normal não grava arquivo de log. |

A escolha de monitor e as distâncias da faixa por monitor ficam só no `config.json` local
e não saem do computador.

O processo `monitor-de-barra.exe` também emite mensagens curtas de diagnóstico via
`OutputDebugStringW` (depurador do Windows). Elas não são gravadas em arquivo pelo app e
não incluem IP, URLs com coordenadas nem corpos de resposta.

**Localização por IP:** as coordenadas devolvidas pelos provedores de IP são arredondadas
para 2 casas decimais (cerca de 1,1 km) antes de serem guardadas na configuração ou no
cache. O endereço IP não é gravado em lugar nenhum. A localização manual vem da busca de
cidades e tem a precisão da cidade, não a sua posição exata.

**Registro do Windows:** o app só mexe em
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MonitorDeBarra` e em
`HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run\MonitorDeBarra`
quando você liga ou desliga “Iniciar com o Windows” (no modo fake nada disso é tocado).
Ele lê `SystemUsesLightTheme` em `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`
para acompanhar o tema claro/escuro da barra.

**Auxiliar de CPU (opcional):** quando instalado, cria o serviço `MonitorDeBarraCpu`, a
pasta `%ProgramFiles%\Monitor de Barra\cpu-helper` (executável e módulos PawnIO) e a
memória compartilhada `Global\MonitorDeBarraCpuTemp_v1`, que contém apenas status,
temperatura em décimos de grau e horário da leitura — nenhum dado pessoal. O PawnIO é
instalado pelo `winget` (`namazso.PawnIO`) e não é removido pelo app.

## Chamadas de rede

Todas usam HTTPS via WinHTTP do sistema (proxy configurado no Windows é respeitado), com
`User-Agent: MonitorDeBarra/0.1 (Windows)` e `Accept: application/json`. Redirecionamentos
são desabilitados (`WINHTTP_OPTION_REDIRECT_POLICY_NEVER`): uma resposta 3xx não é seguida,
então a URL com coordenadas nunca é reenviada a outro host. O corpo da resposta é limitado
a 512 KiB e as requisições têm timeout total de 8 s.

| Quando | Destino | O que o servidor vê | Retenção local |
|---|---|---|---|
| Clima atual, com localização definida (manual ou IP autorizado). Padrão a cada 30 min (15/30/60 configurável); “Atualizar agora” no máximo a cada 5 min. | `https://api.open-meteo.com/v1/forecast?latitude=…&longitude=…&current=temperature_2m,weather_code,is_day&timezone=auto&timeformat=unixtime` | Seu IP público, coordenadas do lugar (4 casas decimais na URL) e fuso solicitado | `weather-cache.json` até nova consulta ou limpeza; o dado é tratado como desatualizado após 2 h e muito antigo após 24 h |
| Só depois de você escolher “Detectar por IP” e confirmar “Detectar” (`LocationSetting::Ip`). Em cadeia, para no primeiro sucesso; o lugar é reaproveitado por 24 h. | `https://ipwho.is/` → se falhar `https://ipdata.free/` → se falhar `https://freeipapi.com/api/json` | Seu IP público e cabeçalhos HTTP; o provedor estima cidade, região, país e coordenadas aproximadas | Lugar arredondado (2 casas) em `config.json` e `weather-cache.json`; o cache de IP é renovado após 24 h |
| Só quando você digita ≥ 3 caracteres na busca de cidade (debounce de 500 ms) | `https://geocoding-api.open-meteo.com/v1/search?name=<consulta>&count=5&language=pt&format=json` | Seu IP público e o texto digitado | O lugar escolhido vai para `config.json`; resultados não são guardados |

Nenhum outro pedido de rede é feito pelo app. Com localização `unset` ou `manual`, os
provedores de IP não são chamados. Se o clima falhar, há backoff com jitter (1, 2, 5, 15,
30, 30 min) e respeito ao cabeçalho `Retry-After`, limitado a 30 min (1800 s) mesmo que o
servidor envie um valor numérico gigante ou uma data distante.

**Links externos:** o painel só abre no navegador padrão uma URL exata da allowlist do
coordenador, e somente após clique seu: `https://open-meteo.com/`,
`https://creativecommons.org/licenses/by/4.0/`, `https://www.geonames.org/`,
`https://ipdata.co/`, `https://pawnio.eu/`, `https://github.com/namazso/PawnIO` e
`https://github.com/namazso/PawnIO.Modules`. “Abrir logs” abre a pasta local de logs no
Explorer. Ao ativar o auxiliar de CPU, o `winget` é executado pelo Windows e consulta as
fontes configuradas nele para instalar o pacote oficial `namazso.PawnIO`; o Monitor de
Barra não baixa executáveis de terceiros.

**Processo do painel:** `monitor-de-barra-ui.exe` não acessa disco, registro nem rede.
Ele conversa apenas pelo named pipe do usuário atual
(`\\.\pipe\MonitorDeBarra.Ui.v1.<SID>`) com o coordenador, que valida e executa cada
comando. O pipe aceita só `SYSTEM` e o usuário atual, rejeita clientes remotos e confere
protocolo e PID do filho.

## Retenção e como limpar

Não há servidor próprio nem retenção remota. Localmente:

- **Localização:** no painel, aba **Clima** → “Limpar localização” (confirme “Limpar”)
  grava `location.type = "unset"`; o app para de consultar clima e provedores de IP até
  você escolher outra localização. Para trocar de IP para manual, escolha “Escolher
  cidade” e selecione um lugar.
- **Cache de clima e localização por IP:** apague `%LOCALAPPDATA%\MonitorDeBarra\weather-cache.json`
  com o app fechado, ou “Limpar localização” e depois apague o arquivo. O lugar de IP
  também fica em `config.json` enquanto estiver selecionado.
- **Configuração:** feche o app e apague `config.json`, `config.json.bak` e eventual
  `config.corrompido-*.json` (ou a pasta inteira `%LOCALAPPDATA%\MonitorDeBarra`). O app
  volta aos padrões.
- **Logs:** apague `%LOCALAPPDATA%\MonitorDeBarra\logs` ou a pasta inteira. “Abrir logs”
  no painel só abre essa pasta; o app não limpa logs sozinho.
- **Auxiliar de CPU e serviço:** veja `docs/UNINSTALL.md` (na pasta do app, se você
  ativou o auxiliar). O PawnIO permanece instalado e pode ser removido com
  `winget uninstall --id namazso.PawnIO --exact` se você não o usa em outro programa.
- **Início com o Windows:** desligue o switch na aba **Sistema**; isso remove o valor de
  `Run` e o eventual valor em `StartupApproved\Run`.

## Atribuições

- Dados meteorológicos: Open-Meteo.com, licença CC BY 4.0 (`https://open-meteo.com/`,
  `https://creativecommons.org/licenses/by/4.0/`).
- Geocodificação: Open-Meteo Geocoding / GeoNames (`https://www.geonames.org/`).
- Localização por IP: `ipwho.is`, `ipdata.co` (“IP geolocation by ipdata.co”) e
  `freeipapi.com`, conforme o provedor ativo.
- Módulos PawnIO: LGPL-2.1-or-later, origem e hashes em `pawnio\NOTICE.md` e
  `pawnio\COPYING`; demais componentes em `THIRD-PARTY-NOTICES.md`.

O aplicativo não recolhe nem envia estatísticas de uso, erros, identificadores de
dispositivo ou dados de localização para nenhum servidor do projeto.
