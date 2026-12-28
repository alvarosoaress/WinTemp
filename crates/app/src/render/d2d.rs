//! Renderização Direct2D/DirectWrite da faixa e da dica.
//!
//! A faixa é desenhada em um DIB de 32 bits top-down (BGRA pré-multiplicado) com
//! `ID2D1DCRenderTarget`, e o DIB é publicado com `UpdateLayeredWindow` pela janela
//! (`strip.rs`). Tudo roda na thread da barra: a fábrica Direct2D, a fábrica DirectWrite,
//! o formato de texto e o render target são criados uma vez e reaproveitados.

use std::ffi::c_void;
use std::mem::size_of;

use monitor_core::domain::{IconKind, PlacementMode};
use windows::Foundation::Numerics::{Matrix3x2, Vector2};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory,
    ID2D1DCRenderTarget, ID2D1Factory, ID2D1GeometrySink, ID2D1PathGeometry, ID2D1RenderTarget,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
    IDWriteTextLayout, IDWriteTypography,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{BOOL, PCWSTR};

use crate::platform::taskbar::placement::Size;
use crate::render::icons::{self, IconPrimitive};
use crate::render::strip_view::{
    BarTheme, FONT_SIZE_DIP, HOVER_RADIUS_DIP, SegmentLayout, StripLayout, StripModel,
    TOOLTIP_FONT_SIZE_DIP, color_f, hover_rgba, layout_with, sanitize_scale, separator_rgba,
    tooltip_colors,
};

const FONT_PREFERRED: &str = "Segoe UI Variable Text";
const FONT_FALLBACK: &str = "Segoe UI";
const TOOLTIP_MAX_TEXT_DIP: f32 = 420.0;
const TOOLTIP_PAD_X_DIP: f32 = 8.0;
const TOOLTIP_PAD_Y_DIP: f32 = 5.0;
const SEPARATOR_INSET_Y_DIP: f32 = 6.0;
const LAYOUT_MAX_WIDTH_DIP: f32 = 4096.0;
const LAYOUT_MAX_HEIGHT_DIP: f32 = 128.0;

/// Inicialização COM da thread da barra (apartamento single-threaded).
struct ComApartment;

