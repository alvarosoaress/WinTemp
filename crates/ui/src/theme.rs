//! Paleta de cores do painel.
//!
//! Tokens da seção 6.1 do design. A cor de destaque do Windows é lida uma vez
//! (DWM) e ajustada até atingir contraste mínimo de 4,5:1 com o texto do botão.
//! Em Alto Contraste, as cores vêm de `GetSysColor`.

use std::sync::OnceLock;

use gpui::{Rgba, WindowAppearance, rgb};
use monitor_core::config::Theme;

/// Esquema de cores resolvido (após combinar `Theme` e aparência do Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    Light,
    Dark,
}

impl ColorScheme {
    pub fn from_theme_and_appearance(theme: Theme, appearance: WindowAppearance) -> Self {
        match theme {
            Theme::Light => Self::Light,
            Theme::Dark => Self::Dark,
            Theme::System => match appearance {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
                WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
            },
        }
    }
}

// Tokens exatos da seção 6.1.
const LIGHT_BACKGROUND: u32 = 0xF3F3F3;
const LIGHT_SURFACE: u32 = 0xFFFFFF;
const LIGHT_SURFACE_SECONDARY: u32 = 0xFAFAFA;
const LIGHT_BORDER: u32 = 0xE5E5E5;
const LIGHT_TEXT: u32 = 0x1B1B1B;
const LIGHT_TEXT_SECONDARY: u32 = 0x5D5D5D;
const LIGHT_ACCENT_FALLBACK: u32 = 0x0F6CBD;
const LIGHT_ATTENTION: u32 = 0x9D5D00;
const LIGHT_DANGER: u32 = 0xC42B1C;

const DARK_BACKGROUND: u32 = 0x202020;
const DARK_SURFACE: u32 = 0x2B2B2B;
const DARK_SURFACE_SECONDARY: u32 = 0x323232;
const DARK_BORDER: u32 = 0x3D3D3D;
const DARK_TEXT: u32 = 0xFFFFFF;
const DARK_TEXT_SECONDARY: u32 = 0xC8C8C8;
const DARK_ACCENT_FALLBACK: u32 = 0x60CDFF;
const DARK_ATTENTION: u32 = 0xFFB74D;
const DARK_DANGER: u32 = 0xFF6B5E;

/// Cores lidas de `GetSysColor` para o modo Alto Contraste (já em `0xRRGGBB`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemColors {
    pub window: u32,
    pub window_text: u32,
    pub highlight: u32,
    pub highlight_text: u32,
    pub button_face: u32,
    pub button_text: u32,
    pub gray_text: u32,
}

/// Paleta resolvida para uma janela.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub scheme: ColorScheme,
    pub background: Rgba,
    pub surface: Rgba,
    pub surface_secondary: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    /// Destaque legível sobre o fundo da janela (anel de foco, links, ícones).
    pub focus: Rgba,
    pub accent_hover: Rgba,
    pub accent_pressed: Rgba,
    pub attention: Rgba,
    pub danger: Rgba,
    pub danger_text: Rgba,
    pub is_high_contrast: bool,
}

impl Palette {
    /// Resolve tema configurado + aparência do Windows + Alto Contraste.
    pub fn resolve(theme: Theme, window_appearance: WindowAppearance, high_contrast: bool) -> Self {
        if high_contrast {
            return Self::high_contrast();
        }
        let scheme = ColorScheme::from_theme_and_appearance(theme, window_appearance);
        Self::for_scheme(scheme, system_accent_argb())
    }

