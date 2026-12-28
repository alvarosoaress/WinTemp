//! Visão pura da faixa: texto de cada segmento, cores, opacidade, layout em pixels e
//! teste de posição (hit-test). Não chama o Windows nem o Direct2D.

use monitor_core::config::Language;
use monitor_core::domain::{
    HeatLevel, IconKind, IndicatorKind, IndicatorState, IndicatorView, PlacementMode, heat_level,
};

/// Altura da faixa em DIP.
pub const STRIP_HEIGHT_DIP: f32 = 32.0;
/// Margem horizontal externa da faixa, em DIP.
pub const STRIP_PADDING_X_DIP: f32 = 4.0;
/// Margem horizontal interna de cada segmento, em DIP.
pub const SEGMENT_PADDING_X_DIP: f32 = 6.0;
/// Lado do ícone vetorial, em DIP.
pub const ICON_SIZE_DIP: f32 = 16.0;
/// Espaço entre ícone e texto, em DIP.
pub const ICON_TEXT_GAP_DIP: f32 = 4.0;
/// Margem de cada lado de um separador, em DIP.
pub const SEPARATOR_MARGIN_DIP: f32 = 3.0;
/// Opacidade dos separadores.
pub const SEPARATOR_OPACITY: f32 = 0.35;
/// Raio da pílula de hover, em DIP.
pub const HOVER_RADIUS_DIP: f32 = 6.0;
/// Recuo horizontal da pílula de hover dentro do segmento, em DIP.
pub const HOVER_INSET_X_DIP: f32 = 1.0;
/// Recuo vertical da pílula de hover dentro da faixa, em DIP.
pub const HOVER_INSET_Y_DIP: f32 = 2.0;
/// Tamanho do texto dos segmentos, em DIP.
pub const FONT_SIZE_DIP: f32 = 13.0;
/// Tamanho do texto da dica, em DIP.
pub const TOOLTIP_FONT_SIZE_DIP: f32 = 12.0;
/// Opacidade de um indicador indisponível.
pub const UNAVAILABLE_OPACITY: f32 = 0.55;
/// Opacidade de um indicador em erro.
pub const ERROR_OPACITY: f32 = 0.55;
/// Opacidade de um indicador em carregamento.
pub const LOADING_OPACITY: f32 = 0.7;

/// Cor do texto na barra clara (`#1A1A1A`).
pub const TEXT_LIGHT: [u8; 3] = [0x1A, 0x1A, 0x1A];
/// Cor do texto na barra escura (`#FFFFFF`).
pub const TEXT_DARK: [u8; 3] = [0xFF, 0xFF, 0xFF];
/// Atenção na barra clara (`#9D5D00`).
pub const ATTENTION_LIGHT: [u8; 3] = [0x9D, 0x5D, 0x00];
/// Atenção na barra escura (`#FFB74D`).
pub const ATTENTION_DARK: [u8; 3] = [0xFF, 0xB7, 0x4D];
/// Perigo na barra clara (`#C42B1C`).
pub const DANGER_LIGHT: [u8; 3] = [0xC4, 0x2B, 0x1C];
/// Perigo na barra escura (`#FF6B5E`).
pub const DANGER_DARK: [u8; 3] = [0xFF, 0x6B, 0x5E];

/// Segmentos da faixa na ordem canônica.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StripModel {
    pub segments: Vec<IndicatorView>,
    /// Idioma dos rótulos e do menu de contexto da faixa.
    pub language: Language,
}

impl StripModel {
    /// Modelo com os segmentos informados.
    pub fn new(segments: Vec<IndicatorView>) -> Self {
        Self {
            segments,
            language: Language::default(),
        }
    }

    /// Modelo com segmentos e idioma explícitos.
    pub fn with_language(segments: Vec<IndicatorView>, language: Language) -> Self {
        Self { segments, language }
    }

    /// Modelo sem segmentos (válido; a faixa fica sem largura).
    pub fn empty() -> Self {
        Self {
            segments: Vec::new(),
            language: Language::default(),
        }
    }

    /// `true` se não há segmentos.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Segmento na posição `index`.
    pub fn segment(&self, index: usize) -> Option<&IndicatorView> {
        self.segments.get(index)
    }

    /// Tipo do indicador na posição `index`.
    pub fn kind_at(&self, index: usize) -> Option<IndicatorKind> {
        self.segments.get(index).map(|view| view.kind)
    }
}

/// Tema da barra de tarefas (`SystemUsesLightTheme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarTheme {
    Light,
    Dark,
}

impl BarTheme {
    /// Converte o valor de `SystemUsesLightTheme`.
    pub fn from_light(light: bool) -> Self {
        if light { Self::Light } else { Self::Dark }
    }

    /// `true` para barra clara.
    pub fn is_light(self) -> bool {
        self == Self::Light
    }
}