impl ComApartment {
    fn init() -> windows::core::Result<Self> {
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result.is_ok() {
            Ok(Self)
        } else {
            Err(windows::core::Error::from_hresult(result))
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

/// Superfície DIB top-down de 32 bits e o render target Direct2D ligado a ela.
struct DibTarget {
    width: i32,
    height: i32,
    hdc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    target: Option<ID2D1DCRenderTarget>,
}

impl DibTarget {
    fn new(factory: &ID2D1Factory, width: i32, height: i32) -> windows::core::Result<Self> {
        let hdc = unsafe { CreateCompatibleDC(None) };
        if hdc.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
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
        // SOFTWARE usa o rasterizador WARP e evita carregar o driver D3D11 da GPU
        // (nvwgf2umx etc., ~50 MB) no processo principal.
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 0.0,
            dpiY: 0.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let target = match unsafe { factory.CreateDCRenderTarget(&properties) } {
            Ok(target) => target,
            Err(error) => {
                unsafe {
                    SelectObject(hdc, previous);
                    let _ = DeleteObject(bitmap.into());
                    let _ = DeleteDC(hdc);
                }
                return Err(error);
            }
        };
        unsafe {
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        Ok(Self {
            width,
            height,
            hdc,
            bitmap,
            previous,
            bits: bits as *mut u8,
            target: Some(target),
        })
    }

    /// Dá alfa pré-multiplicado 1 aos pixels ainda transparentes dentro dos retângulos
    /// clicáveis dos segmentos (fora do preenchimento e dos vãos).
    fn fill_hit_alpha(&self, segments: &[SegmentLayout]) {
        if self.bits.is_null() || self.width <= 0 || self.height <= 0 {
            return;
        }
        let len = (self.width as usize) * (self.height as usize) * 4;
        // SAFETY: `bits` aponta para o DIB de `width * height * 4` bytes e o render
        // target já terminou o desenho (`EndDraw`); nada mais o acessa durante a escrita.
        let bytes = unsafe { std::slice::from_raw_parts_mut(self.bits, len) };
        fill_segment_hit_alpha(bytes, self.width, self.height, segments);
    }

    fn bind(&self, scale: f32) -> windows::core::Result<()> {
        let rect = RECT {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        };
        let Some(target) = &self.target else {
            return Err(windows::core::Error::from_thread());
        };
        unsafe {
            target.SetDpi(96.0 * scale, 96.0 * scale);
            target.BindDC(self.hdc, &rect)
        }
    }
}

impl Drop for DibTarget {
    fn drop(&mut self) {
        // Solta o render target antes de desfazer o bitmap e o DC.
        let _ = self.target.take();
        unsafe {
            SelectObject(self.hdc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.hdc);
        }
    }
}

/// Renderizador Direct2D/DirectWrite da faixa e da dica.
///
/// Uso preso à thread que o criou (apartamento COM próprio). O campo `_com` é o
/// último para que o `CoUninitialize` aconteça depois dos objetos COM.
pub struct StripRender {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    text_format: IDWriteTextFormat,
    tooltip_format: IDWriteTextFormat,
    typography: Option<IDWriteTypography>,
    font_family: &'static str,
    target: Option<DibTarget>,
    layout: Option<StripLayout>,
    _com: ComApartment,
}

impl StripRender {
    /// Cria fábricas, formatos de texto e inicializa COM na thread atual.
    pub fn new() -> windows::core::Result<Self> {
        let com = ComApartment::init()?;
        let d2d: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }?;
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }?;
        let font_family = pick_font_family(&dwrite);
        let text_format = make_text_format(
            &dwrite,
            font_family,
            FONT_SIZE_DIP,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
        )?;
        let tooltip_format = make_text_format(
            &dwrite,
            font_family,
            TOOLTIP_FONT_SIZE_DIP,
            DWRITE_FONT_WEIGHT_NORMAL,
        )?;
        let typography = unsafe { dwrite.CreateTypography() }
            .ok()
            .and_then(|typography| {
                let feature = DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                };
                unsafe { typography.AddFontFeature(feature) }
                    .ok()
                    .map(|()| typography)
            });
        Ok(Self {
            d2d,
            dwrite,
            text_format,
            tooltip_format,
            typography,
            font_family,
            target: None,
            layout: None,
            _com: com,
        })
    }

    /// Mede o modelo em pixels físicos: `(completo, compacto)`.
    pub fn measure(&mut self, model: &StripModel, scale: f32) -> (Size, Size) {
        let scale = sanitize_scale(scale);
        let full = self.layout_for(model, PlacementMode::Full, BarTheme::Dark, scale);
        let compact = self.layout_for(model, PlacementMode::Compact, BarTheme::Dark, scale);
        let size = |layout: &StripLayout| Size {
            width: layout.width,
            height: layout.height,
        };
        (size(&full), size(&compact))
    }

    /// Renderiza a faixa em BGRA pré-multiplicado, sem hover.
    pub fn render(
        &mut self,
        model: &StripModel,
        mode: PlacementMode,
        theme: BarTheme,
        scale: f32,
    ) -> &[u8] {
        self.render_with_hover(model, mode, theme, scale, None)
    }

    /// Renderiza a faixa em BGRA pré-multiplicado com a pílula de hover no segmento `hover`.
    pub fn render_with_hover(
        &mut self,
        model: &StripModel,
        mode: PlacementMode,
        theme: BarTheme,
        scale: f32,
        hover: Option<usize>,
    ) -> &[u8] {
        let scale = sanitize_scale(scale);
        let layout = self.layout_for(model, mode, theme, scale);
        if layout.width <= 0 || layout.height <= 0 {
            self.layout = None;
            return &[];
        }
        let (width, height) = (layout.width, layout.height);
        self.layout = Some(layout);
        if let Err(error) = self.ensure_target(width, height) {
            crate::debug_log(&format!("faixa Direct2D: DIB falhou: {error}"));
            return &[];
        }
        let Some(layout) = self.layout.clone() else {
            return &[];
        };
        if let Err(error) = self.draw_strip(&layout, hover) {
            crate::debug_log(&format!("faixa Direct2D: desenho falhou: {error}"));
            return &[];
        }
        self.bits()
    }

    /// Renderiza a dica com o texto informado (uma linha, fundo arredondado).
    pub fn render_tooltip(&mut self, text: &str, theme: BarTheme, scale: f32) -> &[u8] {
        let scale = sanitize_scale(scale);
        let text = text.trim();
        if text.is_empty() {
            return &[];
        }
        let display = self.fit_tooltip_text(text);
        let Ok(layout) = self.create_layout(&display, &self.tooltip_format) else {
            return &[];
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_err() {
            return &[];
        }
        let text_width_dip = metrics.width.max(1.0);
        let text_height_dip = metrics.height.max(1.0);
        let width = ((text_width_dip + 2.0 * TOOLTIP_PAD_X_DIP) * scale).ceil() as i32;
        let height = ((text_height_dip + 2.0 * TOOLTIP_PAD_Y_DIP) * scale).ceil() as i32;
        if self.ensure_target(width.max(1), height.max(1)).is_err() {
            return &[];
        }
        if self
            .draw_tooltip(
                &layout,
                &metrics,
                text_width_dip,
                text_height_dip,
                theme,
                scale,
            )
            .is_err()
        {
            return &[];
        }
        self.bits()
    }

    /// Tamanho do DIB atual, em pixels.
    pub fn dib_size(&self) -> Size {
        match &self.target {
            Some(target) => Size {
                width: target.width,
                height: target.height,
            },
            None => Size {
                width: 0,
                height: 0,
            },
        }
    }

    /// HDC do DIB atual, usado por `UpdateLayeredWindow`.
    pub fn hdc(&self) -> Option<HDC> {
        self.target.as_ref().map(|target| target.hdc)
    }

    /// Layout do último render da faixa.
    pub fn layout(&self) -> Option<&StripLayout> {
        self.layout.as_ref()
    }

    /// Família tipográfica escolhida (`Segoe UI Variable Text` ou `Segoe UI`).
    pub fn font_family(&self) -> &'static str {
        self.font_family
    }

    fn bits(&self) -> &[u8] {
        match &self.target {
            Some(target) if !target.bits.is_null() => {
                let len = (target.width as usize) * (target.height as usize) * 4;
                unsafe { std::slice::from_raw_parts(target.bits, len) }
            }
            _ => &[],
        }
    }

    fn layout_for(
        &self,
        model: &StripModel,
        mode: PlacementMode,
        theme: BarTheme,
        scale: f32,
    ) -> StripLayout {
        layout_with(model, mode, theme, scale, &|text| self.measure_dip(text))
    }

    fn measure_dip(&self, text: &str) -> f32 {
        let Ok(layout) = self.create_layout(text, &self.text_format) else {
            return 0.0;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.width.max(0.0)
        } else {
            0.0
        }
    }

    fn create_layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
    ) -> windows::core::Result<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe {
            self.dwrite
                .CreateTextLayout(&wide, format, LAYOUT_MAX_WIDTH_DIP, LAYOUT_MAX_HEIGHT_DIP)
        }?;
        if let (Some(typography), false) = (&self.typography, wide.is_empty()) {
            let range = DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: wide.len() as u32,
            };
            let _ = unsafe { layout.SetTypography(typography, range) };
        }
        Ok(layout)
    }

    fn fit_tooltip_text(&self, text: &str) -> String {
        if self
            .create_layout(text, &self.tooltip_format)
            .ok()
            .and_then(|layout| {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                unsafe { layout.GetMetrics(&mut metrics) }
                    .ok()
                    .map(|()| metrics.width)
            })
            .is_some_and(|width| width <= TOOLTIP_MAX_TEXT_DIP)
        {
            return text.to_owned();
        }
        let mut trimmed = String::new();
        for ch in text.chars() {
            let mut candidate = trimmed.clone();
            candidate.push(ch);
            candidate.push('…');
            let width = self.measure_with(&candidate, &self.tooltip_format);
            if width > TOOLTIP_MAX_TEXT_DIP {
                break;
            }
            trimmed.push(ch);
        }
        trimmed.push('…');
        trimmed
    }

    fn measure_with(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let Ok(layout) = self.create_layout(text, format) else {
            return 0.0;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_ok() {
            metrics.width
        } else {
            0.0
        }
    }

    fn ensure_target(&mut self, width: i32, height: i32) -> windows::core::Result<()> {
        if let Some(target) = &self.target
            && target.width == width
            && target.height == height
        {
            return Ok(());
        }
        self.target = None;
        self.target = Some(DibTarget::new(&self.d2d, width, height)?);
        Ok(())
    }

    fn draw_strip(
        &mut self,
        layout: &StripLayout,
        hover: Option<usize>,
    ) -> windows::core::Result<()> {
        let scale = layout.scale;
        let height_dip = layout.height as f32 / scale;
        let target_surface = self
            .target
            .as_ref()
            .ok_or_else(windows::core::Error::from_thread)?;
        target_surface.bind(scale)?;
        let target = target_surface
            .target
            .as_ref()
            .ok_or_else(windows::core::Error::from_thread)?;
        let d2d = &self.d2d;
        let dwrite = &self.dwrite;
        let text_format = &self.text_format;
        let typography = self.typography.as_ref();

        unsafe {
            target.BeginDraw();
            let clear = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
            target.Clear(Some(&clear));
            let identity = Matrix3x2::identity();
            target.SetTransform(&identity);

            if let Some(segment) = hover.and_then(|index| layout.segment(index)) {
                let brush = solid_brush(target, hover_rgba(layout.theme))?;
                let pill = dip_rounded_rect(segment.pill, scale, HOVER_RADIUS_DIP);
                target.FillRoundedRectangle(&pill, &brush);
            }

            if !layout.separators.is_empty() {
                let brush = solid_brush(target, separator_rgba(layout.theme))?;
                let top = SEPARATOR_INSET_Y_DIP;
                let bottom = (height_dip - SEPARATOR_INSET_Y_DIP).max(top);
                for &separator in &layout.separators {
                    let x = (separator as f32 + 0.5) / scale;
                    target.DrawLine(
                        Vector2 { x, y: top },
                        Vector2 { x, y: bottom },
                        &brush,
                        1.0 / scale,
                        None,
                    );
                }
            }

            for segment in &layout.segments {
                if segment.icon_kind != IconKind::None {
                    let brush = solid_brush(target, segment.rgba)?;
                    let icon_x = segment.icon.0 as f32 / scale;
                    let icon_y = segment.icon.1 as f32 / scale;
                    let transform = Matrix3x2 {
                        m11: 1.0,
                        m12: 0.0,
                        m21: 0.0,
                        m22: 1.0,
                        m31: icon_x,
                        m32: icon_y,
                    };
                    target.SetTransform(&transform);
                    for shape in icons::primitives(segment.icon_kind) {
                        draw_shape(target, d2d, &shape, &brush)?;
                    }
                    target.SetTransform(&identity);
                }
                let brush = solid_brush(target, segment.rgba)?;

                if segment.text.is_empty() {
                    continue;
                }
                let wide: Vec<u16> = segment.text.encode_utf16().collect();
                let text_layout = dwrite.CreateTextLayout(
                    &wide,
                    text_format,
                    LAYOUT_MAX_WIDTH_DIP,
                    LAYOUT_MAX_HEIGHT_DIP,
                )?;
                if let Some(typography) = typography {
                    let _ = text_layout.SetTypography(
                        typography,
                        DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: wide.len() as u32,
                        },
                    );
                }
                let mut metrics = DWRITE_TEXT_METRICS::default();
                text_layout.GetMetrics(&mut metrics)?;
                let x = segment.text_x as f32 / scale;
                let y = (height_dip - metrics.height) / 2.0 - metrics.top;
                target.DrawTextLayout(
                    Vector2 { x, y },
                    &text_layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
            }
            target.EndDraw(None, None)?;
        }
        // A janela em camadas (`WS_EX_LAYERED` + `UpdateLayeredWindow`) deixa o mouse
        // atravessar pixels com alfa 0. O preenchimento mínimo (0,0,0,1) nos retângulos
        // dos segmentos faz hover e cliques funcionarem também nas áreas vazias; o
        // padding externo e os vãos continuam transparentes.
        target_surface.fill_hit_alpha(&layout.segments);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_tooltip(
        &mut self,
        layout: &IDWriteTextLayout,
        metrics: &DWRITE_TEXT_METRICS,
        text_width_dip: f32,
        text_height_dip: f32,
        theme: BarTheme,
        scale: f32,
    ) -> windows::core::Result<()> {
        let target_surface = self
            .target
            .as_ref()
            .ok_or_else(windows::core::Error::from_thread)?;
        target_surface.bind(scale)?;
        let target = target_surface
            .target
            .as_ref()
            .ok_or_else(windows::core::Error::from_thread)?;
        let width_dip = target_surface.width as f32 / scale;
        let height_dip = target_surface.height as f32 / scale;
        let colors = tooltip_colors(theme);
        let hairline = 0.5 / scale;
        unsafe {
            target.BeginDraw();
            let clear = D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
            target.Clear(Some(&clear));
            let identity = Matrix3x2::identity();
            target.SetTransform(&identity);
            let box_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: hairline,
                    top: hairline,
                    right: width_dip - hairline,
                    bottom: height_dip - hairline,
                },
                radiusX: HOVER_RADIUS_DIP,
                radiusY: HOVER_RADIUS_DIP,
            };
            let background = solid_brush(target, colors.background)?;
            target.FillRoundedRectangle(&box_rect, &background);
            let border = solid_brush(target, colors.border)?;
            target.DrawRoundedRectangle(&box_rect, &border, 1.0 / scale, None);

            let text_brush = solid_brush(target, colors.text)?;
            let x = (width_dip - text_width_dip) / 2.0 - metrics.left;
            let y = (height_dip - text_height_dip) / 2.0 - metrics.top;
            target.DrawTextLayout(
                Vector2 { x, y },
                layout,
                &text_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            target.EndDraw(None, None)?;
        }
        Ok(())
    }
}

