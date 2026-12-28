//! Ícones da bandeja: glifo do indicador + número em BGRA (32×32/48×48) e conversão
//! para `HICON` via `CreateDIBSection` + `CreateIconIndirect`.
//!
//! O desenho roda na thread de controle (apartamento STA), só quando o valor ou o
//! estado muda. O fundo é transparente e a cor segue o tema da barra.

use std::ffi::c_void;
use std::fmt;
use std::mem::size_of;

use monitor_core::domain::{HeatLevel, IndicatorView, UNAVAILABLE_TEXT, heat_level};
use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1Factory, ID2D1GeometrySink, ID2D1PathGeometry, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO};
use windows::core::{BOOL, PCWSTR};

use crate::render::icons::{self, IconPrimitive};
use crate::render::strip_view::{
    ATTENTION_DARK, ATTENTION_LIGHT, BarTheme, DANGER_DARK, DANGER_LIGHT, TEXT_DARK, TEXT_LIGHT,
    UNAVAILABLE_OPACITY, alpha_byte, segment_rgba,
};

const FONT_PREFERRED: &str = "Segoe UI Variable Text";
const FONT_FALLBACK: &str = "Segoe UI";

/// Ícone nativo criado por [`hicon_from_bgra`]; destruído no `Drop`.
#[derive(Debug)]
pub struct OwnedIcon {
    handle: HICON,
}

impl OwnedIcon {
    /// Handle bruto do ícone.
    pub fn handle(&self) -> HICON {
        self.handle
    }
}

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.handle.0.is_null() {
            unsafe {
                let _ = DestroyIcon(self.handle);
            }
            #[cfg(test)]
            DESTROY_COUNT.fetch_add(1, Ordering::SeqCst);
            self.handle = HICON(std::ptr::null_mut());
        }
    }
}

/// Erros de criação do `HICON`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayIconError {
    /// Buffer de pixels incompatível com o lado informado.
    InvalidPixels { size: u32, len: usize },
    /// Chamada Win32/Direct2D falhou.
    Windows(String),
}