/// Cores da dica (tooltip) para um tema de barra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooltipColors {
    pub background: [u8; 4],
    pub border: [u8; 4],
    pub text: [u8; 4],
}

/// Layout de um segmento, em pixels físicos.
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentLayout {
    pub index: usize,
    pub kind: IndicatorKind,
    pub icon_kind: IconKind,
    /// Retângulo de teste de posição `[esquerda, topo, direita, base)`.
    pub rect: (i32, i32, i32, i32),
    /// Retângulo do ícone `[esquerda, topo, direita, base)`.
    pub icon: (i32, i32, i32, i32),
    /// Borda esquerda do texto, em pixels.
    pub text_x: i32,
    /// Retângulo da pílula de hover `[esquerda, topo, direita, base)`.
    pub pill: (i32, i32, i32, i32),
    pub text: String,
    pub state: IndicatorState,
    pub opacity: f32,
    pub heat: HeatLevel,
    /// Cor RGBA com alfa já multiplicado pela opacidade.
    pub rgba: [u8; 4],
}

/// Layout completo da faixa, em pixels físicos.
#[derive(Debug, Clone, PartialEq)]
pub struct StripLayout {
    pub mode: PlacementMode,
    pub theme: BarTheme,
    pub scale: f32,
    pub width: i32,
    pub height: i32,
    pub segments: Vec<SegmentLayout>,
    /// Centros (borda esquerda do pixel) dos separadores de 1 px.
    pub separators: Vec<i32>,
}

impl StripLayout {
    /// Segmento sob o ponto `(x, y)` em coordenadas de cliente da faixa.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        if y < 0 || y >= self.height || x < 0 || x >= self.width {
            return None;
        }
        self.segments
            .iter()
            .find(|segment| x >= segment.rect.0 && x < segment.rect.2)
            .map(|segment| segment.index)
    }

    /// Segmento na posição `index`.
    pub fn segment(&self, index: usize) -> Option<&SegmentLayout> {
        self.segments.get(index)
    }
}

/// Rótulo textual do indicador no modo completo (`None` para o clima).
pub fn label_for(kind: IndicatorKind) -> Option<&'static str> {
    match kind {
        IndicatorKind::Gpu => Some("GPU"),
        IndicatorKind::Cpu => Some("CPU"),
        IndicatorKind::Weather => None,
    }
}

/// Texto do segmento no modo completo: `GPU 45°`, `CPU 52°`, `28°`.
pub fn full_text(view: &IndicatorView) -> String {
    match label_for(view.kind) {
        Some(label) if view.text.is_empty() => label.to_owned(),
        Some(label) => format!("{label} {}", view.text),
        None => view.text.clone(),
    }
}

/// Texto do segmento no modo compacto: só o valor (`45°`, `28°`, `—`).
pub fn compact_text(view: &IndicatorView) -> String {
    view.text.clone()
}

/// Texto exibido para o modo pedido; `Hidden` não exibe texto.
pub fn segment_text(view: &IndicatorView, mode: PlacementMode) -> String {
    match mode {
        PlacementMode::Full => full_text(view),
        PlacementMode::Compact => compact_text(view),
        PlacementMode::Hidden => String::new(),
    }
}

/// Opacidade do segmento conforme o estado.
pub fn opacity_for(state: IndicatorState) -> f32 {
    match state {
        IndicatorState::Ok | IndicatorState::Stale => 1.0,
        IndicatorState::Unavailable => UNAVAILABLE_OPACITY,
        IndicatorState::Error => ERROR_OPACITY,
        IndicatorState::Loading => LOADING_OPACITY,
    }
}

/// Nível de calor do segmento, extraído do texto de temperatura.
pub fn heat_for(view: &IndicatorView) -> HeatLevel {
    if view.kind == IndicatorKind::Weather
        || !matches!(view.state, IndicatorState::Ok | IndicatorState::Stale)
    {
        return HeatLevel::Normal;
    }
    parse_temperature(&view.text)
        .map(heat_level)
        .unwrap_or(HeatLevel::Normal)
}

fn parse_temperature(text: &str) -> Option<f32> {
    let trimmed = text.trim();
    let number = trimmed.strip_suffix('°').unwrap_or(trimmed).trim();
    number.parse::<f32>().ok().filter(|value| value.is_finite())
}

