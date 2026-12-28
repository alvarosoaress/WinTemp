# Monitor de Barra — opções de ícones

**Status:** aprovado pelo usuário em 28/12/2026.
**Data:** 28/12/2026

## 1. Intenção

Hoje os ícones são fixos: GPU usa placa com ventoinha, CPU usa processador com pinos e o
clima usa o ícone automático da condição. O usuário quer escolher entre ícones alternativos
para GPU e CPU, incluindo nenhum ícone, e escolher entre os ícones padrão de clima ou
nenhum ícone.

## 2. Escopo aprovado

- **GPU:** Placa (atual), Ventoinha, Termômetro, Nenhum.
- **CPU:** Processador (atual), Circuito, Termômetro, Nenhum.
- **Clima:** Padrão (ícone automático da condição) ou Nenhum.
- A escolha fica em **Sistema → Ícones**, com o desenho de cada opção como prévia.
- Vale para a faixa na barra, a prévia da aba Painel, a lista de indicadores, o cartão da
  aba Clima e os ícones numéricos da bandeja.
- Sem ícone, o segmento encolhe: some o espaço reservado ao glifo e o texto fica com
  padding simétrico. Na bandeja numérica, o valor fica centralizado e maior.
- Padrão inicial: Placa, Processador e Padrão (comportamento atual preservado).

## 3. Fora de escopo

- Importar SVG ou desenhar ícones personalizados.
- Mudar o ícone único da bandeja (continua usando o termômetro próprio).
- Mudar o ícone principal do app na bandeja.
- Novos indicadores, novos sensores ou tradução para outro idioma.

## 4. Abordagens consideradas

- **Escolha no coordenador, ícone resolvido no snapshot (escolhida):** a configuração
  persiste a escolha; o coordenador monta `IndicatorView.icon` com o glifo efetivo. Faixa,
  prévia e bandeja continuam consumindo o mesmo contrato, e a UI revalida e salva como nos
  demais comandos.
- **UI escolher o arquivo SVG direto:** exigiria a UI controlar caminhos de asset e não
  funcionaria na faixa/bandeja, que são Win32/Direct2D e não usam SVG.
- **SVG personalizado pelo usuário:** amplia superfície de arquivos, validação e
  renderização; não foi pedido.

## 5. Desenho

### Configuração e domínio

- `Config` ganha `icons: IconConfig`, com `gpu: GpuIconChoice`, `cpu: CpuIconChoice` e
  `weather: WeatherIconChoice`, todos `snake_case` e com `#[serde(default)]`.
- `CURRENT_SCHEMA` continua 1: campos ausentes em configurações antigas assumem os padrões.
- `IconKind` ganha `GpuFan`, `CpuCircuit`, `Thermometer` e `None`; os nomes atuais `Gpu` e
  `Cpu` continuam sendo os padrões.
- `IconConfig::indicator_icon(kind, weather)` resolve o `IconKind` de cada indicador.
- `UiCommand` ganha `SetGpuIcon { icon }`, `SetCpuIcon { icon }` e
  `SetWeatherIcon { mode }`; `validate_command` altera apenas o campo correspondente.

### Renderização

- `render/icons.rs`: primitivas vetoriais 16×16 para ventoinha, circuito e termômetro
  (reaproveitado do ícone único da bandeja); `None` não tem primitivas.
- SVGs próprios em `crates/ui/assets/icons/`: `gpu-fan.svg`, `cpu-circuit.svg`,
  `thermometer.svg`, no mesmo estilo 16×16 com `currentColor`.
- `strip_view`: segmento sem ícone não reserva caixa de ícone nem espaço entre ícone e
  texto; a largura cai `ICON_SIZE_DIP + ICON_TEXT_GAP_DIP` (20 DIP).
- `d2d`: não desenha nada quando as primitivas estão vazias; texto e hit-test seguem o
  layout novo.
- `tray_icon`: sem glifo, o texto ocupa o centro do ícone numérico com fonte maior; a
  bandeja recebe o `IndicatorView.icon` já resolvido pelo snapshot.
- Na UI, `icon_kind_path` devolve `Option<&'static str>`; `None` omite o elemento `svg`.

### Interface

- Nova seção **Ícones** na aba Sistema, logo depois de Aparência, num cartão com três
  grupos segmentados: Ícone da GPU, Ícone da CPU e Ícones do clima.
- Cada opção mostra o glifo correspondente antes do rótulo; "Nenhum" não mostra glifo.
- A opção "Padrão" do clima mostra o ícone da condição atual do snapshot.
- Controles ficam pendentes e desabilitados enquanto o comando correspondente não volta,
  como tema e posição.

## 6. Restrições

- Sem dependências novas.
- Textos em pt-BR, acessibilidade via `Role::RadioGroup`/`RadioButton` e navegação por
  setas igual aos grupos segmentados existentes.
- Alto Contraste e temas claro/escuro continuam usando apenas tokens da paleta.
- O número de ícones embutidos sobe de 20 para 23; nenhum ícone existente muda de desenho.