/// Preenche cada retângulo de segmento com alfa pré-multiplicado 1 (`BGRA = 0,0,0,1`).
///
/// Só toca pixels ainda com alfa 0; texto, ícones, separadores e a pílula de hover
/// ficam intactos. O padding externo e os vãos entre segmentos permanecem com alfa 0.
fn fill_segment_hit_alpha(bytes: &mut [u8], width: i32, height: i32, segments: &[SegmentLayout]) {
    for segment in segments {
        let left = segment.rect.0.clamp(0, width);
        let right = segment.rect.2.clamp(0, width);
        let top = segment.rect.1.clamp(0, height);
        let bottom = segment.rect.3.clamp(0, height);
        for y in top..bottom {
            for x in left..right {
                let index = ((y * width + x) * 4) as usize;
                if bytes[index + 3] == 0 {
                    bytes[index] = 0;
                    bytes[index + 1] = 0;
                    bytes[index + 2] = 0;
                    bytes[index + 3] = 1;
                }
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pick_font_family(factory: &IDWriteFactory) -> &'static str {
    if font_exists(factory, FONT_PREFERRED) {
        FONT_PREFERRED
    } else {
        FONT_FALLBACK
    }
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

unsafe fn solid_brush(
    target: &ID2D1RenderTarget,
    rgba: [u8; 4],
) -> windows::core::Result<ID2D1SolidColorBrush> {
    let [r, g, b, a] = color_f(rgba);
    let color = D2D1_COLOR_F { r, g, b, a };
    unsafe { target.CreateSolidColorBrush(&color, None) }
}

fn dip_rounded_rect(rect: (i32, i32, i32, i32), scale: f32, radius_dip: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: rect.0 as f32 / scale,
            top: rect.1 as f32 / scale,
            right: rect.2 as f32 / scale,
            bottom: rect.3 as f32 / scale,
        },
        radiusX: radius_dip,
        radiusY: radius_dip,
    }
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
        size: D2D_SIZE_F {
            width: radius,
            height: radius,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: D2D1_ARC_SIZE_SMALL,
    }
}

/// Converte uma primitiva do ícone em `ID2D1PathGeometry` e a desenha.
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

/// Preenche o sink com a primitiva; devolve `(preenchido, largura do traço)`.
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
    use monitor_core::domain::{
        IconKind, IndicatorKind, IndicatorState, IndicatorView, WeatherIcon,
    };

    fn model() -> StripModel {
        StripModel::new(vec![
            IndicatorView {
                kind: IndicatorKind::Gpu,
                icon: IconKind::Gpu,
                text: "45°".to_owned(),
                detail: "GPU 45 °C".to_owned(),
                state: IndicatorState::Ok,
            },
            IndicatorView {
                kind: IndicatorKind::Cpu,
                icon: IconKind::Cpu,
                text: "52°".to_owned(),
                detail: "CPU 52 °C".to_owned(),
                state: IndicatorState::Ok,
            },
            IndicatorView {
                kind: IndicatorKind::Weather,
                icon: IconKind::Weather(WeatherIcon::ClearDay),
                text: "28°".to_owned(),
                detail: "Céu limpo · 28 °C".to_owned(),
                state: IndicatorState::Ok,
            },
        ])
    }

    fn renderer() -> StripRender {
        StripRender::new().expect("Direct2D/DirectWrite deveriam iniciar")
    }

    fn pixel(bytes: &[u8], width: i32, x: i32, y: i32) -> [u8; 4] {
        let index = ((y * width + x) * 4) as usize;
        [
            bytes[index],
            bytes[index + 1],
            bytes[index + 2],
            bytes[index + 3],
        ]
    }

    #[test]
    fn measure_full_is_wider_than_compact_and_scales() {
        let mut render = renderer();
        let (full, compact) = render.measure(&model(), 1.0);
        assert!(
            full.width > compact.width,
            "full={full:?} compact={compact:?}"
        );
        assert!(compact.width > 100, "compact={compact:?}");
        assert!(full.width < 400, "full={full:?}");
        assert_eq!(full.height, 32);
        assert_eq!(compact.height, 32);
        assert!(
            full.width - compact.width >= 30,
            "rótulos GPU/CPU deveriam alargar o modo completo: full={full:?} compact={compact:?}"
        );

        let (full_150, compact_150) = render.measure(&model(), 1.5);
        assert_eq!(full_150.height, 48);
        assert_eq!(compact_150.height, 48);
        let ratio = full_150.width as f32 / full.width as f32;
        assert!(
            (ratio - 1.5).abs() < 0.05,
            "razão {ratio} full {full:?} → {full_150:?}"
        );
        let ratio = compact_150.width as f32 / compact.width as f32;
        assert!(
            (ratio - 1.5).abs() < 0.05,
            "razão {ratio} compact {compact:?} → {compact_150:?}"
        );
    }

    #[test]
    fn measure_empty_model_is_zero_and_font_falls_back_to_segoe() {
        let mut render = renderer();
        let family = render.font_family();
        assert!(
            family == "Segoe UI Variable Text" || family == "Segoe UI",
            "família inesperada: {family}"
        );
        let (full, compact) = render.measure(&StripModel::empty(), 1.0);
        assert_eq!((full.width, full.height), (0, 0));
        assert_eq!((compact.width, compact.height), (0, 0));
    }

    #[test]
    fn render_outputs_premultiplied_bgra_with_alpha() {
        let mut render = renderer();
        let (full, _) = render.measure(&model(), 2.0);
        let bytes = render
            .render(&model(), PlacementMode::Full, BarTheme::Dark, 2.0)
            .to_vec();
        assert_eq!(bytes.len(), (full.width * full.height * 4) as usize);
        assert_eq!(render.dib_size(), full);
        assert!(render.hdc().is_some());
        let layout = render.layout().expect("layout do último render").clone();
        assert_eq!(layout.width, full.width);
        assert_eq!(layout.segments.len(), 3);

        let width = full.width;
        let height = full.height;
        let bytes = bytes.as_slice();
        let corner = pixel(bytes, width, 0, 0);
        assert_eq!(corner, [0, 0, 0, 0], "canto deve ser transparente");

        let mut max_alpha = 0u8;
        let mut bright_core = 0usize;
        for y in 0..height {
            for x in 0..width {
                let [b, g, r, a] = pixel(bytes, width, x, y);
                assert!(
                    b <= a && g <= a && r <= a,
                    "BGRA não pré-multiplicado em ({x},{y}): {:?}",
                    [b, g, r, a]
                );
                max_alpha = max_alpha.max(a);
                if a >= 250 && r >= 230 && g >= 230 && b >= 230 {
                    bright_core += 1;
                }
            }
        }
        assert!(
            max_alpha >= 250,
            "texto/ícone deveria atingir alfa cheio: {max_alpha}"
        );
        assert!(
            bright_core > 50,
            "texto branco no tema escuro: {bright_core} pixels"
        );
    }

    #[test]
    fn light_and_dark_themes_use_opposite_text_colors() {
        let mut render = renderer();
        let dark = render
            .render(&model(), PlacementMode::Full, BarTheme::Dark, 2.0)
            .to_vec();
        let size = render.dib_size();
        let dark_bright = count_where(&dark, size.width, size.height, |[b, g, r, a]| {
            a >= 250 && r >= 230 && g >= 230 && b >= 230
        });

        let light = render
            .render(&model(), PlacementMode::Full, BarTheme::Light, 2.0)
            .to_vec();
        let light_dark = count_where(&light, size.width, size.height, |[b, g, r, a]| {
            a >= 250 && r <= 40 && g <= 40 && b <= 40
        });
        assert!(dark_bright > 50);
        assert!(light_dark > 50, "texto escuro no tema claro: {light_dark}");
    }

    fn count_where(bytes: &[u8], width: i32, height: i32, pred: impl Fn([u8; 4]) -> bool) -> usize {
        let mut count = 0;
        for y in 0..height {
            for x in 0..width {
                if pred(pixel(bytes, width, x, y)) {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn hover_pill_changes_pixels_only_inside_the_hovered_segment() {
        let mut render = renderer();
        let (size, _) = render.measure(&model(), 1.0);
        let normal = render
            .render(&model(), PlacementMode::Full, BarTheme::Dark, 1.0)
            .to_vec();
        let layout = render.layout().expect("layout").clone();
        let seg1 = layout.segment(1).expect("segmento 1");
        // Pixel dentro da pílula do segmento 1, antes do ícone (que começa após 6 DIP).
        let pill_x = seg1.rect.0 + 2;
        let y = layout.height / 2;
        assert_eq!(
            pixel(&normal, size.width, pill_x, y),
            [0, 0, 0, 1],
            "sem hover, a área vazia do segmento tem só o alfa mínimo de hit-test"
        );

        let hovered = render
            .render_with_hover(&model(), PlacementMode::Full, BarTheme::Dark, 1.0, Some(1))
            .to_vec();
        assert_ne!(normal, hovered);
        let pill_pixel = pixel(&hovered, size.width, pill_x, y);
        assert!(
            pill_pixel[3] > 1,
            "pílula de hover deveria pintar o segmento: {pill_pixel:?}"
        );
        assert_eq!(
            pixel(&hovered, size.width, 0, 0)[3],
            0,
            "canto continua transparente"
        );
        // Um pixel do segmento 0 fora da pílula não muda.
        assert_eq!(
            pixel(&normal, size.width, 2, y),
            pixel(&hovered, size.width, 2, y)
        );
    }

    #[test]
    fn segment_hit_alpha_fills_only_interactive_rectangles() {
        let mut render = renderer();
        let bytes = render
            .render(&model(), PlacementMode::Full, BarTheme::Dark, 1.0)
            .to_vec();
        let layout = render.layout().expect("layout").clone();
        let width = layout.width;
        let height = layout.height;
        assert_eq!(layout.segments.len(), 3);
        for segment in &layout.segments {
            // Canto inferior esquerdo do retângulo: fora do ícone, do texto e da pílula.
            let (x, y) = (segment.rect.0, height - 1);
            assert_eq!(
                pixel(&bytes, width, x, y),
                [0, 0, 0, 1],
                "segmento {} deveria ter alfa 1 em ({x},{y})",
                segment.index
            );
            let (x, y) = (segment.rect.2 - 1, 0);
            assert_eq!(
                pixel(&bytes, width, x, y),
                [0, 0, 0, 1],
                "segmento {} deveria ter alfa 1 em ({x},{y})",
                segment.index
            );
        }
        // Padding externo esquerdo/direito continua totalmente transparente.
        let first_left = layout.segments[0].rect.0;
        let last_right = layout.segments[layout.segments.len() - 1].rect.2;
        for x in 0..first_left {
            for y in [0, height / 2, height - 1] {
                assert_eq!(
                    pixel(&bytes, width, x, y),
                    [0, 0, 0, 0],
                    "padding externo esquerdo ({x},{y})"
                );
            }
        }
        for x in last_right..width {
            for y in [0, height / 2, height - 1] {
                assert_eq!(
                    pixel(&bytes, width, x, y),
                    [0, 0, 0, 0],
                    "padding externo direito ({x},{y})"
                );
            }
        }
        // Vão entre segmentos: só a linha do separador pode ter alfa; o resto é 0.
        let gap_start = layout.segments[0].rect.2;
        let gap_end = layout.segments[1].rect.0;
        assert!(gap_end > gap_start, "deveria haver vão entre segmentos");
        let separators = layout.separators.clone();
        for x in gap_start..gap_end {
            if separators.contains(&x) {
                continue;
            }
            for y in [0, height / 2, height - 1] {
                assert_eq!(
                    pixel(&bytes, width, x, y),
                    [0, 0, 0, 0],
                    "vão entre segmentos ({x},{y})"
                );
            }
        }
        // A borda superior/inferior do retângulo também é preenchida na largura inteira.
        let seg = &layout.segments[1];
        for x in [seg.rect.0, seg.rect.0 + 1, seg.rect.2 - 2, seg.rect.2 - 1] {
            assert!(
                pixel(&bytes, width, x, height / 2)[3] >= 1,
                "interior do segmento ({x},{})",
                height / 2
            );
        }
    }

    #[test]
    fn fill_segment_hit_alpha_preserves_existing_content_and_bounds() {
        let mut bytes = vec![0u8; 8 * 4 * 4];
        // Conteúdo pré-existente no pixel (1,1) e fora do retângulo em (0,0).
        let pixel_1_1 = 9 * 4;
        bytes[pixel_1_1..pixel_1_1 + 4].copy_from_slice(&[10, 20, 30, 200]);
        bytes[3] = 7;
        let segments = vec![SegmentLayout {
            index: 0,
            kind: monitor_core::domain::IndicatorKind::Gpu,
            icon_kind: IconKind::Gpu,
            rect: (1, 1, 4, 3),
            icon: (0, 0, 0, 0),
            text_x: 0,
            pill: (0, 0, 0, 0),
            text: String::new(),
            state: IndicatorState::Ok,
            opacity: 1.0,
            heat: monitor_core::domain::HeatLevel::Normal,
            rgba: [255, 255, 255, 255],
        }];
        fill_segment_hit_alpha(&mut bytes, 8, 4, &segments);
        let at = |x: usize, y: usize| {
            let index = (y * 8 + x) * 4;
            [
                bytes[index],
                bytes[index + 1],
                bytes[index + 2],
                bytes[index + 3],
            ]
        };
        assert_eq!(at(0, 0), [0, 0, 0, 7], "fora do retângulo não muda");
        assert_eq!(at(1, 1), [10, 20, 30, 200], "conteúdo existente não muda");
        assert_eq!(at(2, 1), [0, 0, 0, 1]);
        assert_eq!(at(3, 2), [0, 0, 0, 1]);
        assert_eq!(at(4, 2), [0, 0, 0, 0], "fora da borda direita");
    }

    #[test]
    fn no_icon_renders_narrower_and_keeps_text_pixels() {
        let mut render = renderer();
        let with_icons = model();
        let without_icons = StripModel::new(
            with_icons
                .segments
                .iter()
                .map(|view| {
                    let mut view = view.clone();
                    view.icon = IconKind::None;
                    view
                })
                .collect(),
        );
        let (with_size, _) = render.measure(&with_icons, 1.0);
        let (without_size, _) = render.measure(&without_icons, 1.0);
        assert_eq!(without_size.height, 32);
        assert_eq!(with_size.width - without_size.width, 60);

        let bytes = render
            .render(&without_icons, PlacementMode::Full, BarTheme::Dark, 1.0)
            .to_vec();
        assert_eq!(
            bytes.len(),
            (without_size.width * without_size.height * 4) as usize
        );
        assert!(
            bytes.as_chunks::<4>().0.iter().any(|pixel| pixel[3] >= 200),
            "texto sem ícone precisa ser desenhado"
        );
        let layout = render.layout().expect("layout do último render").clone();
        assert!(
            layout
                .segments
                .iter()
                .all(|segment| segment.icon.0 == segment.icon.2)
        );
        let second = &layout.segments[1];
        assert_eq!(layout.hit_test(second.rect.0 + 1, 16), Some(1));
    }

    #[test]
    fn compact_mode_draws_without_labels_and_hidden_or_empty_returns_empty() {
        let mut render = renderer();
        let (full, compact) = render.measure(&model(), 1.0);
        let compact_bytes = render
            .render(&model(), PlacementMode::Compact, BarTheme::Dark, 1.0)
            .to_vec();
        assert_eq!(
            compact_bytes.len(),
            (compact.width * compact.height * 4) as usize
        );
        assert!(compact_bytes.len() < (full.width * full.height * 4) as usize);
        assert!(compact_bytes.iter().any(|&b| b != 0));

        assert!(
            render
                .render(&model(), PlacementMode::Hidden, BarTheme::Dark, 1.0)
                .is_empty()
        );
        assert!(
            render
                .render(
                    &StripModel::empty(),
                    PlacementMode::Full,
                    BarTheme::Dark,
                    1.0
                )
                .is_empty()
        );
    }

    #[test]
    fn tooltip_renders_rounded_box_and_resizes_back_to_strip() {
        let mut render = renderer();
        let (strip_size, _) = render.measure(&model(), 1.0);
        let strip_len = render
            .render(&model(), PlacementMode::Full, BarTheme::Dark, 1.0)
            .len();
        assert_eq!(
            strip_len,
            (strip_size.width * strip_size.height * 4) as usize
        );

        let tip = render
            .render_tooltip("Céu limpo · 28 °C", BarTheme::Dark, 1.0)
            .to_vec();
        let tip_size = render.dib_size();
        assert_eq!(tip.len(), (tip_size.width * tip_size.height * 4) as usize);
        assert!(
            tip_size.width > 60 && tip_size.width < 300,
            "tip={tip_size:?}"
        );
        assert!(
            tip_size.height >= 20 && tip_size.height <= 40,
            "tip={tip_size:?}"
        );
        assert_eq!(
            pixel(&tip, tip_size.width, 0, 0)[3],
            0,
            "canto arredondado transparente"
        );
        let center = pixel(
            &tip,
            tip_size.width,
            tip_size.width / 2,
            tip_size.height / 2,
        );
        assert_eq!(center[3], 255, "fundo da dica opaco no centro: {center:?}");
        // A dica não sobrescreve o layout da faixa.
        assert_eq!(
            render.layout().map(|layout| layout.width),
            Some(strip_size.width)
        );

        // Renderizar a faixa de novo volta ao tamanho da faixa.
        let len = render
            .render(&model(), PlacementMode::Full, BarTheme::Light, 1.0)
            .len();
        assert_eq!(len, (strip_size.width * strip_size.height * 4) as usize);
        assert_eq!(render.dib_size(), strip_size);
    }
}