/// Converte opacidade em alfa de 8 bits arredondado.
pub fn alpha_byte(opacity: f32) -> u8 {
    if !opacity.is_finite() {
        return 0;
    }
    (opacity.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Cor do texto/ícone do segmento, com a opacidade do estado.
pub fn segment_rgba(view: &IndicatorView, theme: BarTheme) -> [u8; 4] {
    let [r, g, b] = match heat_for(view) {
        HeatLevel::Normal => {
            if theme.is_light() {
                TEXT_LIGHT
            } else {
                TEXT_DARK
            }
        }
        HeatLevel::Warm => {
            if theme.is_light() {
                ATTENTION_LIGHT
            } else {
                ATTENTION_DARK
            }
        }
        HeatLevel::Hot => {
            if theme.is_light() {
                DANGER_LIGHT
            } else {
                DANGER_DARK
            }
        }
    };
    [r, g, b, alpha_byte(opacity_for(view.state))]
}

/// Cor de fundo da pílula de hover.
pub fn hover_rgba(theme: BarTheme) -> [u8; 4] {
    if theme.is_light() {
        [0, 0, 0, alpha_byte(0.07)]
    } else {
        [255, 255, 255, alpha_byte(0.10)]
    }
}

/// Cor dos separadores (35% de opacidade).
pub fn separator_rgba(theme: BarTheme) -> [u8; 4] {
    let [r, g, b] = if theme.is_light() {
        TEXT_LIGHT
    } else {
        TEXT_DARK
    };
    [r, g, b, alpha_byte(SEPARATOR_OPACITY)]
}

/// Cores da dica para o tema.
pub fn tooltip_colors(theme: BarTheme) -> TooltipColors {
    if theme.is_light() {
        TooltipColors {
            background: [0xF9, 0xF9, 0xF9, 255],
            border: [0xE5, 0xE5, 0xE5, 255],
            text: [0x1B, 0x1B, 0x1B, 255],
        }
    } else {
        TooltipColors {
            background: [0x2B, 0x2B, 0x2B, 255],
            border: [0x3D, 0x3D, 0x3D, 255],
            text: [0xFF, 0xFF, 0xFF, 255],
        }
    }
}

/// Converte RGBA em componente de cor do Direct2D (alfa reto, 0..1).
pub fn color_f(rgba: [u8; 4]) -> [f32; 4] {
    [
        f32::from(rgba[0]) / 255.0,
        f32::from(rgba[1]) / 255.0,
        f32::from(rgba[2]) / 255.0,
        f32::from(rgba[3]) / 255.0,
    ]
}

/// Normaliza a escala: valores inválidos ou não positivos viram 1.
pub fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Calcula o layout da faixa medindo textos com `measure_dip` (largura em DIP).
pub fn layout_with(
    model: &StripModel,
    mode: PlacementMode,
    theme: BarTheme,
    scale: f32,
    measure_dip: &dyn Fn(&str) -> f32,
) -> StripLayout {
    let scale = sanitize_scale(scale);
    let mut layout = StripLayout {
        mode,
        theme,
        scale,
        width: 0,
        height: 0,
        segments: Vec::new(),
        separators: Vec::new(),
    };
    if mode == PlacementMode::Hidden || model.segments.is_empty() {
        return layout;
    }

    let to_px = |dip: f32| -> i32 { (dip * scale).round() as i32 };
    let height = to_px(STRIP_HEIGHT_DIP).max(1);
    let icon_size = to_px(ICON_SIZE_DIP);
    let icon_top = (height - icon_size) / 2;
    let pill_height = to_px(STRIP_HEIGHT_DIP - 2.0 * HOVER_INSET_Y_DIP);
    let pill_top = (height - pill_height) / 2;
    let pill_inset = to_px(HOVER_INSET_X_DIP);

    let separator_gap_dip = 2.0 * SEPARATOR_MARGIN_DIP + 1.0 / scale;

    let mut cursor = STRIP_PADDING_X_DIP;
    let count = model.segments.len();
    layout.segments.reserve(count);
    for (index, view) in model.segments.iter().enumerate() {
        let has_icon = view.icon != IconKind::None;
        // Prefixo do segmento antes do texto: margem + ícone + espaço (ou só margem).
        let text_offset_dip = if has_icon {
            SEGMENT_PADDING_X_DIP + ICON_SIZE_DIP + ICON_TEXT_GAP_DIP
        } else {
            SEGMENT_PADDING_X_DIP
        };
        let text = segment_text(view, mode);
        let text_width_dip = if text.is_empty() {
            0.0
        } else {
            measure_dip(&text).max(0.0)
        };
        let segment_width_dip = text_offset_dip + text_width_dip + SEGMENT_PADDING_X_DIP;

        let left = to_px(cursor);
        let right = to_px(cursor + segment_width_dip);
        let icon_left = to_px(cursor + SEGMENT_PADDING_X_DIP);
        let icon = if has_icon {
            (
                icon_left,
                icon_top,
                icon_left + icon_size,
                icon_top + icon_size,
            )
        } else {
            (icon_left, icon_top, icon_left, icon_top)
        };
        let text_x = to_px(cursor + text_offset_dip);
        let pill_left = left + pill_inset;
        let pill_right = (right - pill_inset).max(pill_left);

        layout.segments.push(SegmentLayout {
            index,
            kind: view.kind,
            icon_kind: view.icon,
            rect: (left, 0, right, height),
            icon,
            text_x,
            pill: (pill_left, pill_top, pill_right, pill_top + pill_height),
            text,
            state: view.state,
            opacity: opacity_for(view.state),
            heat: heat_for(view),
            rgba: segment_rgba(view, theme),
        });

        cursor += segment_width_dip;
        if mode == PlacementMode::Full && index + 1 < count {
            layout.separators.push(to_px(cursor + SEPARATOR_MARGIN_DIP));
            cursor += separator_gap_dip;
        }
    }
    layout.width = to_px(cursor + STRIP_PADDING_X_DIP);
    layout.height = height;
    layout
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::domain::{
        HeatLevel, IconKind, IndicatorKind, IndicatorState, IndicatorView, PlacementMode,
        WeatherIcon,
    };

    fn gpu(text: &str, state: IndicatorState) -> IndicatorView {
        IndicatorView {
            kind: IndicatorKind::Gpu,
            icon: IconKind::Gpu,
            text: text.to_owned(),
            detail: format!("GPU {text}: detalhe"),
            state,
        }
    }

    fn cpu(text: &str, state: IndicatorState) -> IndicatorView {
        IndicatorView {
            kind: IndicatorKind::Cpu,
            icon: IconKind::Cpu,
            text: text.to_owned(),
            detail: format!("CPU {text}: detalhe"),
            state,
        }
    }

    fn weather(text: &str, state: IndicatorState) -> IndicatorView {
        IndicatorView {
            kind: IndicatorKind::Weather,
            icon: IconKind::Weather(WeatherIcon::ClearDay),
            text: text.to_owned(),
            detail: format!("Clima {text}"),
            state,
        }
    }

    fn model() -> StripModel {
        StripModel::new(vec![
            gpu("45°", IndicatorState::Ok),
            cpu("52°", IndicatorState::Ok),
            weather("28°", IndicatorState::Ok),
        ])
    }

    /// Medida falsa: 7 DIP por caractere.
    fn fake_measure(text: &str) -> f32 {
        text.chars().count() as f32 * 7.0
    }

    fn layout(model: &StripModel, mode: PlacementMode) -> StripLayout {
        layout_with(model, mode, BarTheme::Dark, 1.0, &fake_measure)
    }

    #[test]
    fn builds_full_and_compact_text_for_each_segment() {
        let model = model();
        let full: Vec<String> = model.segments.iter().map(full_text).collect();
        assert_eq!(full, vec!["GPU 45°", "CPU 52°", "28°"]);
        let compact: Vec<String> = model.segments.iter().map(compact_text).collect();
        assert_eq!(compact, vec!["45°", "52°", "28°"]);

        assert_eq!(label_for(IndicatorKind::Gpu), Some("GPU"));
        assert_eq!(label_for(IndicatorKind::Cpu), Some("CPU"));
        assert_eq!(label_for(IndicatorKind::Weather), None);

        assert_eq!(
            segment_text(&model.segments[0], PlacementMode::Full),
            "GPU 45°"
        );
        assert_eq!(
            segment_text(&model.segments[0], PlacementMode::Compact),
            "45°"
        );
        assert_eq!(segment_text(&model.segments[0], PlacementMode::Hidden), "");
    }

    #[test]
    fn unavailable_text_is_dash_and_label_stays_in_full_mode() {
        let g = gpu("—", IndicatorState::Unavailable);
        let c = cpu("—", IndicatorState::Unavailable);
        let w = weather("—", IndicatorState::Unavailable);
        assert_eq!(full_text(&g), "GPU —");
        assert_eq!(full_text(&c), "CPU —");
        assert_eq!(full_text(&w), "—");
        assert_eq!(compact_text(&g), "—");

        // Texto vazio não gera espaço sobrando.
        assert_eq!(full_text(&gpu("", IndicatorState::Loading)), "GPU");
    }

    #[test]
    fn empty_model_is_valid() {
        let empty = StripModel::empty();
        assert!(empty.is_empty());
        assert_eq!(empty.kind_at(0), None);
        for mode in [
            PlacementMode::Full,
            PlacementMode::Compact,
            PlacementMode::Hidden,
        ] {
            let layout = layout_with(&empty, mode, BarTheme::Light, 1.0, &fake_measure);
            assert_eq!(layout.width, 0);
            assert_eq!(layout.height, 0);
            assert!(layout.segments.is_empty());
            assert!(layout.separators.is_empty());
            assert_eq!(layout.hit_test(0, 0), None);
        }
    }

    #[test]
    fn full_layout_is_wider_than_compact_and_has_expected_geometry() {
        let model = model();
        let full = layout(&model, PlacementMode::Full);
        let compact = layout(&model, PlacementMode::Compact);

        assert!(full.width > compact.width);
        assert_eq!(full.height, 32);
        assert_eq!(compact.height, 32);

        // Full: 3 textos de 49/49/21 DIP → segmentos 81/81/53 DIP; 2 separadores de
        // (3+1+3) DIP; margens externas 8 DIP. Total 237 DIP = 237 px.
        assert_eq!(full.width, 237);
        assert_eq!(
            full.segments.iter().map(|s| s.rect).collect::<Vec<_>>(),
            vec![(4, 0, 85, 32), (92, 0, 173, 32), (180, 0, 233, 32)]
        );
        assert_eq!(full.separators, vec![88, 176]);
        assert_eq!(full.segments[0].icon, (10, 8, 26, 24));
        assert_eq!(full.segments[0].text_x, 30);
        assert_eq!(full.segments[0].pill, (5, 2, 84, 30));

        // Compact: sem rótulos e sem separadores: 8 + 53*3 = 167 px.
        assert_eq!(compact.width, 167);
        assert!(
            compact
                .segments
                .iter()
                .map(|s| s.text.clone())
                .eq(["45°", "52°", "28°"])
        );
        assert_eq!(
            compact.segments.iter().map(|s| s.rect).collect::<Vec<_>>(),
            vec![(4, 0, 57, 32), (57, 0, 110, 32), (110, 0, 163, 32)]
        );
        assert!(compact.separators.is_empty());
        assert_eq!(compact.segments[1].text_x, 83);
    }

    #[test]
    fn no_icon_removes_glyph_space_and_shrinks_segment() {
        let with_icon = StripModel::new(vec![gpu("45°", IndicatorState::Ok)]);
        let mut without_view = gpu("45°", IndicatorState::Ok);
        without_view.icon = IconKind::None;
        let without_icon = StripModel::new(vec![without_view]);

        let with = layout(&with_icon, PlacementMode::Full);
        let without = layout(&without_icon, PlacementMode::Full);
        assert_eq!(with.segments[0].rect, (4, 0, 85, 32));
        assert_eq!(without.segments[0].rect, (4, 0, 65, 32));
        assert_eq!(without.width, 69);
        assert_eq!(with.width - without.width, 20);
        let segment = &without.segments[0];
        assert_eq!(segment.icon.2 - segment.icon.0, 0);
        assert_eq!(segment.icon.3 - segment.icon.1, 0);
        assert_eq!(segment.text_x, 10);
        assert_eq!(segment.text, "GPU 45°");

        let compact_without = layout(&without_icon, PlacementMode::Compact);
        let compact_with = layout(&with_icon, PlacementMode::Compact);
        assert_eq!(compact_without.width, 41);
        assert_eq!(compact_with.width - compact_without.width, 20);
        assert_eq!(compact_without.segments[0].text_x, 10);
        assert_eq!(compact_without.segments[0].text, "45°");
    }

    #[test]
    fn mixed_none_icon_keeps_neighbors_geometry_and_hit_test() {
        let mut cpu_view = cpu("52°", IndicatorState::Ok);
        cpu_view.icon = IconKind::None;
        let mixed = StripModel::new(vec![
            gpu("45°", IndicatorState::Ok),
            cpu_view,
            weather("28°", IndicatorState::Ok),
        ]);
        let layout = layout(&mixed, PlacementMode::Full);
        assert_eq!(layout.width, 217);
        assert_eq!(
            layout.segments.iter().map(|s| s.rect).collect::<Vec<_>>(),
            vec![(4, 0, 85, 32), (92, 0, 153, 32), (160, 0, 213, 32)]
        );
        assert_eq!(layout.segments[1].icon.2 - layout.segments[1].icon.0, 0);
        assert_eq!(layout.segments[1].text_x, 98);
        assert_eq!(layout.separators, vec![88, 156]);
        assert_eq!(layout.hit_test(92, 16), Some(1));
        assert_eq!(layout.hit_test(152, 16), Some(1));
        assert_eq!(layout.hit_test(156, 16), None);
        assert_eq!(layout.hit_test(160, 16), Some(2));
    }

    #[test]
    fn alternate_icons_survive_layout() {
        let mut gpu_view = gpu("45°", IndicatorState::Ok);
        gpu_view.icon = IconKind::GpuFan;
        let mut cpu_view = cpu("52°", IndicatorState::Ok);
        cpu_view.icon = IconKind::CpuCircuit;
        let mixed = StripModel::new(vec![gpu_view, cpu_view]);
        let layout = layout(&mixed, PlacementMode::Full);
        assert_eq!(layout.segments[0].icon_kind, IconKind::GpuFan);
        assert_eq!(layout.segments[1].icon_kind, IconKind::CpuCircuit);
    }

    #[test]
    fn stale_keeps_width_and_unavailable_shrinks_but_keeps_minimum() {
        let ok = StripModel::new(vec![gpu("45°", IndicatorState::Ok)]);
        let stale = StripModel::new(vec![gpu("45°", IndicatorState::Stale)]);
        let unavailable = StripModel::new(vec![gpu("—", IndicatorState::Unavailable)]);
        let loading = StripModel::new(vec![gpu("—", IndicatorState::Loading)]);

        let ok_layout = layout(&ok, PlacementMode::Full);
        let stale_layout = layout(&stale, PlacementMode::Full);
        let unavailable_layout = layout(&unavailable, PlacementMode::Full);
        let loading_layout = layout(&loading, PlacementMode::Full);

        assert_eq!(ok_layout.width, stale_layout.width);
        assert_eq!(ok_layout.height, stale_layout.height);
        assert_eq!(ok_layout.segments[0].rect, stale_layout.segments[0].rect);

        // "GPU —" tem 5 caracteres = 35 DIP → 4+6+16+4+35+6+4 = 75 px. Mínimo estável:
        // continua maior que ícone + margens (4+6+16+6+4 = 36 px) e a altura não muda.
        assert_eq!(unavailable_layout.width, 75);
        assert_eq!(unavailable_layout.height, 32);
        assert!(unavailable_layout.width >= 36);
        assert_eq!(loading_layout.width, 75);
        assert_eq!(loading_layout.height, 32);
        assert_eq!(unavailable_layout.segments[0].icon, (10, 8, 26, 24));
    }

    #[test]
    fn state_controls_opacity_and_alpha() {
        assert_eq!(opacity_for(IndicatorState::Ok), 1.0);
        assert_eq!(opacity_for(IndicatorState::Stale), 1.0);
        assert_eq!(opacity_for(IndicatorState::Unavailable), 0.55);
        assert_eq!(opacity_for(IndicatorState::Error), 0.55);
        assert_eq!(opacity_for(IndicatorState::Loading), 0.7);
        assert_eq!(alpha_byte(1.0), 255);
        assert_eq!(alpha_byte(0.55), 140);
        assert_eq!(alpha_byte(0.7), 179);
        assert_eq!(alpha_byte(0.0), 0);
        assert_eq!(alpha_byte(5.0), 255);
        assert_eq!(alpha_byte(-1.0), 0);

        assert_eq!(
            segment_rgba(&gpu("45°", IndicatorState::Ok), BarTheme::Light),
            [0x1A, 0x1A, 0x1A, 255]
        );
        assert_eq!(
            segment_rgba(&gpu("45°", IndicatorState::Ok), BarTheme::Dark),
            [0xFF, 0xFF, 0xFF, 255]
        );
        assert_eq!(
            segment_rgba(&gpu("—", IndicatorState::Unavailable), BarTheme::Dark),
            [0xFF, 0xFF, 0xFF, 140]
        );
        assert_eq!(
            segment_rgba(&cpu("—", IndicatorState::Error), BarTheme::Light),
            [0x1A, 0x1A, 0x1A, 140]
        );
        let loading = layout(
            &StripModel::new(vec![gpu("—", IndicatorState::Loading)]),
            PlacementMode::Full,
        );
        assert_eq!(loading.segments[0].opacity, 0.7);
        assert_eq!(loading.segments[0].rgba[3], 179);
    }

    #[test]
    fn heat_colors_follow_80_and_90_thresholds() {
        assert_eq!(heat_for(&gpu("79°", IndicatorState::Ok)), HeatLevel::Normal);
        assert_eq!(heat_for(&gpu("80°", IndicatorState::Ok)), HeatLevel::Warm);
        assert_eq!(
            heat_for(&gpu("89°", IndicatorState::Stale)),
            HeatLevel::Warm
        );
        assert_eq!(heat_for(&cpu("90°", IndicatorState::Ok)), HeatLevel::Hot);
        assert_eq!(heat_for(&cpu("101°", IndicatorState::Ok)), HeatLevel::Hot);
        assert_eq!(
            heat_for(&gpu("—", IndicatorState::Unavailable)),
            HeatLevel::Normal
        );
        // Clima não é temperatura de hardware.
        assert_eq!(
            heat_for(&weather("99°", IndicatorState::Ok)),
            HeatLevel::Normal
        );
        // Estado indisponível nunca colore mesmo com texto numérico.
        assert_eq!(
            heat_for(&gpu("95°", IndicatorState::Unavailable)),
            HeatLevel::Normal
        );

        assert_eq!(
            segment_rgba(&gpu("80°", IndicatorState::Ok), BarTheme::Light),
            [0x9D, 0x5D, 0x00, 255]
        );
        assert_eq!(
            segment_rgba(&gpu("80°", IndicatorState::Ok), BarTheme::Dark),
            [0xFF, 0xB7, 0x4D, 255]
        );
        assert_eq!(
            segment_rgba(&cpu("90°", IndicatorState::Ok), BarTheme::Light),
            [0xC4, 0x2B, 0x1C, 255]
        );
        assert_eq!(
            segment_rgba(&cpu("90°", IndicatorState::Ok), BarTheme::Dark),
            [0xFF, 0x6B, 0x5E, 255]
        );

        let hot = layout(
            &StripModel::new(vec![cpu("92°", IndicatorState::Ok)]),
            PlacementMode::Compact,
        );
        assert_eq!(hot.segments[0].heat, HeatLevel::Hot);
        assert_eq!(hot.segments[0].rgba, [0xFF, 0x6B, 0x5E, 255]);
    }

    #[test]
    fn hover_separator_and_tooltip_colors_follow_theme() {
        assert_eq!(hover_rgba(BarTheme::Light), [0, 0, 0, 18]);
        assert_eq!(hover_rgba(BarTheme::Dark), [255, 255, 255, 26]);
        assert_eq!(separator_rgba(BarTheme::Light), [0x1A, 0x1A, 0x1A, 89]);
        assert_eq!(separator_rgba(BarTheme::Dark), [0xFF, 0xFF, 0xFF, 89]);

        let light = tooltip_colors(BarTheme::Light);
        assert_eq!(light.background, [0xF9, 0xF9, 0xF9, 255]);
        assert_eq!(light.text, [0x1B, 0x1B, 0x1B, 255]);
        let dark = tooltip_colors(BarTheme::Dark);
        assert_eq!(dark.background, [0x2B, 0x2B, 0x2B, 255]);
        assert_eq!(dark.text, [0xFF, 0xFF, 0xFF, 255]);
        assert_eq!(dark.border, [0x3D, 0x3D, 0x3D, 255]);

        assert_eq!(color_f([255, 128, 0, 255]), [1.0, 128.0 / 255.0, 0.0, 1.0]);
    }

    #[test]
    fn hit_test_maps_pixels_to_segments_and_ignores_gaps() {
        let full = layout(&model(), PlacementMode::Full);
        assert_eq!(full.hit_test(4, 0), Some(0));
        assert_eq!(full.hit_test(32, 16), Some(0));
        assert_eq!(full.hit_test(84, 31), Some(0));
        assert_eq!(full.hit_test(85, 16), None);
        assert_eq!(full.hit_test(88, 16), None);
        assert_eq!(full.hit_test(91, 16), None);
        assert_eq!(full.hit_test(92, 16), Some(1));
        assert_eq!(full.hit_test(173, 16), None);
        assert_eq!(full.hit_test(180, 16), Some(2));
        assert_eq!(full.hit_test(232, 16), Some(2));
        assert_eq!(full.hit_test(233, 16), None);
        assert_eq!(full.hit_test(3, 16), None);
        assert_eq!(full.hit_test(30, -1), None);
        assert_eq!(full.hit_test(30, 32), None);

        let compact = layout(&model(), PlacementMode::Compact);
        assert_eq!(compact.hit_test(4, 10), Some(0));
        assert_eq!(compact.hit_test(56, 10), Some(0));
        assert_eq!(compact.hit_test(57, 10), Some(1));
        assert_eq!(compact.hit_test(109, 10), Some(1));
        assert_eq!(compact.hit_test(110, 10), Some(2));
        assert_eq!(compact.hit_test(163, 10), None);
        assert_eq!(compact.segment(1).map(|s| s.kind), Some(IndicatorKind::Cpu));
        assert_eq!(compact.segment(3), None);
        assert_eq!(compact.segment(0).map(|s| s.icon_kind), Some(IconKind::Gpu));
        assert_eq!(
            compact.segment(2).map(|s| s.icon_kind),
            Some(IconKind::Weather(WeatherIcon::ClearDay))
        );
    }

    #[test]
    fn scale_scales_geometry_and_bad_scale_falls_back_to_one() {
        let model = StripModel::new(vec![
            gpu("45°", IndicatorState::Ok),
            weather("28°", IndicatorState::Ok),
        ]);
        let at_one = layout_with(
            &model,
            PlacementMode::Full,
            BarTheme::Light,
            1.0,
            &fake_measure,
        );
        // 8 + (12+16+4+49) + 7 + (12+16+4+21) = 8+81+7+53 = 149 px.
        assert_eq!(at_one.width, 149);

        let at_150 = layout_with(
            &model,
            PlacementMode::Full,
            BarTheme::Light,
            1.5,
            &fake_measure,
        );
        assert_eq!(at_150.height, 48);
        // 4+81+3 DIP + 1 px (0,667 DIP) + 3+53+4 DIP = 148,667 DIP; em pixels físicos o
        // separador continua com 1 px: 148,667 * 1,5 = 223 px.
        assert_eq!(at_150.width, 223);
        assert_eq!(at_150.segments[0].icon.1, 12);
        assert_eq!(at_150.segments[0].icon.3 - at_150.segments[0].icon.1, 24);
        let pill_h = at_150.segments[0].pill.3 - at_150.segments[0].pill.1;
        assert_eq!(pill_h, 42);
        assert_eq!(at_150.segments[0].pill.1, 3);

        // Escala inválida vira 1.0; a geometria precisa caber na largura.
        for bad in [0.0, -2.0, f32::NAN, f32::INFINITY] {
            let fallback = layout_with(
                &model,
                PlacementMode::Full,
                BarTheme::Light,
                bad,
                &fake_measure,
            );
            assert_eq!(fallback.scale, 1.0);
            assert_eq!(fallback.width, at_one.width);
            for segment in &fallback.segments {
                assert!(segment.rect.0 >= 0);
                assert!(segment.rect.2 <= fallback.width, "{segment:?}");
            }
        }
        assert_eq!(sanitize_scale(0.0), 1.0);
        assert_eq!(sanitize_scale(f32::NAN), 1.0);
        assert_eq!(sanitize_scale(1.25), 1.25);

        // Todos os segmentos ficam dentro da faixa em qualquer escala testada.
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let layout = layout_with(
                &model,
                PlacementMode::Full,
                BarTheme::Dark,
                scale,
                &fake_measure,
            );
            let mut last_right = 0;
            for segment in &layout.segments {
                assert!(segment.rect.0 >= last_right);
                assert!(segment.rect.2 <= layout.width);
                assert_eq!(
                    segment.icon.2 - segment.icon.0,
                    (16.0 * scale).round() as i32
                );
                let expected_inset = (6.0 * scale).round() as i32;
                assert!((segment.icon.0 - segment.rect.0 - expected_inset).abs() <= 1);
                last_right = segment.rect.2;
            }
        }
    }

    #[test]
    fn hidden_mode_has_no_layout() {
        let layout = layout_with(
            &model(),
            PlacementMode::Hidden,
            BarTheme::Dark,
            1.0,
            &fake_measure,
        );
        assert_eq!(layout.width, 0);
        assert_eq!(layout.height, 0);
        assert!(layout.segments.is_empty());
        assert!(layout.separators.is_empty());
        assert_eq!(layout.hit_test(10, 10), None);
    }

    #[test]
    fn layout_sizes_feed_place_on_live_and_brief_geometry() {
        use crate::platform::taskbar::placement::{Orientation, PlacementInput, Rect, Size, place};

        let model = model();
        let full_layout = layout(&model, PlacementMode::Full);
        let compact_layout = layout(&model, PlacementMode::Compact);
        let full = Size {
            width: full_layout.width,
            height: full_layout.height,
        };
        let compact = Size {
            width: compact_layout.width,
            height: compact_layout.height,
        };

        // Geometria medida nesta máquina (barra centralizada, vão de ~595 px).
        let live = PlacementInput {
            bar: Rect {
                left: 0,
                top: 0,
                right: 2560,
                bottom: 48,
            },
            tray_left: 2206,
            buttons_right: 1611,
            occupied: Vec::new(),
            orientation: Orientation::HorizontalBottom,
            snapshot_age_ms: 0,
        };
        let placed = place(&live, full, compact, 48, 1.0);
        assert_eq!(placed.mode, PlacementMode::Full);
        assert_eq!(placed.x, 2206 - 2 - full.width);
        assert_eq!(placed.y, (48 - 32) / 2);
        assert_eq!(placed.width, full.width);
        assert!(placed.x > live.buttons_right);

        // Vetor sintético do brief: cabe o completo com folga.
        let brief = PlacementInput {
            tray_left: 2142,
            buttons_right: 1413,
            ..live.clone()
        };
        let placed_brief = place(&brief, full, compact, 48, 1.0);
        assert_eq!(placed_brief.mode, PlacementMode::Full);
        assert_eq!(placed_brief.x, 2142 - 2 - full.width);

        // Vão apertado: cabe só o compacto (entre 2142-2-167=1973 e botões em 1980? não;
        // botões em 1960 → compacto em 1973 > 1960+6=1966 cabe; completo não cabe).
        let tight = PlacementInput {
            buttons_right: 1960,
            ..brief
        };
        let placed_tight = place(&tight, full, compact, 48, 1.0);
        assert_eq!(placed_tight.mode, PlacementMode::Compact);
        assert_eq!(placed_tight.x, 2142 - 2 - compact.width);
        assert_eq!(placed_tight.y, (48 - 32) / 2);
        assert!(placed_tight.x >= tight.buttons_right + 6);

        // Vão nenhum: oculto.
        let none = PlacementInput {
            buttons_right: 2100,
            ..tight
        };
        assert_eq!(
            place(&none, full, compact, 48, 1.0).mode,
            PlacementMode::Hidden
        );
    }
}
