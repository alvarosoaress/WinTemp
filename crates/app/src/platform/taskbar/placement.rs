//! Colocação pura da faixa na barra de tarefas.
//!
//! Este módulo não chama o Windows: recebe um retângulo da barra, a borda esquerda da
//! bandeja, a borda direita dos botões, blocos ocupados e o DPI, e devolve a posição da
//! faixa ou `Hidden`. A histerese de [`PlacementStabilizer`] evita oscilar perto do
//! limite de espaço.

use monitor_core::domain::PlacementMode;

/// Maior idade aceita de um snapshot de geometria, em milissegundos.
const MAX_SNAPSHOT_AGE_MS: u64 = 4000;

/// Retângulo em pixels físicos, relativo ao cliente da barra; `right` e `bottom` são exclusivos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Tamanho em pixels físicos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

/// Orientação da barra de tarefas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Orientation {
    HorizontalBottom,
    HorizontalTop,
    VerticalLeft,
    VerticalRight,
    Unsupported,
}

/// Entrada da colocação, com coordenadas relativas ao cliente da barra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementInput {
    pub bar: Rect,
    pub tray_left: i32,
    pub buttons_right: i32,
    /// Blocos ocupados `[início, fim)` em pixels físicos, como widgets de terceiros e botões.
    pub occupied: Vec<(i32, i32)>,
    pub orientation: Orientation,
    pub snapshot_age_ms: u64,
}

/// Resultado da colocação. Em `Hidden`, todos os campos são zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub mode: PlacementMode,
}

/// Calcula a posição da faixa para um snapshot de geometria.
///
/// A faixa encosta à esquerda da bandeja com margem `ceil(2 * scale)`. Se o bloco
/// completo não couber, tenta o compacto; se nenhum couber, devolve `Hidden`. A faixa é
/// deslocada para a esquerda de cada bloco ocupado conflitante com folga
/// `ceil(4 * scale)` e nunca cruza `occupied` nem começa antes de
/// `buttons_right + ceil(6 * scale)`.
pub fn place(
    input: &PlacementInput,
    full: Size,
    compact: Size,
    bar_height: i32,
    scale: f32,
) -> Placement {
    place_with_offset(input, full, compact, bar_height, scale, 0)
}

/// Calcula a posição da faixa com deslocamento em DIP a partir da bandeja.
///
/// `offset_dip = 0` encosta a faixa na bandeja, como [`place`]. O deslocamento é
/// convertido para pixels pela escala e limitado ao espaço entre botões e bandeja.
pub fn place_with_offset(
    input: &PlacementInput,
    full: Size,
    compact: Size,
    bar_height: i32,
    scale: f32,
    offset_dip: i32,
) -> Placement {
    let scale = normalize_scale(scale);
    if input.snapshot_age_ms > MAX_SNAPSHOT_AGE_MS
        || !matches!(
            input.orientation,
            Orientation::HorizontalBottom | Orientation::HorizontalTop
        )
    {
        return hidden_placement();
    }

    let margin = (2.0 * scale).ceil() as i32;
    let button_gap = (6.0 * scale).ceil() as i32;
    let block_gap = (4.0 * scale).ceil() as i32;
    let anchor_right = input.tray_left.saturating_sub(margin);
    let left_limit = input
        .buttons_right
        .saturating_add(button_gap)
        .max(input.bar.left);
    let offset_px = (offset_dip.max(0) as f32 * scale).round() as i32;

    for (size, mode) in [
        (full, PlacementMode::Full),
        (compact, PlacementMode::Compact),
    ] {
        if size.width <= 0 || size.height <= 0 {
            continue;
        }
        let min_right = left_limit.saturating_add(size.width);
        if min_right > anchor_right {
            continue;
        }
        let right = anchor_right
            .saturating_sub(offset_px)
            .clamp(min_right, anchor_right);
        let Some(x) = place_size(input, size, right, left_limit, block_gap) else {
            continue;
        };
        let y = input.bar.top + bar_height.saturating_sub(size.height).max(0) / 2;
        return Placement {
            x,
            y,
            width: size.width,
            height: size.height,
            mode,
        };
    }

    hidden_placement()
}