impl fmt::Display for TrayIconError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPixels { size, len } => {
                write!(f, "buffer de {len} bytes inválido para ícone {size}×{size}")
            }
            Self::Windows(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for TrayIconError {}

impl From<windows::core::Error> for TrayIconError {
    fn from(error: windows::core::Error) -> Self {
        Self::Windows(error.to_string())
    }
}

#[cfg(test)]
pub(crate) static DESTROY_COUNT: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
use std::sync::atomic::Ordering;

/// Desenha glifo + número do indicador em BGRA pré-multiplicado (`size`×`size`×4).
pub fn render_numeric_icon(view: &IndicatorView, size: u32) -> Vec<u8> {
    let light = crate::platform::taskbar::host::system_uses_light_theme();
    render_numeric_icon_with_theme(view, size, light)
}

/// Versão determinística de [`render_numeric_icon`] com o tema da barra explícito.
pub(crate) fn render_numeric_icon_with_theme(
    view: &IndicatorView,
    size: u32,
    light_taskbar: bool,
) -> Vec<u8> {
    let theme = BarTheme::from_light(light_taskbar);
    let rgba = segment_rgba(view, theme);
    let glyph = icons::primitives(view.icon);
    let text = if view.text.trim().is_empty() {
        UNAVAILABLE_TEXT
    } else {
        view.text.trim()
    };
    render_glyph_and_text(&glyph, text, rgba, size)
}

/// Desenha o ícone único (termômetro + valor mais quente ou `—`) em BGRA.
pub fn render_single_icon(indicators: &[IndicatorView], size: u32) -> Vec<u8> {
    let light = crate::platform::taskbar::host::system_uses_light_theme();
    let theme = BarTheme::from_light(light);
    let text = single_value_text(indicators);
    let rgba = single_rgba(indicators, theme);
    render_glyph_and_text(&icons::thermometer_icon(), &text, rgba, size)
}

/// Texto do ícone único: maior temperatura entre os indicadores visíveis ou `—`.
pub fn single_value_text(indicators: &[IndicatorView]) -> String {
    let hottest = indicators
        .iter()
        .filter_map(|view| parse_temperature(&view.text))
        .filter(|value| value.is_finite())
        .fold(None::<f32>, |best, value| {
            Some(match best {
                Some(current) if current >= value => current,
                _ => value,
            })
        });
    match hottest {
        Some(value) => format_rounded(value),
        None => UNAVAILABLE_TEXT.to_string(),
    }
}

fn parse_temperature(text: &str) -> Option<f32> {
    let trimmed = text.trim();
    let number = trimmed.strip_suffix('°').unwrap_or(trimmed).trim();
    number.parse::<f32>().ok().filter(|value| value.is_finite())
}

fn format_rounded(value: f32) -> String {
    let rounded = value.round();
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{}°", rounded as i32)
}

fn single_rgba(indicators: &[IndicatorView], theme: BarTheme) -> [u8; 4] {
    let hottest = indicators
        .iter()
        .filter_map(|view| parse_temperature(&view.text))
        .filter(|value| value.is_finite())
        .fold(None::<f32>, |best, value| {
            Some(match best {
                Some(current) if current >= value => current,
                _ => value,
            })
        });
    let Some(value) = hottest else {
        let [r, g, b] = if theme.is_light() {
            TEXT_LIGHT
        } else {
            TEXT_DARK
        };
        return [r, g, b, alpha_byte(UNAVAILABLE_OPACITY)];
    };
    let [r, g, b] = match heat_level(value) {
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
    [r, g, b, 255]
}

/// Converte pixels BGRA (alfa reto ou pré-multiplicado) em `HICON`.
///
/// `pixels` precisa ter `size * size * 4` bytes. O DIB de cor é 32 bits top-down; a
/// máscara AND é toda zero (o canal alfa define a transparência). O `HICON` devolvido
/// é destruído no `Drop` de [`OwnedIcon`].
pub fn hicon_from_bgra(pixels: &[u8], size: u32) -> Result<OwnedIcon, TrayIconError> {
    let expected = (size as usize)
        .checked_mul(size as usize)
        .and_then(|count| count.checked_mul(4));
    if size == 0 || size > 256 || expected != Some(pixels.len()) {
        return Err(TrayIconError::InvalidPixels {
            size,
            len: pixels.len(),
        });
    }
    // CreateIconIndirect espera alfa reto; o Direct2D entrega BGRA pré-multiplicado.
    let mut straight = pixels.to_vec();
    for pixel in straight.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel[0] = 0;
            pixel[1] = 0;
            pixel[2] = 0;
        } else if alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }

    let hdc = unsafe { CreateCompatibleDC(None) };
    if hdc.is_invalid() {
        return Err(TrayIconError::Windows(
            "CreateCompatibleDC falhou ao criar ícone da bandeja".to_string(),
        ));
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [Default::default(); 1],
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let color =
        match unsafe { CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) } {
            Ok(bitmap) => bitmap,
            Err(error) => {
                unsafe {
                    let _ = DeleteDC(hdc);
                }
                return Err(error.into());
            }
        };
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(color.into());
            let _ = DeleteDC(hdc);
        }
        return Err(TrayIconError::Windows(
            "CreateDIBSection não devolveu bits para o ícone".to_string(),
        ));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(straight.as_ptr(), bits as *mut u8, straight.len());
    }

    // Máscara AND 1bpp zerada; cada linha é alinhada em WORD (16 bits).
    let mask_stride = size.div_ceil(16) * 2;
    let mask_bits = vec![0u8; (mask_stride * size) as usize];
    let mask = unsafe {
        CreateBitmap(
            size as i32,
            size as i32,
            1,
            1,
            Some(mask_bits.as_ptr() as *const c_void),
        )
    };
    if mask.0.is_null() {
        unsafe {
            let _ = DeleteObject(color.into());
            let _ = DeleteDC(hdc);
        }
        return Err(TrayIconError::Windows(
            "CreateBitmap falhou ao criar a máscara do ícone".to_string(),
        ));
    }

    let info = ICONINFO {
        fIcon: BOOL(1),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: color,
    };
    let hicon = unsafe { CreateIconIndirect(&info) };
    unsafe {
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        let _ = DeleteDC(hdc);
    }
    let handle = hicon.map_err(TrayIconError::from)?;
    if handle.0.is_null() {
        return Err(TrayIconError::Windows(
            "CreateIconIndirect devolveu handle nulo".to_string(),
        ));
    }
    Ok(OwnedIcon { handle })
}

