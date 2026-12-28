# Avisos de terceiros

Este arquivo registra os componentes de terceiros efetivamente incorporados ou adaptados
ao Monitor de Barra. A Tarefa 14 (fechamento) estende esta lista com os demais componentes
e módulos redistribuídos.

## GPUI 0.3.0 — `examples/input.rs` (Apache-2.0)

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

Componentes de terceiros não adaptados aqui (por exemplo, módulos do PawnIO e
dependências transitivas) serão listados na Tarefa 14.