/// Converte a posição esquerda desejada da faixa em distância até a bandeja, em DIP.
///
/// Devolve `None` para snapshot vencido, barra não horizontal, tamanho inválido ou
/// quando não há vão entre botões e bandeja. O resultado respeita os blocos ocupados
/// com a mesma folga de [`place`], inclusive quando o desejado cai dentro de um bloco.
pub fn drag_gap_dip(
    input: &PlacementInput,
    size: Size,
    desired_left: i32,
    scale: f32,
) -> Option<i32> {
    let scale = normalize_scale(scale);
    if input.snapshot_age_ms > MAX_SNAPSHOT_AGE_MS
        || !matches!(
            input.orientation,
            Orientation::HorizontalBottom | Orientation::HorizontalTop
        )
        || size.width <= 0
        || size.height <= 0
    {
        return None;
    }

    let margin = (2.0 * scale).ceil() as i32;
    let button_gap = (6.0 * scale).ceil() as i32;
    let block_gap = (4.0 * scale).ceil() as i32;
    let anchor_right = input.tray_left.saturating_sub(margin);
    let left_limit = input
        .buttons_right
        .saturating_add(button_gap)
        .max(input.bar.left);
    let max_left = anchor_right.saturating_sub(size.width);
    if max_left < left_limit {
        return None;
    }

    let mut allowed = vec![(left_limit, max_left)];
    for &(start, end) in &input.occupied {
        if start >= end {
            continue;
        }
        let forbidden_start = start
            .saturating_sub(block_gap)
            .saturating_sub(size.width)
            .saturating_add(1);
        let forbidden_end = end.saturating_add(block_gap).saturating_sub(1);
        let mut remaining = Vec::with_capacity(allowed.len() + 1);
        for (lo, hi) in allowed {
            if forbidden_end < lo || forbidden_start > hi {
                remaining.push((lo, hi));
                continue;
            }
            if lo < forbidden_start {
                remaining.push((lo, forbidden_start - 1));
            }
            if forbidden_end < hi {
                remaining.push((forbidden_end + 1, hi));
            }
        }
        allowed = remaining;
        if allowed.is_empty() {
            return None;
        }
    }

    let left = allowed
        .into_iter()
        .map(|(lo, hi)| {
            let candidate = desired_left.clamp(lo, hi);
            (candidate, candidate.abs_diff(desired_left))
        })
        .min_by_key(|&(candidate, distance)| (distance, candidate))?
        .0;
    let gap_px = max_left.saturating_sub(left).max(0);
    Some((gap_px as f32 / scale).round() as i32)
}

/// Rastreia um arrasto horizontal da faixa, separando clique de movimento.
///
/// O ponteiro precisa andar `ceil(4 * scale)` pixels em qualquer eixo para virar
/// arrasto; depois disso o estado não volta atrás até o fim do gesto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragTracker {
    start_x: i32,
    start_y: i32,
    start_left: i32,
    threshold_px: i32,
    dragging: bool,
}

impl DragTracker {
    /// Cria o rastreador parado na posição inicial do ponteiro e da faixa.
    pub fn new(start_x: i32, start_y: i32, start_left: i32, scale: f32) -> Self {
        let scale = normalize_scale(scale);
        Self {
            start_x,
            start_y,
            start_left,
            threshold_px: ((4.0 * scale).ceil() as i32).max(1),
            dragging: false,
        }
    }

    /// Atualiza o ponteiro e devolve se o arrasto já começou.
    pub fn update(&mut self, x: i32, y: i32) -> bool {
        let threshold = self.threshold_px as u32;
        if self.start_x.abs_diff(x) >= threshold || self.start_y.abs_diff(y) >= threshold {
            self.dragging = true;
        }
        self.dragging
    }

    /// `true` depois que o ponteiro passou do limiar de arrasto.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Posição esquerda desejada da faixa para o ponteiro em `x`.
    pub fn desired_left(&self, x: i32) -> i32 {
        self.start_left
            .saturating_add(x.saturating_sub(self.start_x))
    }
}

fn normalize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

fn place_size(
    input: &PlacementInput,
    size: Size,
    mut right: i32,
    left_limit: i32,
    block_gap: i32,
) -> Option<i32> {
    loop {
        let left = right.saturating_sub(size.width);
        if left < left_limit {
            return None;
        }

        let mut conflict_start: Option<i32> = None;
        for &(start, end) in &input.occupied {
            if start < end && start < right && left < end {
                conflict_start = Some(match conflict_start {
                    Some(current) => current.min(start),
                    None => start,
                });
            }
        }

        match conflict_start {
            Some(start) => right = start.saturating_sub(block_gap),
            None => return Some(left),
        }
    }
}

fn hidden_placement() -> Placement {
    Placement {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        mode: PlacementMode::Hidden,
    }
}

/// Histerese de colocação entre `Full`, `Compact` e `Hidden`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementStabilizer {
    current: PlacementMode,
    hidden_since: Option<u64>,
    good_mode: Option<PlacementMode>,
    good_since: u64,
    good_count: u32,
}

impl PlacementStabilizer {
    /// Tempo contínuo de candidato `Hidden` para esconder a faixa.
    pub const HIDDEN_AFTER_MS: u64 = 3000;
    /// Número mínimo de snapshots visíveis consecutivos do mesmo modo para recuperar.
    pub const RECOVER_SNAPSHOTS: u32 = 3;
    /// Intervalo mínimo, em milissegundos, coberto pelos snapshots de recuperação.
    pub const RECOVER_AFTER_MS: u64 = 10_000;