    /// Paleta de um esquema com a cor de destaque do sistema (0 = fallback).
    pub fn for_scheme(scheme: ColorScheme, system_argb: u32) -> Self {
        let accent = accent_for_theme(system_argb, scheme);
        let accent_text = accent_text_for_scheme(scheme);
        match scheme {
            ColorScheme::Light => {
                let black = rgb(0x000000);
                let background = rgb(LIGHT_BACKGROUND);
                let surface = rgb(LIGHT_SURFACE);
                // O foco também é usado como texto/borda de botão primário focado sobre
                // `surface`; precisa de 4,5:1 contra o fundo e contra a superfície.
                let focus = ensure_contrast_on(accent, background, surface, black);
                Self {
                    scheme,
                    background,
                    surface,
                    surface_secondary: rgb(LIGHT_SURFACE_SECONDARY),
                    border: rgb(LIGHT_BORDER),
                    text: rgb(LIGHT_TEXT),
                    text_secondary: rgb(LIGHT_TEXT_SECONDARY),
                    accent,
                    accent_text,
                    focus,
                    accent_hover: mix(accent, black, 0.10),
                    accent_pressed: mix(accent, black, 0.20),
                    attention: rgb(LIGHT_ATTENTION),
                    danger: rgb(LIGHT_DANGER),
                    danger_text: rgb(0xFFFFFF),
                    is_high_contrast: false,
                }
            }
            ColorScheme::Dark => {
                let white = rgb(0xFFFFFF);
                let background = rgb(DARK_BACKGROUND);
                let surface = rgb(DARK_SURFACE);
                // `surface` (#2B2B2B) é mais clara que `background` (#202020) e é o caso
                // mais exigente no tema escuro (ex.: azul padrão do Windows #0078D4).
                let focus = ensure_contrast_on(accent, background, surface, white);
                Self {
                    scheme,
                    background,
                    surface,
                    surface_secondary: rgb(DARK_SURFACE_SECONDARY),
                    border: rgb(DARK_BORDER),
                    text: rgb(DARK_TEXT),
                    text_secondary: rgb(DARK_TEXT_SECONDARY),
                    accent,
                    accent_text,
                    focus,
                    accent_hover: mix(accent, white, 0.12),
                    accent_pressed: mix(accent, white, 0.22),
                    attention: rgb(DARK_ATTENTION),
                    danger: rgb(DARK_DANGER),
                    danger_text: rgb(0x000000),
                    is_high_contrast: false,
                }
            }
        }
    }

    /// Lê `SPI_GETHIGHCONTRAST` e, se ativo, monta a paleta com `GetSysColor`.
    pub fn high_contrast() -> Self {
        Self::high_contrast_from(system_colors())
    }

    /// Monta a paleta de Alto Contraste a partir de cores do sistema (pura para testes).
    pub fn high_contrast_from(colors: SystemColors) -> Self {
        let window = rgba_from_rgb(colors.window);
        let highlight = rgba_from_rgb(colors.highlight);
        let dark = relative_luminance(window) < 0.4;
        Self {
            scheme: if dark {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            },
            background: window,
            surface: window,
            surface_secondary: rgba_from_rgb(colors.button_face),
            border: rgba_from_rgb(colors.window_text),
            text: rgba_from_rgb(colors.window_text),
            text_secondary: rgba_from_rgb(colors.button_text),
            accent: highlight,
            accent_text: rgba_from_rgb(colors.highlight_text),
            focus: highlight,
            accent_hover: highlight,
            accent_pressed: highlight,
            attention: rgba_from_rgb(colors.window_text),
            danger: rgba_from_rgb(colors.window_text),
            danger_text: rgba_from_rgb(colors.highlight_text),
            is_high_contrast: true,
        }
    }

    pub fn is_dark(&self) -> bool {
        self.scheme == ColorScheme::Dark && !self.is_high_contrast
    }

    /// Fundo suave para avisos/realces com a cor de destaque.
    pub fn accent_soft(&self) -> Rgba {
        self.accent
            .alpha(if self.is_high_contrast { 0.0 } else { 0.12 })
    }

    /// Fundo suave para avisos de perigo.
    pub fn danger_soft(&self) -> Rgba {
        self.danger
            .alpha(if self.is_high_contrast { 0.0 } else { 0.10 })
    }