enum RenderError {
    Windows(windows::core::Error),
}

impl From<windows::core::Error> for RenderError {
    fn from(error: windows::core::Error) -> Self {
        Self::Windows(error)
    }
}

struct ComGuard;

impl ComGuard {
    fn init() -> Option<Self> {
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        result.is_ok().then_some(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn render_glyph_and_text(glyph: &[IconPrimitive], text: &str, rgba: [u8; 4], size: u32) -> Vec<u8> {
    if size == 0 || size > 256 {
        return Vec::new();
    }
    let expected = (size as usize) * (size as usize) * 4;
    // `_com` é declarado primeiro para ser solto por último (depois dos objetos D2D/DWrite).
    let _com = ComGuard::init();
    match render_pixels(glyph, text, rgba, size) {
        Ok(pixels) if pixels.len() == expected => pixels,
        Ok(short) => {
            crate::debug_log(&format!(
                "bandeja: render do ícone devolveu {} bytes (esperado {expected})",
                short.len()
            ));
            vec![0u8; expected]
        }
        Err(RenderError::Windows(error)) => {
            crate::debug_log(&format!("bandeja: falha ao desenhar ícone: {error}"));
            vec![0u8; expected]
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn font_exists(factory: &IDWriteFactory, family: &str) -> bool {
    let mut collection = None;
    if unsafe { factory.GetSystemFontCollection(&mut collection, false) }.is_err() {
        return false;
    }
    let Some(collection) = collection else {
        return false;
    };
    let name = wide(family);
    let mut index = 0u32;
    let mut exists = BOOL(0);
    unsafe { collection.FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut exists) }.is_ok()
        && exists.as_bool()
}

fn pick_font_family(factory: &IDWriteFactory) -> &'static str {
    if font_exists(factory, FONT_PREFERRED) {
        FONT_PREFERRED
    } else {
        FONT_FALLBACK
    }
}

fn make_text_format(
    factory: &IDWriteFactory,
    family: &str,
    size: f32,
    weight: DWRITE_FONT_WEIGHT,
) -> windows::core::Result<IDWriteTextFormat> {
    let family_wide = wide(family);
    let locale_wide = wide("pt-BR");
    let format = unsafe {
        factory.CreateTextFormat(
            PCWSTR(family_wide.as_ptr()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            PCWSTR(locale_wide.as_ptr()),
        )
    }?;
    unsafe {
        let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
        let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    }
    Ok(format)
}

fn make_layout(
    dwrite: &IDWriteFactory,
    text: &str,
    format: &IDWriteTextFormat,
) -> windows::core::Result<IDWriteTextLayout> {
    let units: Vec<u16> = text.encode_utf16().collect();
    unsafe { dwrite.CreateTextLayout(&units, format, 4096.0, 256.0) }
}

struct Surface {
    hdc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
}

impl Surface {
    fn new(size: u32) -> windows::core::Result<Self> {
        let hdc = unsafe { CreateCompatibleDC(None) };
        if hdc.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default(); 1],
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = match unsafe {
            CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        } {
            Ok(bitmap) => bitmap,
            Err(error) => {
                unsafe {
                    let _ = DeleteDC(hdc);
                }
                return Err(error);
            }
        };
        let previous = unsafe { SelectObject(hdc, bitmap.into()) };
        Ok(Self {
            hdc,
            bitmap,
            previous,
            bits: bits as *mut u8,
        })
    }

    fn pixels(&self, size: u32) -> Vec<u8> {
        if self.bits.is_null() {
            return Vec::new();
        }
        let len = (size as usize) * (size as usize) * 4;
        unsafe { std::slice::from_raw_parts(self.bits, len) }.to_vec()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.hdc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.hdc);
        }
    }
}

fn render_pixels(
    glyph: &[IconPrimitive],
    text: &str,
    rgba: [u8; 4],
    size: u32,
) -> Result<Vec<u8>, RenderError> {
    let d2d: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }?;
    let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }?;
    let family = pick_font_family(&dwrite);