    /// Cria o estabilizador já no modo inicial.
    pub fn new(initial: PlacementMode) -> Self {
        Self {
            current: initial,
            hidden_since: None,
            good_mode: None,
            good_since: 0,
            good_count: 0,
        }
    }

    /// Aplica um candidato no instante `now_ms` e devolve o modo estabilizado.
    pub fn update(&mut self, now_ms: u64, candidate: PlacementMode) -> PlacementMode {
        match (self.current, candidate) {
            (PlacementMode::Hidden, PlacementMode::Hidden) => {
                self.clear_accumulators();
            }
            (PlacementMode::Hidden, visible) => {
                if self.good_mode == Some(visible) {
                    self.good_count = self.good_count.saturating_add(1);
                } else {
                    self.good_mode = Some(visible);
                    self.good_since = now_ms;
                    self.good_count = 1;
                }
                if self.good_count >= Self::RECOVER_SNAPSHOTS
                    && now_ms.saturating_sub(self.good_since) >= Self::RECOVER_AFTER_MS
                {
                    self.current = visible;
                    self.clear_accumulators();
                }
            }
            (_, PlacementMode::Hidden) => {
                let since = *self.hidden_since.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= Self::HIDDEN_AFTER_MS {
                    self.current = PlacementMode::Hidden;
                    self.clear_accumulators();
                }
            }
            (_, visible) => {
                self.current = visible;
                self.clear_accumulators();
            }
        }
        self.current
    }

    /// Força o modo atual na hora e zera os acumuladores.
    ///
    /// Ao contrário de `update`, não espera histerese. Quem usa `TrayOnly` deve chamar
    /// `force(Hidden)` enquanto o modo manual durar; ao voltar para `TaskbarPreferred`,
    /// a histerese normal recomeça do zero.
    pub fn force(&mut self, mode: PlacementMode) {
        self.current = mode;
        self.clear_accumulators();
    }

    fn clear_accumulators(&mut self) {
        self.hidden_since = None;
        self.good_mode = None;
        self.good_since = 0;
        self.good_count = 0;
    }
}

/// Alias de módulo para [`PlacementStabilizer::HIDDEN_AFTER_MS`].
pub const HIDDEN_AFTER_MS: u64 = PlacementStabilizer::HIDDEN_AFTER_MS;
/// Alias de módulo para [`PlacementStabilizer::RECOVER_SNAPSHOTS`].
pub const RECOVER_SNAPSHOTS: u32 = PlacementStabilizer::RECOVER_SNAPSHOTS;
/// Alias de módulo para [`PlacementStabilizer::RECOVER_AFTER_MS`].
pub const RECOVER_AFTER_MS: u64 = PlacementStabilizer::RECOVER_AFTER_MS;

#[cfg(test)]
mod tests {
    use super::*;

    const BAR_WIDTH: i32 = 2560;
    const BAR_HEIGHT: i32 = 48;
    const TRAY_LEFT: i32 = 2142;
    const BUTTONS_RIGHT: i32 = 1413;

    fn bar() -> Rect {
        Rect {
            left: 0,
            top: 0,
            right: BAR_WIDTH,
            bottom: BAR_HEIGHT,
        }
    }

    fn full() -> Size {
        Size {
            width: 210,
            height: 44,
        }
    }

    fn compact() -> Size {
        Size {
            width: 180,
            height: 36,
        }
    }

    fn input() -> PlacementInput {
        PlacementInput {
            bar: bar(),
            tray_left: TRAY_LEFT,
            buttons_right: BUTTONS_RIGHT,
            occupied: Vec::new(),
            orientation: Orientation::HorizontalBottom,
            snapshot_age_ms: 0,
        }
    }

    fn place_default(input: &PlacementInput) -> Placement {
        place(input, full(), compact(), BAR_HEIGHT, 1.0)
    }

    fn hidden_placement() -> Placement {
        Placement {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            mode: PlacementMode::Hidden,
        }
    }

    fn assert_disjoint(placement: &Placement, input: &PlacementInput) {
        if placement.mode == PlacementMode::Hidden {
            return;
        }
        let left = placement.x;
        let right = placement.x + placement.width;
        for &(start, end) in &input.occupied {
            assert!(
                right <= start || left >= end,
                "faixa [{left}, {right}) cruza bloco ocupado [{start}, {end})"
            );
        }
    }

    #[test]
    fn places_full_strip_against_tray_with_expected_geometry() {
        let input = input();
        let placement = place_default(&input);
        assert_eq!(
            placement,
            Placement {
                x: TRAY_LEFT - 2 - 210,
                y: (BAR_HEIGHT - 44) / 2,
                width: 210,
                height: 44,
                mode: PlacementMode::Full,
            }
        );
        assert_eq!(placement.x, 1930);
        assert_eq!(placement.y, 2);
        assert_disjoint(&placement, &input);
    }