    /// Fundo de hover para superfícies clicáveis neutras.
    pub fn hover_soft(&self) -> Rgba {
        self.text
            .alpha(if self.is_high_contrast { 0.0 } else { 0.06 })
    }
}

/// Texto usado sobre a cor de destaque (botões primários).
pub fn accent_text_for_scheme(scheme: ColorScheme) -> Rgba {
    match scheme {
        ColorScheme::Light => rgb(0xFFFFFF),
        ColorScheme::Dark => rgb(0x000000),
    }
}

/// Ajusta a cor de destaque do Windows para contraste ≥ 4,5:1 com o texto do botão.
///
/// `system_argb` é `0xAARRGGBB`; só os canais RGB importam. Zero usa a queda do design.
pub fn accent_for_theme(system_argb: u32, scheme: ColorScheme) -> Rgba {
    let rgb_bits = system_argb & 0x00FF_FFFF;
    let base = if rgb_bits == 0 {
        rgb(match scheme {
            ColorScheme::Light => LIGHT_ACCENT_FALLBACK,
            ColorScheme::Dark => DARK_ACCENT_FALLBACK,
        })
    } else {
        rgba_from_rgb(rgb_bits)
    };
    let text = accent_text_for_scheme(scheme);
    let anchor = match scheme {
        ColorScheme::Light => rgb(0x000000),
        ColorScheme::Dark => rgb(0xFFFFFF),
    };
    ensure_contrast(base, text, anchor)
}

/// Mistura `color` em direção a `anchor` até atingir contraste ≥ 4,5:1 com `against`.
fn ensure_contrast(color: Rgba, against: Rgba, anchor: Rgba) -> Rgba {
    ensure_contrast_on(color, against, against, anchor)
}

/// Mistura `color` em direção a `anchor` até atingir contraste ≥ 4,5:1 contra
/// `against_a` e `against_b` ao mesmo tempo.
fn ensure_contrast_on(color: Rgba, against_a: Rgba, against_b: Rgba, anchor: Rgba) -> Rgba {
    let passes = |candidate: Rgba| {
        contrast_ratio(candidate, against_a) >= 4.5 && contrast_ratio(candidate, against_b) >= 4.5
    };
    if passes(color) {
        return color;
    }
    let mut low = 0.0f32;
    let mut high = 1.0f32;
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        if passes(mix(color, anchor, mid)) {
            high = mid;
        } else {
            low = mid;
        }
    }
    let adjusted = mix(color, anchor, high);
    if passes(adjusted) {
        adjusted
    } else {
        mix(color, anchor, (high + 0.01).min(1.0))
    }
}

/// Razão de contraste WCAG entre duas cores opacas.
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn relative_luminance(color: Rgba) -> f32 {
    fn linear(channel: f32) -> f32 {
        let c = channel.clamp(0.0, 1.0);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.0,
    }
}