    let surface = Surface::new(size)?;
    // SOFTWARE (WARP) evita o driver D3D11 da GPU no processo principal.
    let properties = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    let target = unsafe { d2d.CreateDCRenderTarget(&properties) }?;
    let rect = RECT {
        left: 0,
        top: 0,
        right: size as i32,
        bottom: size as i32,
    };
    unsafe {
        target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        target.BindDC(surface.hdc, &rect)?;
    }

    let size_f = size as f32;
    let has_glyph = !glyph.is_empty();
    let glyph_side = (size_f * 0.34).max(6.0);
    let glyph_scale = glyph_side / 16.0;

    // Texto: começa com metade do lado; sem glifo, usa fonte maior. Encolhe se não couber.
    let mut font_size = if has_glyph {
        size_f * 0.50
    } else {
        size_f * 0.62
    };
    let format = make_text_format(&dwrite, family, font_size, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
    let mut layout = make_layout(&dwrite, text, &format)?;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe { layout.GetMetrics(&mut metrics)? };
    if metrics.width > size_f - 2.0 && metrics.width > 0.0 {
        font_size *= (size_f - 2.0) / metrics.width;
        let shrunk = make_text_format(&dwrite, family, font_size, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        layout = make_layout(&dwrite, text, &shrunk)?;
        metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics)? };
    }

    let [r, g, b, a] = crate::render::strip_view::color_f(rgba);
    unsafe {
        target.BeginDraw();
        let clear = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        target.Clear(Some(&clear));
        let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)?;

        let identity = Matrix3x2::identity();
        if has_glyph {
            let glyph_transform = Matrix3x2 {
                m11: glyph_scale,
                m12: 0.0,
                m21: 0.0,
                m22: glyph_scale,
                m31: 2.0,
                m32: 2.0,
            };
            target.SetTransform(&glyph_transform);
            for shape in glyph {
                draw_shape(&target, &d2d, shape, &brush)?;
            }
            target.SetTransform(&identity);
        }

        let x = (size_f - metrics.width) / 2.0 - metrics.left;
        let center_y = if has_glyph {
            size_f * 0.70
        } else {
            size_f * 0.50
        };
        let y = center_y - metrics.height / 2.0 - metrics.top;
        target.DrawTextLayout(
            Vector2 { x, y },
            &layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        target.EndDraw(None, None)?;
    }
    Ok(surface.pixels(size))
}

fn vector(point: (f32, f32)) -> Vector2 {
    Vector2 {
        x: point.0,
        y: point.1,
    }
}

