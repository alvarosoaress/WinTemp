# Módulos PawnIO

Os arquivos `AMDFamily17.bin` e `IntelMSR.bin` são redistribuídos sem
alteração a partir do release oficial de módulos do PawnIO. O `COPYING` ao
lado é a cópia verbatim da licença do release.

## Origem

- Repositório: <https://github.com/namazso/PawnIO.Modules>
- Tag: `0.2.12` (commit `40a95f0c812b09f78e05b2d5aa4614cbcef67b0a`)
- Release: <https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12>
- Arquivo baixado: `release_0_2_12.zip`
- SHA-256 do ZIP:
  `09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d`
- Código-fonte dos módulos na mesma tag: `AMDFamily17.p` e `IntelMSR.p`
  em <https://github.com/namazso/PawnIO.Modules/tree/0.2.12>
- Download em: 2026-12-28

## Arquivos incluídos

| Arquivo | Bytes | SHA-256 |
| --- | ---: | --- |
| `AMDFamily17.bin` | 10652 | `dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91` |
| `IntelMSR.bin` | 5452 | `30a5a302283de1e080dfee99e686eca91d7e53e911095cb91a320fb961f1ce12` |
| `COPYING` | 27032 | `1e7e6bae5a5bde32f1ae5a7c37a082d1ab03cf89354f7f936ac40be9e39a6531` |

Os dois `.bin` são os arquivos do ZIP, byte a byte.

## Licença

Os módulos do PawnIO são software livre sob a GNU Lesser General Public
License, versão 2.1 ou posterior (SPDX: `LGPL-2.1-or-later`). O texto da
licença está em `COPYING`. A biblioteca é distribuída sem garantia, conforme
a licença.

O driver PawnIO em si não é embutido nem redistribuído por este projeto. Ele
é instalado à parte pelo usuário, pelo pacote oficial indicado em
<https://pawnio.eu> (`winget install --id namazso.PawnIO`). O código do
Monitor de Barra conversa com o driver apenas pela interface de IOCTL do
dispositivo, e não é derivado do código-fonte do PawnIO nem de outros
monitores.

## Referências públicas consultadas

A implementação do protocolo e das fórmulas usou apenas documentação e
fatos públicos, sem copiar código:

- `PawnIO/include/pawnio_um.h` e `PawnIOLib/PawnIOLib.cpp`
  (<https://github.com/namazso/PawnIO>): tipo do dispositivo, códigos de
  IOCTL, caminho do dispositivo e layout da entrada de `EXECUTE`.
- `AMDFamily17.p` e `IntelMSR.p` da tag `0.2.12`: nomes das funções
  (`ioctl_read_smn`, `ioctl_read_msr`), argumentos e exigência do mutex
  `Access_PCI`.
- Driver `k10temp` do Linux
  (<https://github.com/torvalds/linux/blob/master/drivers/hwmon/k10temp.c>):
  fórmula de Tctl/Tdie e tabela de descontos por modelo.
- LibreHardwareMonitor, `Amd17Cpu.cs` (MPL 2.0): confirmação dos mesmos
  descontos e do ajuste de faixa de 49 °C.
- Especificação pública do registrador `THM_TCON_CUR_TMP` (`0x00059800`) e
  documentação do MSR `IA32_TEMPERATURE_TARGET`/`IA32_PACKAGE_THERMAL_STATUS`
  (Intel SDM).