fn rgba_from_rgb(bits: u32) -> Rgba {
    Rgba {
        r: ((bits >> 16) & 0xFF) as f32 / 255.0,
        g: ((bits >> 8) & 0xFF) as f32 / 255.0,
        b: (bits & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

fn cached_accent() -> u32 {
    static ACCENT: OnceLock<u32> = OnceLock::new();
    *ACCENT.get_or_init(query_system_accent)
}

fn system_accent_argb() -> u32 {
    cached_accent()
}

#[cfg(windows)]
fn query_system_accent() -> u32 {
    use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
    let mut color = 0u32;
    let mut opaque = windows::core::BOOL(0);
    let ok = unsafe { DwmGetColorizationColor(&mut color, &mut opaque) };
    if ok.is_ok() { color } else { 0 }
}

#[cfg(not(windows))]
fn query_system_accent() -> u32 {
    0
}

/// Diz se o Alto Contraste do Windows está ativo (`SPI_GETHIGHCONTRAST`).
#[cfg(windows)]
pub fn high_contrast_active() -> bool {
    use std::mem::size_of;
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut info = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&mut info as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && info.dwFlags.contains(HCF_HIGHCONTRASTON)
}

#[cfg(not(windows))]
pub fn high_contrast_active() -> bool {
    false
}

/// Cores do sistema via `GetSysColor`, já convertidas de `COLORREF` para `0xRRGGBB`.
#[cfg(windows)]
pub fn system_colors() -> SystemColors {
    use windows::Win32::Graphics::Gdi::{
        COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
        COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
    };
    fn rgb_from_colorref(value: u32) -> u32 {
        let r = value & 0xFF;
        let g = (value >> 8) & 0xFF;
        let b = (value >> 16) & 0xFF;
        (r << 16) | (g << 8) | b
    }
    unsafe {
        SystemColors {
            window: rgb_from_colorref(GetSysColor(COLOR_WINDOW)),
            window_text: rgb_from_colorref(GetSysColor(COLOR_WINDOWTEXT)),
            highlight: rgb_from_colorref(GetSysColor(COLOR_HIGHLIGHT)),
            highlight_text: rgb_from_colorref(GetSysColor(COLOR_HIGHLIGHTTEXT)),
            button_face: rgb_from_colorref(GetSysColor(COLOR_BTNFACE)),
            button_text: rgb_from_colorref(GetSysColor(COLOR_BTNTEXT)),
            gray_text: rgb_from_colorref(GetSysColor(COLOR_GRAYTEXT)),
        }
    }
}

#[cfg(not(windows))]
pub fn system_colors() -> SystemColors {
    SystemColors {
        window: 0x000000,
        window_text: 0xFFFFFF,
        highlight: 0x1AEBFF,
        highlight_text: 0x000000,
        button_face: 0x000000,
        button_text: 0xFFFFFF,
        gray_text: 0x808080,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(color: Rgba) -> u32 {
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
        (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
    }

    #[test]
    fn accent_contrast_is_at_least_4_5_for_light_and_dark() {
        for argb in [
            0x0000_0000,
            0x00FF_FFFF,
            0x00FF_FF00,
            0x00F2_F2F2,
            0x005A_5A5A,
            0x000F_6CBD,
            0x0060_CDFF,
            0xFF12_3456,
        ] {
            for scheme in [ColorScheme::Light, ColorScheme::Dark] {
                let accent = accent_for_theme(argb, scheme);
                let text = accent_text_for_scheme(scheme);
                let ratio = contrast_ratio(accent, text);
                assert!(
                    ratio >= 4.5,
                    "argb {argb:#010x} {scheme:?}: contraste {ratio:.2} < 4,5"
                );
                let palette = Palette::for_scheme(scheme, argb);
                let focus_ratio = contrast_ratio(palette.focus, palette.background);
                assert!(
                    focus_ratio >= 4.5,
                    "argb {argb:#010x} {scheme:?}: foco sobre fundo {focus_ratio:.2} < 4,5"
                );
                let surface_ratio = contrast_ratio(palette.focus, palette.surface);
                assert!(
                    surface_ratio >= 4.5,
                    "argb {argb:#010x} {scheme:?}: foco sobre superfície {surface_ratio:.2} < 4,5"
                );
            }
        }
    }

    #[test]
    fn focus_contrast_holds_on_background_and_surface_for_windows_and_common_accents() {
        // Azul padrão do Windows e acentos representativos (roxo, verde, vermelho).
        for argb in [
            0x0000_78D4,
            0xFF00_78D4,
            0x008B_5CF6,
            0x0022_C55E,
            0x00DC_2626,
            0x00F3_8BA8,
            0x0016_A34A,
            0x001E_88E5,
        ] {
            for scheme in [ColorScheme::Light, ColorScheme::Dark] {
                let palette = Palette::for_scheme(scheme, argb);
                let on_background = contrast_ratio(palette.focus, palette.background);
                let on_surface = contrast_ratio(palette.focus, palette.surface);
                assert!(
                    on_background >= 4.5 && on_surface >= 4.5,
                    "argb {argb:#010x} {scheme:?}: foco/fundo {on_background:.2}, foco/superfície {on_surface:.2}"
                );
                // O caso exato do botão primário focado (texto e borda sobre `surface`).
                let primary_label = contrast_ratio(palette.focus, palette.surface);
                assert!(
                    primary_label >= 4.5,
                    "argb {argb:#010x} {scheme:?}: rótulo primário focado {primary_label:.2}"
                );
            }
        }
        // O azul padrão do Windows no tema escuro precisa ser clareado para passar
        // sobre #2B2B2B (antes dava ~3,91:1).
        let dark = Palette::for_scheme(ColorScheme::Dark, 0x0000_78D4);
        assert!(contrast_ratio(dark.focus, dark.surface) >= 4.5);
        assert_eq!(hex(dark.accent), 0x0078D4);
    }

    #[test]
    fn high_contrast_uses_system_colors() {
        let colors = SystemColors {
            window: 0x0010_1010,
            window_text: 0x00FF_FF00,
            highlight: 0x0000_FF00,
            highlight_text: 0x0000_0000,
            button_face: 0x0020_2020,
            button_text: 0x00FF_FFFF,
            gray_text: 0x0080_8080,
        };
        let palette = Palette::high_contrast_from(colors);
        assert!(palette.is_high_contrast);
        assert_eq!(hex(palette.background), colors.window);
        assert_eq!(hex(palette.surface), colors.window);
        assert_eq!(hex(palette.surface_secondary), colors.button_face);
        assert_eq!(hex(palette.border), colors.window_text);
        assert_eq!(hex(palette.text), colors.window_text);
        assert_eq!(hex(palette.text_secondary), colors.button_text);
        assert_eq!(hex(palette.accent), colors.highlight);
        assert_eq!(hex(palette.accent_text), colors.highlight_text);
    }

    #[test]
    fn palette_tokens_match_design_hex_values() {
        let light = Palette::for_scheme(ColorScheme::Light, 0);
        assert_eq!(hex(light.background), 0xF3F3F3);
        assert_eq!(hex(light.surface), 0xFFFFFF);
        assert_eq!(hex(light.surface_secondary), 0xFAFAFA);
        assert_eq!(hex(light.border), 0xE5E5E5);
        assert_eq!(hex(light.text), 0x1B1B1B);
        assert_eq!(hex(light.text_secondary), 0x5D5D5D);
        assert_eq!(hex(light.accent), 0x0F6CBD);
        assert_eq!(hex(light.attention), 0x9D5D00);
        assert_eq!(hex(light.danger), 0xC42B1C);

        let dark = Palette::for_scheme(ColorScheme::Dark, 0);
        assert_eq!(hex(dark.background), 0x202020);
        assert_eq!(hex(dark.surface), 0x2B2B2B);
        assert_eq!(hex(dark.surface_secondary), 0x323232);
        assert_eq!(hex(dark.border), 0x3D3D3D);
        assert_eq!(hex(dark.text), 0xFFFFFF);
        assert_eq!(hex(dark.text_secondary), 0xC8C8C8);
        assert_eq!(hex(dark.accent), 0x60CDFF);
        assert_eq!(hex(dark.attention), 0xFFB74D);
        assert_eq!(hex(dark.danger), 0xFF6B5E);
    }

    #[test]
    fn resolve_honors_theme_and_window_appearance() {
        assert_eq!(
            Palette::resolve(Theme::Light, WindowAppearance::Dark, false).scheme,
            ColorScheme::Light
        );
        assert_eq!(
            Palette::resolve(Theme::Dark, WindowAppearance::Light, false).scheme,
            ColorScheme::Dark
        );
        assert_eq!(
            Palette::resolve(Theme::System, WindowAppearance::Dark, false).scheme,
            ColorScheme::Dark
        );
        assert_eq!(
            Palette::resolve(Theme::System, WindowAppearance::VibrantLight, false).scheme,
            ColorScheme::Light
        );
    }
}
