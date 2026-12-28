# Remover o Monitor de Barra e o auxiliar de CPU

O Monitor de Barra funciona sem o auxiliar de CPU. Se você ativou a leitura da CPU, esta página lista o que foi instalado, como remover pelo painel ou pela linha de comando e o que permanece no computador.

## O que o auxiliar instala

- Serviço `MonitorDeBarraCpu` (nome de exibição “Monitor de Barra - temperatura da CPU”), início automático, conta `LocalSystem`, executando `monitor-cputemp.exe`.
- Pasta `%ProgramFiles%\Monitor de Barra\cpu-helper\` com `monitor-cputemp.exe`, `pawnio\AMDFamily17.bin`, `pawnio\IntelMSR.bin`, `pawnio\COPYING` e, quando presente no pacote, `pawnio\NOTICE.md`.
- Memória compartilhada `Global\MonitorDeBarraCpuTemp_v1`, criada pelo serviço enquanto ele está em execução.
- Driver PawnIO (`namazso.PawnIO`), instalado pelo `winget` somente quando o dispositivo ainda não existia. O PawnIO é um driver assinado de terceiros e pode ser usado por outros programas; o Monitor de Barra nunca o remove.
- O serviço não mantém arquivo de log próprio. O diagnóstico vem do status publicado na memória compartilhada, de `monitor-cputemp.exe --once` (elevado) e do log de Serviços do Windows.

## Remover pelo painel

1. Abra o painel (clique no indicador ou no ícone da bandeja → Abrir configurações) e vá em **Sistema**.
2. Na seção **Temperatura da CPU**, clique em “Remover auxiliar” e confirme em “Remover”.
3. Aceite o pedido de UAC. O app executa `monitor-de-barra.exe --cpu-remove` elevado, mostra “Removendo…” e volta para “Ativar leitura da CPU” quando a remoção termina.

O PawnIO permanece instalado, e a confirmação na tela já avisa isso.

## Remover pela linha de comando

Abra o PowerShell como administrador na pasta do app e execute:

```powershell
.\monitor-de-barra.exe --cpu-remove
```

Códigos de saída:

| Código | Significado |
|---|---|
| `10` | Remoção concluída: serviço parado e removido; pasta do auxiliar apagada se continha arquivos nossos. |
| `11` | Remoção parcial: o serviço ou a pasta não pôde ser removido; reinicie o Windows e repita. |
| `6` | O processo não está elevado; execute como administrador. |

O comando não imprime nada na versão release (subsistema de janelas). O diagnóstico fica em `%LOCALAPPDATA%\MonitorDeBarra\logs\setup.log` (segundos Unix, modo, etapa, categoria de erro e código de saída; sem dados sensíveis) e no log de Serviços do Windows.

O par de instalação é `monitor-de-barra.exe --cpu-setup`, usado pelo botão “Ativar leitura da CPU”. Códigos: `0` serviço instalado e iniciado com status publicado (o app relê a leitura real), `2` PawnIO ausente ou winget falhou, `3` falha ao copiar, `4` falha no serviço, `5` serviço iniciado sem leitura válida publicada em 15 s (reinicie o Windows e verifique), `6` precisa de administrador. UAC recusado não é código da CLI: o app normal trata `ERROR_CANCELLED` (`1223`) como cancelamento.

## Remoção manual (sem o app)

Em PowerShell elevado:

```powershell
sc.exe stop MonitorDeBarraCpu
sc.exe delete MonitorDeBarraCpu
Remove-Item -LiteralPath "$env:ProgramFiles\Monitor de Barra\cpu-helper" -Recurse -Force
```

- Só apague `cpu-helper` se ele contiver os arquivos do auxiliar (`monitor-cputemp.exe` ou `pawnio`). O comando oficial (`--cpu-remove`) só remove a pasta quando reconhece esses arquivos; uma pasta com arquivos de outro programa é deixada intacta.
- Não remova o serviço `PawnIO` nem o pacote `namazso.PawnIO` se outros programas usarem o driver. Para removê-lo de propósito: `winget uninstall --id namazso.PawnIO --exact` ou Configurações → Aplicativos.
- Se a pasta estiver em uso, pare o serviço e reinicie o Windows antes de repetir.
- `--cpu-remove` não apaga a pasta pai `%ProgramFiles%\Monitor de Barra`.

## Diagnóstico

- O estado e o motivo aparecem na aba Sistema (por exemplo “O driver PawnIO não foi encontrado. Instale o PawnIO e tente novamente.” ou “O serviço foi iniciado, mas não publicou uma leitura válida da CPU. Reinicie o Windows e verifique.”).
- Leitura direta elevada: `& "$env:ProgramFiles\Monitor de Barra\cpu-helper\monitor-cputemp.exe" --once` imprime `OK <temp> <fonte>` ou `ERRO <motivo>`.
- Serviços: `services.msc` → `MonitorDeBarraCpu`, ou Visualizador de Eventos → Logs do Windows → Sistema.
- `setup.log` em `%LOCALAPPDATA%\MonitorDeBarra\logs` guarda só o que a CLI `--cpu-setup`/`--cpu-remove` registrou (inclusive tentativas sem elevação, como `error=not_admin`). “Abrir logs” no painel mostra apenas os logs do processo principal nessa pasta.

## Remover o app

1. Saia pelo menu da bandeja (Sair) ou feche o painel.
2. Remova o auxiliar de CPU antes, se instalado.
3. Desligue “Iniciar com o Windows” na aba Sistema ou apague o valor `MonitorDeBarra` em `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` e em `StartupApproved\Run`.
4. Apague a pasta do app (os três executáveis e a pasta `pawnio`).
5. Opcional: apague `%LOCALAPPDATA%\MonitorDeBarra` para remover `config.json`, `weather-cache.json` e `logs\`.

## Validação

Os fluxos elevados reais (instalar pelo botão, aceitar o UAC, conferir o serviço e a leitura, remover e confirmar que o PawnIO permanece) ainda não foram executados nesta máquina: dependem de autorização explícita do usuário e estão listados como pendência em `docs/TESTING.md`. Códigos de saída, mapeamentos e transições de estado são cobertos por testes com fakes.