    #[test]
    fn falls_back_to_compact_when_full_does_not_fit() {
        // Com botões até 1413, full 300 caberia entre 1419 e 2140; o cenário do brief
        // só aperta com os botões mais à direita.
        let mut input = input();
        input.buttons_right = 1900;
        let placement = place(
            &input,
            Size {
                width: 300,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.0,
        );
        assert_eq!(
            placement,
            Placement {
                x: 2140 - 180,
                y: (BAR_HEIGHT - 36) / 2,
                width: 180,
                height: 36,
                mode: PlacementMode::Compact,
            }
        );
        assert_eq!(placement.x, 1960);
        assert_disjoint(&placement, &input);
    }

    #[test]
    fn exact_buttons_boundary_fits_and_one_pixel_more_falls_back_to_compact() {
        let input = input();
        // Entre 1413+6=1419 e 2142-2=2140 cabem exatamente 721 px.
        let exact = place(
            &input,
            Size {
                width: 721,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.0,
        );
        assert_eq!(
            exact,
            Placement {
                x: BUTTONS_RIGHT + 6,
                y: 2,
                width: 721,
                height: 44,
                mode: PlacementMode::Full,
            }
        );

        let over = place(
            &input,
            Size {
                width: 722,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.0,
        );
        assert_eq!(
            over,
            Placement {
                x: 2140 - 180,
                y: 6,
                width: 180,
                height: 36,
                mode: PlacementMode::Compact,
            }
        );
    }

    #[test]
    fn hides_when_full_and_compact_do_not_fit() {
        let input = input();
        let placement = place(
            &input,
            Size {
                width: 722,
                height: 44,
            },
            Size {
                width: 722,
                height: 36,
            },
            BAR_HEIGHT,
            1.0,
        );
        assert_eq!(placement, hidden_placement());
        assert_eq!(placement.width, 0);
    }

    #[test]
    fn third_party_widget_pushes_strip_left_with_four_pixel_gap() {
        let mut input = input();
        input.occupied = vec![(1900, 1960)];
        let placement = place_default(&input);
        assert_eq!(
            placement,
            Placement {
                x: 1900 - 4 - 210,
                y: 2,
                width: 210,
                height: 44,
                mode: PlacementMode::Full,
            }
        );
        assert_eq!(placement.x, 1686);
        assert_eq!(placement.x + placement.width, 1896);
        assert_disjoint(&placement, &input);
    }

    #[test]
    fn widget_push_that_crosses_buttons_tries_compact_then_hidden() {
        let mut input = input();
        input.occupied = vec![(1900, 1960)];

        // Full 500 é empurrado para 1896-500=1396, antes de 1419; compacto 180 cabe
        // exatamente à esquerda da bandeja, depois do widget que termina em 1960.
        let compact_placement = place(
            &input,
            Size {
                width: 500,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.0,
        );
        assert_eq!(
            compact_placement,
            Placement {
                x: 2140 - 180,
                y: 6,
                width: 180,
                height: 36,
                mode: PlacementMode::Compact,
            }
        );
        assert_disjoint(&compact_placement, &input);

        // Um widget que atravessa todo o vão também impede o compacto.
        input.occupied = vec![(1400, 2000)];
        let hidden = place(
            &input,
            Size {
                width: 500,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.0,
        );
        assert_eq!(hidden, hidden_placement());
    }

    #[test]
    fn overlapping_and_unsorted_blocks_shift_before_leftmost_conflict() {
        let mut input = input();
        input.occupied = vec![(2000, 2100), (1900, 2050), (1500, 1600)];
        let placement = place_default(&input);
        // [1930, 2140) cruza 2000..2100 e 1900..2050; o menor início conflitante é 1900.
        assert_eq!(placement.x, 1686);
        assert_eq!(placement.mode, PlacementMode::Full);
        assert_disjoint(&placement, &input);
    }

    #[test]
    fn occupied_blocks_chain_leftward_and_result_never_overlaps() {
        let mut input = input();
        input.occupied = vec![(1900, 1960), (1700, 1800)];
        let placement = place_default(&input);
        // 1900 empurra para [1686, 1896); 1700 conflita e empurra para [1486, 1696).
        assert_eq!(placement.x, 1486);
        assert_eq!(placement.mode, PlacementMode::Full);
        assert_disjoint(&placement, &input);
    }

    #[test]
    fn touching_an_occupied_block_is_not_a_collision() {
        let mut input = input();
        input.occupied = vec![(1800, 1930)];
        let placement = place_default(&input);
        assert_eq!(placement.x, 1930);
        assert_eq!(placement.mode, PlacementMode::Full);
        assert_disjoint(&placement, &input);
    }

    #[test]
    fn stale_snapshot_hides_but_exactly_four_seconds_is_still_valid() {
        let mut input = input();
        input.snapshot_age_ms = 4000;
        let valid = place_default(&input);
        assert_eq!(valid.mode, PlacementMode::Full);
        assert_eq!(valid.x, 1930);

        input.snapshot_age_ms = 4001;
        assert_eq!(place_default(&input), hidden_placement());
    }

    #[test]
    fn horizontal_top_centers_same_y_and_vertical_or_unsupported_hides() {
        let mut top = input();
        top.orientation = Orientation::HorizontalTop;
        assert_eq!(
            place_default(&top),
            Placement {
                x: 1930,
                y: 2,
                width: 210,
                height: 44,
                mode: PlacementMode::Full,
            }
        );

        for orientation in [
            Orientation::VerticalLeft,
            Orientation::VerticalRight,
            Orientation::Unsupported,
        ] {
            let mut invalid = input();
            invalid.orientation = orientation;
            let hidden = place_default(&invalid);
            assert_eq!(hidden.mode, PlacementMode::Hidden, "{orientation:?}");
            assert_eq!(hidden.width, 0, "{orientation:?}");
        }
    }

    #[test]
    fn scale_1_5_multiplies_margin_button_gap_and_widget_gap() {
        let mut input = input();

        // Margem 2*1.5=3: right = 2139, x = 2139-210 = 1929.
        let placement = place(&input, full(), compact(), BAR_HEIGHT, 1.5);
        assert_eq!(
            placement,
            Placement {
                x: 2139 - 210,
                y: 2,
                width: 210,
                height: 44,
                mode: PlacementMode::Full,
            }
        );
        assert_eq!(placement.x, 1929);

        // Folga dos botões 6*1.5=9: full 721 cabe em escala 1 (x=1419), mas em 1.5 o
        // limite é 1422 e left=1418; compacto cabe em 2139-180=1959.
        let compact_placement = place(
            &input,
            Size {
                width: 721,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.5,
        );
        assert_eq!(
            compact_placement,
            Placement {
                x: 1959,
                y: 6,
                width: 180,
                height: 36,
                mode: PlacementMode::Compact,
            }
        );

        // Folga de bloco 4*1.5=6: bloco em 1900 empurra right para 1894, x=1684.
        input.occupied = vec![(1900, 1960)];
        let pushed = place(&input, full(), compact(), BAR_HEIGHT, 1.5);
        assert_eq!(
            pushed,
            Placement {
                x: 1900 - 6 - 210,
                y: 2,
                width: 210,
                height: 44,
                mode: PlacementMode::Full,
            }
        );
        assert_eq!(pushed.x, 1684);
        assert_disjoint(&pushed, &input);
    }

    #[test]
    fn fractional_scale_rounds_gaps_up() {
        let mut input = input();
        input.occupied = vec![(1900, 1960)];
        // Margem ceil(2.5)=3; folga de bloco ceil(5.0)=5.
        let pushed = place(&input, full(), compact(), BAR_HEIGHT, 1.25);
        assert_eq!(pushed.x, 1900 - 5 - 210);
        assert_eq!(pushed.x, 1685);

        // Folga dos botões ceil(7.5)=8: limite 1413+8=1421; right=2139; largura máxima 718.
        input.occupied.clear();
        let exact = place(
            &input,
            Size {
                width: 718,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.25,
        );
        assert_eq!(exact.x, 1421);
        assert_eq!(exact.mode, PlacementMode::Full);

        let over = place(
            &input,
            Size {
                width: 719,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.25,
        );
        assert_eq!(over.mode, PlacementMode::Compact);
        assert_eq!(over.x, 2139 - 180);
    }

    #[test]
    fn scale_2_0_doubles_margin_and_centers_strip() {
        let input = input();
        let placement = place(&input, full(), compact(), BAR_HEIGHT, 2.0);
        assert_eq!(
            placement,
            Placement {
                x: TRAY_LEFT - 4 - 210,
                y: 2,
                width: 210,
                height: 44,
                mode: PlacementMode::Full,
            }
        );
        assert_eq!(placement.x, 1928);
    }

    #[test]
    fn y_is_clamped_to_bar_top_when_strip_is_taller_than_bar() {
        let input = input();
        let tall = place(
            &input,
            Size {
                width: 210,
                height: 60,
            },
            compact(),
            BAR_HEIGHT,
            1.0,
        );
        assert_eq!(tall.y, 0);
        assert_eq!(tall.mode, PlacementMode::Full);
    }

    fn place_with_default_offset(input: &PlacementInput, offset_dip: i32) -> Placement {
        place_with_offset(input, full(), compact(), BAR_HEIGHT, 1.0, offset_dip)
    }

    #[test]
    fn offset_zero_matches_place() {
        let plain = input();
        assert_eq!(
            place_with_offset(&plain, full(), compact(), BAR_HEIGHT, 1.0, 0),
            place(&plain, full(), compact(), BAR_HEIGHT, 1.0)
        );
        let mut crowded = input();
        crowded.occupied = vec![(1900, 1960)];
        assert_eq!(
            place_with_offset(&crowded, full(), compact(), BAR_HEIGHT, 1.5, 0),
            place(&crowded, full(), compact(), BAR_HEIGHT, 1.5)
        );
        let mut narrow = input();
        narrow.buttons_right = 1950;
        assert_eq!(
            place_with_offset(&narrow, full(), compact(), BAR_HEIGHT, 1.0, 0),
            place(&narrow, full(), compact(), BAR_HEIGHT, 1.0)
        );
    }

    #[test]
    fn offset_moves_left_by_dip_scaled_up() {
        let placement = place_with_default_offset(&input(), 40);
        assert_eq!(
            placement,
            Placement {
                x: 1930 - 40,
                y: 2,
                width: 210,
                height: 44,
                mode: PlacementMode::Full,
            }
        );
        assert_eq!(placement.x, 1890);
        assert_eq!(placement.y, 2);
        assert_eq!(placement.mode, PlacementMode::Full);
    }

    #[test]
    fn offset_scales_with_dpi() {
        let placement = place_with_offset(&input(), full(), compact(), BAR_HEIGHT, 1.5, 20);
        assert_eq!(placement.x, 2139 - 30 - 210);
        assert_eq!(placement.x, 1899);
    }

    #[test]
    fn excess_offset_clamps_to_left_limit() {
        let placement = place_with_default_offset(&input(), 10000);
        assert_eq!(placement.x + placement.width, 1419 + 210);
        assert_eq!(placement.x, 1419);
        assert_eq!(placement.mode, PlacementMode::Full);
    }

    #[test]
    fn offset_conflict_with_widget_pushes_left() {
        let mut input = input();
        input.occupied = vec![(1800, 1900)];
        let placement = place_with_default_offset(&input, 40);
        assert_eq!(placement.x, 1800 - 4 - 210);
        assert_eq!(placement.x, 1586);
        assert_eq!(placement.mode, PlacementMode::Full);
        assert_disjoint(&placement, &input);
    }

    #[test]
    fn offset_with_occupied_push_past_buttons_falls_to_compact() {
        let mut input = input();
        input.occupied = vec![(1900, 1960)];
        let placement = place_with_offset(
            &input,
            Size {
                width: 500,
                height: 44,
            },
            compact(),
            BAR_HEIGHT,
            1.0,
            40,
        );
        assert_eq!(placement.mode, PlacementMode::Compact);
        assert_eq!(placement.x, 1896 - 180);
        assert_disjoint(&placement, &input);
    }

    #[test]
    fn drag_gap_clamps_between_buttons_and_tray() {
        let input = input();
        assert_eq!(drag_gap_dip(&input, full(), 1700, 1.0), Some(230));
        assert_eq!(drag_gap_dip(&input, full(), 100, 1.0), Some(511));
        assert_eq!(drag_gap_dip(&input, full(), 2500, 1.0), Some(0));
    }

    #[test]
    fn drag_gap_avoids_occupied_with_gap() {
        let mut input = input();
        input.occupied = vec![(1800, 1900)];
        assert_eq!(drag_gap_dip(&input, full(), 1600, 1.0), Some(1930 - 1586));
        assert_eq!(drag_gap_dip(&input, full(), 1600, 1.0), Some(344));
        assert_eq!(drag_gap_dip(&input, full(), 1920, 1.0), Some(10));
    }

    #[test]
    fn drag_gap_rounds_to_dip() {
        assert_eq!(drag_gap_dip(&input(), full(), 1899, 1.5), Some(20));
    }

    #[test]
    fn drag_gap_none_for_vertical_or_stale_or_no_room() {
        let mut vertical = input();
        vertical.orientation = Orientation::VerticalLeft;
        assert_eq!(drag_gap_dip(&vertical, full(), 1700, 1.0), None);

        let mut stale = input();
        stale.snapshot_age_ms = 4001;
        assert_eq!(drag_gap_dip(&stale, full(), 1700, 1.0), None);

        let mut no_room = input();
        no_room.buttons_right = 2000;
        assert_eq!(drag_gap_dip(&no_room, full(), 1700, 1.0), None);

        let zero_width = Size {
            width: 0,
            height: 44,
        };
        assert_eq!(drag_gap_dip(&input(), zero_width, 1700, 1.0), None);
    }

    #[test]
    fn drag_tie_chooses_smaller_left() {
        let mut input = input();
        input.occupied = vec![(1800, 1900)];
        assert_eq!(drag_gap_dip(&input, full(), 1745, 1.0), Some(344));
    }

    #[test]
    fn drag_tracker_threshold_is_four_dip_scaled_up() {
        let mut tracker = DragTracker::new(100, 0, 1930, 1.0);
        assert!(!tracker.update(103, 0));
        assert!(!tracker.is_dragging());
        assert!(tracker.update(104, 0));
        assert!(tracker.is_dragging());

        let mut hidpi = DragTracker::new(100, 0, 1930, 1.5);
        assert!(!hidpi.update(105, 0));
        assert!(!hidpi.is_dragging());
        assert!(hidpi.update(106, 0));
        assert!(hidpi.is_dragging());
    }

    #[test]
    fn drag_tracker_desired_left_adds_delta() {
        let tracker = DragTracker::new(500, 10, 1930, 1.0);
        assert_eq!(tracker.desired_left(460), 1890);
    }

    #[test]
    fn stabilizer_constants_match_plan() {
        assert_eq!(PlacementStabilizer::HIDDEN_AFTER_MS, 3000);
        assert_eq!(PlacementStabilizer::RECOVER_SNAPSHOTS, 3);
        assert_eq!(PlacementStabilizer::RECOVER_AFTER_MS, 10_000);
        assert_eq!(HIDDEN_AFTER_MS, 3000);
        assert_eq!(RECOVER_SNAPSHOTS, 3);
        assert_eq!(RECOVER_AFTER_MS, 10_000);
    }

    #[test]
    fn stabilizer_hides_only_after_3000ms_of_hidden_candidate() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Full);
        assert_eq!(
            stabilizer.update(0, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(1000, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(2999, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(3000, PlacementMode::Hidden),
            PlacementMode::Hidden
        );
    }

    #[test]
    fn stabilizer_hides_from_compact_after_3000ms() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Compact);
        assert_eq!(
            stabilizer.update(10_000, PlacementMode::Hidden),
            PlacementMode::Compact
        );
        assert_eq!(
            stabilizer.update(12_999, PlacementMode::Hidden),
            PlacementMode::Compact
        );
        assert_eq!(
            stabilizer.update(13_000, PlacementMode::Hidden),
            PlacementMode::Hidden
        );
    }

    #[test]
    fn stabilizer_recovers_only_after_three_good_snapshots_spanning_10000ms() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Full);
        stabilizer.force(PlacementMode::Hidden);
        assert_eq!(
            stabilizer.update(0, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(5000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(9999, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(10_000, PlacementMode::Full),
            PlacementMode::Full
        );
    }

    #[test]
    fn stabilizer_requires_both_three_snapshots_and_ten_seconds() {
        // Contagem chega a 3 antes de 10 s: continua oculto até completar 10 s.
        let mut count_ok = PlacementStabilizer::new(PlacementMode::Hidden);
        assert_eq!(
            count_ok.update(0, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            count_ok.update(4000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            count_ok.update(8000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            count_ok.update(9999, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            count_ok.update(10_000, PlacementMode::Full),
            PlacementMode::Full
        );

        // Intervalo passa de 10 s com só 2 snapshots: continua oculto até o terceiro.
        let mut span_ok = PlacementStabilizer::new(PlacementMode::Hidden);
        assert_eq!(
            span_ok.update(0, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            span_ok.update(12_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            span_ok.update(12_001, PlacementMode::Full),
            PlacementMode::Full
        );
    }

    #[test]
    fn stabilizer_recovers_compact_when_compact_is_the_stable_candidate() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Hidden);
        assert_eq!(
            stabilizer.update(0, PlacementMode::Compact),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(5000, PlacementMode::Compact),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(10_000, PlacementMode::Compact),
            PlacementMode::Compact
        );
    }

    #[test]
    fn stabilizer_resets_on_any_break() {
        // Full em 0, Compact em 4000 muda o modo bom; a contagem recomeça do zero.
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Hidden);
        assert_eq!(
            stabilizer.update(0, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(4000, PlacementMode::Compact),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(9000, PlacementMode::Compact),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(12_000, PlacementMode::Compact),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(13_999, PlacementMode::Compact),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(14_000, PlacementMode::Compact),
            PlacementMode::Compact
        );

        // Hidden no meio de uma recuperação zera a sequência; Full recomeça com contagem 1.
        let mut broken = PlacementStabilizer::new(PlacementMode::Hidden);
        assert_eq!(
            broken.update(20_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            broken.update(25_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            broken.update(26_000, PlacementMode::Hidden),
            PlacementMode::Hidden
        );
        assert_eq!(
            broken.update(27_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            broken.update(30_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            broken.update(35_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            broken.update(36_999, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            broken.update(37_000, PlacementMode::Full),
            PlacementMode::Full
        );
    }

    #[test]
    fn stabilizer_hidden_candidate_must_be_continuous_when_visible() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Full);
        assert_eq!(
            stabilizer.update(10_000, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(12_000, PlacementMode::Hidden),
            PlacementMode::Full
        );
        // Snapshot visível quebra a sequência de Hidden e zera o relógio.
        assert_eq!(
            stabilizer.update(12_500, PlacementMode::Full),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(13_000, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(15_500, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(16_000, PlacementMode::Hidden),
            PlacementMode::Hidden
        );
    }

    #[test]
    fn stabilizer_alternating_candidates_do_not_flicker() {
        // Visível: Hidden intercalado com Full nunca completa 3 s contínuos.
        let mut visible = PlacementStabilizer::new(PlacementMode::Full);
        for step in 0..10u64 {
            let base = step * 4000;
            assert_eq!(
                visible.update(base, PlacementMode::Hidden),
                PlacementMode::Full
            );
            assert_eq!(
                visible.update(base + 2000, PlacementMode::Hidden),
                PlacementMode::Full
            );
            assert_eq!(
                visible.update(base + 3000, PlacementMode::Full),
                PlacementMode::Full
            );
        }
        assert_eq!(
            visible.update(40_000, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            visible.update(42_999, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            visible.update(43_000, PlacementMode::Hidden),
            PlacementMode::Hidden
        );

        // Oculto: alternar Full e Compact a cada 2 s por 38 s nunca recupera.
        let mut hidden = PlacementStabilizer::new(PlacementMode::Hidden);
        for step in 0..20u64 {
            let mode = if step % 2 == 0 {
                PlacementMode::Full
            } else {
                PlacementMode::Compact
            };
            assert_eq!(
                hidden.update(step * 2000, mode),
                PlacementMode::Hidden,
                "passo {step}"
            );
        }
    }

    #[test]
    fn stabilizer_force_hidden_is_immediate_and_does_not_recover() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Full);
        assert_eq!(
            stabilizer.update(0, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(2000, PlacementMode::Hidden),
            PlacementMode::Full
        );

        stabilizer.force(PlacementMode::Hidden);
        // Já está oculto: um snapshot visível isolado não traz a faixa de volta.
        assert_eq!(
            stabilizer.update(2500, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(6000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(12_499, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(12_500, PlacementMode::Full),
            PlacementMode::Full
        );

        let mut compact = PlacementStabilizer::new(PlacementMode::Compact);
        compact.force(PlacementMode::Hidden);
        assert_eq!(
            compact.update(0, PlacementMode::Compact),
            PlacementMode::Hidden
        );
    }

    #[test]
    fn stabilizer_force_clears_recovery_accumulators() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Hidden);
        assert_eq!(
            stabilizer.update(0, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(5000, PlacementMode::Full),
            PlacementMode::Hidden
        );

        stabilizer.force(PlacementMode::Hidden);
        assert_eq!(
            stabilizer.update(5001, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(10_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(15_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(15_001, PlacementMode::Full),
            PlacementMode::Full
        );
    }

    #[test]
    fn stabilizer_force_visible_is_immediate_and_clears_accumulators() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Hidden);
        assert_eq!(
            stabilizer.update(0, PlacementMode::Full),
            PlacementMode::Hidden
        );

        stabilizer.force(PlacementMode::Compact);
        assert_eq!(
            stabilizer.update(100, PlacementMode::Compact),
            PlacementMode::Compact
        );
        // O relógio de Hidden recomeça do zero depois do force.
        assert_eq!(
            stabilizer.update(200, PlacementMode::Hidden),
            PlacementMode::Compact
        );
        assert_eq!(
            stabilizer.update(3100, PlacementMode::Hidden),
            PlacementMode::Compact
        );
        assert_eq!(
            stabilizer.update(3200, PlacementMode::Hidden),
            PlacementMode::Hidden
        );
    }

    #[test]
    fn stabilizer_switches_between_full_and_compact_immediately() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Full);
        assert_eq!(
            stabilizer.update(0, PlacementMode::Compact),
            PlacementMode::Compact
        );
        assert_eq!(
            stabilizer.update(100, PlacementMode::Full),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(200, PlacementMode::Compact),
            PlacementMode::Compact
        );
        // A troca direta zera um candidato Hidden em andamento.
        assert_eq!(
            stabilizer.update(1000, PlacementMode::Hidden),
            PlacementMode::Compact
        );
        assert_eq!(
            stabilizer.update(3000, PlacementMode::Full),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(3500, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(6000, PlacementMode::Hidden),
            PlacementMode::Full
        );
        assert_eq!(
            stabilizer.update(6500, PlacementMode::Hidden),
            PlacementMode::Hidden
        );
    }

    #[test]
    fn stabilizer_tray_only_caller_reapplying_force_stays_hidden() {
        let mut stabilizer = PlacementStabilizer::new(PlacementMode::Full);
        for now in [0, 5000, 10_000, 15_000] {
            stabilizer.force(PlacementMode::Hidden);
            assert_eq!(
                stabilizer.update(now, PlacementMode::Hidden),
                PlacementMode::Hidden
            );
            // Mesmo que chegue um snapshot visível, o host em TrayOnly força Hidden de novo.
            stabilizer.force(PlacementMode::Hidden);
            assert_eq!(
                stabilizer.update(now, PlacementMode::Full),
                PlacementMode::Hidden
            );
            stabilizer.force(PlacementMode::Hidden);
        }

        // Ao soltar o forçamento, a histerese normal recomeça do zero.
        assert_eq!(
            stabilizer.update(20_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(25_000, PlacementMode::Full),
            PlacementMode::Hidden
        );
        assert_eq!(
            stabilizer.update(30_000, PlacementMode::Full),
            PlacementMode::Full
        );
    }
}