fn arc(to: (f32, f32), radius: f32) -> D2D1_ARC_SEGMENT {
    D2D1_ARC_SEGMENT {
        point: vector(to),
        size: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_F {
            width: radius,
            height: radius,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: D2D1_ARC_SIZE_SMALL,
    }
}

unsafe fn draw_shape(
    target: &ID2D1RenderTarget,
    factory: &ID2D1Factory,
    shape: &IconPrimitive,
    brush: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    unsafe {
        let geometry: ID2D1PathGeometry = factory.CreatePathGeometry()?;
        let sink: ID2D1GeometrySink = geometry.Open()?;
        let (filled, stroke_width) = build_path(&sink, shape);
        sink.Close()?;
        if filled {
            target.FillGeometry(&geometry, brush, None);
        } else {
            target.DrawGeometry(&geometry, brush, stroke_width, None);
        }
        Ok(())
    }
}

fn closed_figure(filled: bool) -> D2D1_FIGURE_BEGIN {
    if filled {
        D2D1_FIGURE_BEGIN_FILLED
    } else {
        D2D1_FIGURE_BEGIN_HOLLOW
    }
}

fn build_path(sink: &ID2D1GeometrySink, shape: &IconPrimitive) -> (bool, f32) {
    unsafe {
        match shape {
            IconPrimitive::Line { from, to, width } => {
                sink.BeginFigure(vector(*from), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(vector(*to));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                (false, *width)
            }
            IconPrimitive::Circle {
                center,
                radius,
                filled,
                width,
            } => {
                let (cx, cy) = *center;
                let r = *radius;
                sink.BeginFigure(vector((cx + r, cy)), closed_figure(*filled));
                sink.AddArc(&arc((cx, cy + r), r));
                sink.AddArc(&arc((cx - r, cy), r));
                sink.AddArc(&arc((cx, cy - r), r));
                sink.AddArc(&arc((cx + r, cy), r));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                (*filled, *width)
            }
            IconPrimitive::RoundedRect {
                rect,
                radius,
                filled,
                width,
            } => {
                let (left, top, right, bottom) = *rect;
                let r = radius
                    .min((right - left) / 2.0)
                    .min((bottom - top) / 2.0)
                    .max(0.0);
                if r <= 0.01 {
                    sink.BeginFigure(vector((left, top)), closed_figure(*filled));
                    sink.AddLine(vector((right, top)));
                    sink.AddLine(vector((right, bottom)));
                    sink.AddLine(vector((left, bottom)));
                } else {
                    sink.BeginFigure(vector((left + r, top)), closed_figure(*filled));
                    sink.AddLine(vector((right - r, top)));
                    sink.AddArc(&arc((right, top + r), r));
                    sink.AddLine(vector((right, bottom - r)));
                    sink.AddArc(&arc((right - r, bottom), r));
                    sink.AddLine(vector((left + r, bottom)));
                    sink.AddArc(&arc((left, bottom - r), r));
                    sink.AddLine(vector((left, top + r)));
                    sink.AddArc(&arc((left + r, top), r));
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                (*filled, *width)
            }
            IconPrimitive::Path {
                points,
                closed,
                filled,
                width,
            } => {
                let Some((first, rest)) = points.split_first() else {
                    return (false, 0.0);
                };
                sink.BeginFigure(vector(*first), closed_figure(*filled && *closed));
                for point in rest {
                    sink.AddLine(vector(*point));
                }
                sink.EndFigure(if *closed {
                    D2D1_FIGURE_END_CLOSED
                } else {
                    D2D1_FIGURE_END_OPEN
                });
                (*filled && *closed, *width)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::domain::{IconKind, IndicatorKind, IndicatorState, WeatherIcon};

    fn gpu_view() -> IndicatorView {
        IndicatorView {
            kind: IndicatorKind::Gpu,
            icon: IconKind::Gpu,
            text: "45°".to_string(),
            detail: "GPU 45 °C".to_string(),
            state: IndicatorState::Ok,
        }
    }

    fn cpu_view() -> IndicatorView {
        IndicatorView {
            kind: IndicatorKind::Cpu,
            icon: IconKind::Cpu,
            text: "52°".to_string(),
            detail: "CPU 52 °C".to_string(),
            state: IndicatorState::Ok,
        }
    }

    fn weather_view() -> IndicatorView {
        IndicatorView {
            kind: IndicatorKind::Weather,
            icon: IconKind::Weather(WeatherIcon::ClearDay),
            text: "28°".to_string(),
            detail: "Céu limpo · 28 °C".to_string(),
            state: IndicatorState::Ok,
        }
    }

    fn unavailable_cpu() -> IndicatorView {
        IndicatorView {
            kind: IndicatorKind::Cpu,
            icon: IconKind::Cpu,
            text: "—".to_string(),
            detail: "Auxiliar não instalado".to_string(),
            state: IndicatorState::Unavailable,
        }
    }

    fn all_views() -> Vec<IndicatorView> {
        vec![gpu_view(), cpu_view(), weather_view()]
    }

    fn alpha_nonzero(pixels: &[u8]) -> bool {
        pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0)
    }

    #[test]
    fn numeric_icon_has_expected_size_and_nonempty_pixels() {
        for size in [32u32, 48] {
            let expected = (size * size * 4) as usize;
            for (name, view) in [
                ("gpu", gpu_view()),
                ("cpu", cpu_view()),
                ("weather", weather_view()),
                ("unavailable", unavailable_cpu()),
            ] {
                let pixels = render_numeric_icon_with_theme(&view, size, false);
                assert_eq!(pixels.len(), expected, "{name} {size}");
                assert!(alpha_nonzero(&pixels), "{name} {size} sem pixels visíveis");
            }
        }
        let pixels = render_numeric_icon(&gpu_view(), 32);
        assert_eq!(pixels.len(), 4096);
        assert!(alpha_nonzero(&pixels));
    }

    #[test]
    fn single_icon_has_expected_size_and_nonempty_pixels() {
        let views = all_views();
        for size in [32u32, 48] {
            let expected = (size * size * 4) as usize;
            let pixels = render_single_icon(&views, size);
            assert_eq!(pixels.len(), expected, "{size}");
            assert!(alpha_nonzero(&pixels), "{size}");
        }
        let pixels = render_single_icon(&views, 32);
        assert_eq!(pixels.len(), 4096);

        // Sem indicadores visíveis o ícone único ainda desenha o termômetro e "—".
        let empty = render_single_icon(&[], 32);
        assert_eq!(empty.len(), 4096);
        assert!(alpha_nonzero(&empty));
    }

    #[test]
    fn single_value_picks_hottest_or_dash() {
        assert_eq!(single_value_text(&all_views()), "52°");
        assert_eq!(single_value_text(&[weather_view(), gpu_view()]), "45°");
        assert_eq!(single_value_text(&[]), "—");
        assert_eq!(single_value_text(&[unavailable_cpu()]), "—");
        // Texto inválido não inventa valor.
        let mut broken = gpu_view();
        broken.text = "—".to_string();
        assert_eq!(single_value_text(&[broken]), "—");
        // Negativos entram na comparação.
        let mut cold = gpu_view();
        cold.text = "-5°".to_string();
        assert_eq!(single_value_text(&[cold, weather_view()]), "28°");
    }

    #[test]
    fn hicon_rejects_invalid_pixel_buffers() {
        assert!(matches!(
            hicon_from_bgra(&[0u8; 10], 32),
            Err(TrayIconError::InvalidPixels { size: 32, len: 10 })
        ));
        assert!(matches!(
            hicon_from_bgra(&[], 0),
            Err(TrayIconError::InvalidPixels { size: 0, len: 0 })
        ));
    }

    #[test]
    fn hicon_from_bgra_returns_non_null_and_is_destroyed_on_drop() {
        let pixels = render_numeric_icon_with_theme(&gpu_view(), 32, false);
        let before = DESTROY_COUNT.load(Ordering::SeqCst);
        let icon = hicon_from_bgra(&pixels, 32).expect("HICON");
        assert!(!icon.handle().0.is_null(), "handle não nulo");
        assert_eq!(DESTROY_COUNT.load(Ordering::SeqCst), before);
        drop(icon);
        assert_eq!(DESTROY_COUNT.load(Ordering::SeqCst), before + 1);
    }

    #[test]
    fn none_icon_numeric_centers_text_without_glyph() {
        let mut view = gpu_view();
        view.icon = IconKind::None;
        let pixels = render_numeric_icon_with_theme(&view, 32, false);
        assert_eq!(pixels.len(), 4096);
        let mut min_y = 32u32;
        let mut max_y = 0u32;
        let mut visible = 0usize;
        for y in 0..32u32 {
            for x in 0..32u32 {
                if pixels[((y * 32 + x) * 4 + 3) as usize] > 32 {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    visible += 1;
                }
            }
        }
        assert!(visible > 20, "texto sem glifo deve ter pixels visíveis");
        let center = (min_y + max_y) as f32 / 2.0;
        assert!(
            (center - 15.5).abs() <= 2.0,
            "centro vertical {center} (min {min_y}, max {max_y})"
        );
    }

    #[test]
    fn unavailable_icon_still_renders_visible_alpha() {
        let pixels = render_numeric_icon_with_theme(&unavailable_cpu(), 32, true);
        assert_eq!(pixels.len(), 4096);
        assert!(alpha_nonzero(&pixels));
        // Fundo transparente: nem todo pixel é opaco.
        assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0));
    }
}
