//! Thin Direct2D layer: cached (blurred) glyph masks, text, and render targets.
use crate::config::Rgb;
use std::collections::HashMap;
use std::rc::Rc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

// The setup includes this file by its path, so the folder has to be named.
#[path = "painter/glass.rs"]
mod glass;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}
fn color(c: Rgb, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.0, g: c.1, b: c.2, a: a.clamp(0.0, 1.0) }
}
const PMA: D2D1_PIXEL_FORMAT =
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

const BLUR_STEPS: f32 = 10.0;
/// Blur radius (std. dev.) at full blur and mask padding, both relative to font size.
const BLUR_MAX: f32 = 0.16;
const PAD: f32 = 0.5;
/// Height of a line box relative to font size.
pub const LINE_H: f32 = 1.35;

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Surface {
    pub chain: IDXGISwapChain1,
    pub target: ID2D1Bitmap1,
    _comp: Option<(IDCompositionDevice, IDCompositionTarget, IDCompositionVisual)>,
}

pub struct Glyph {
    pub text: String,
    /// Offset in units of font size.
    pub x: f32,
}
pub struct Run {
    pub glyphs: Vec<Glyph>,
    pub w: f32,
}

type MaskKey = (String, u16, u8, bool);

pub struct Painter {
    d3d: ID3D11Device,
    device: ID2D1Device,
    pub dc: ID2D1DeviceContext,
    aux: ID2D1DeviceContext,
    dwrite: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    masks: HashMap<MaskKey, ID2D1Bitmap1>,
    runs: HashMap<String, Rc<Run>>,
    formats: HashMap<(String, u32, i32), IDWriteTextFormat>,
    /// Measured labels, by text, font, size and weight.
    widths: HashMap<(String, String, u32, i32), f32>,
    /// Height of what is being drawn on.
    bottom: f32,
    /// Fall-off of edge light, by width of the bright line and reach.
    edges: HashMap<(u32, u32), ID2D1Bitmap1>,
    font: String,
    glass: glass::Glass,
}

impl Painter {
    pub fn new() -> Result<Painter> {
        unsafe {
            let mut d3d = None;
            let make = |driver, out: &mut Option<ID3D11Device>| {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(out),
                    None,
                    None,
                )
            };
            make(D3D_DRIVER_TYPE_HARDWARE, &mut d3d).or_else(|_| make(D3D_DRIVER_TYPE_WARP, &mut d3d))?;
            let d3d = d3d.unwrap();
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let aux = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            for c in [&dc, &aux] {
                c.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            }
            let brush = dc.CreateSolidColorBrush(&color(Rgb::WHITE, 1.0), None)?;
            Ok(Painter {
                d3d,
                device,
                dc,
                aux,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                brush,
                masks: HashMap::new(),
                runs: HashMap::new(),
                formats: HashMap::new(),
                widths: HashMap::new(),
                bottom: 0.0,
                edges: HashMap::new(),
                font: "Segoe UI Variable Display".into(),
                glass: Default::default(),
            })
        }
    }

    pub fn set_font(&mut self, font: &str) {
        if self.font != font {
            self.font = font.into();
            self.masks.clear();
            self.runs.clear();
        }
    }

    // ---- targets -------------------------------------------------------------------------

    /// `transparent` windows go through DirectComposition for per-pixel alpha.
    pub fn surface(&self, hwnd: HWND, w: u32, h: u32, transparent: bool) -> Result<Surface> {
        unsafe {
            let dxgi: IDXGIDevice = self.d3d.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1),
                Height: h.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: if transparent { DXGI_ALPHA_MODE_PREMULTIPLIED } else { DXGI_ALPHA_MODE_IGNORE },
                ..Default::default()
            };
            let mut comp = None;
            let chain = if transparent {
                let chain = factory.CreateSwapChainForComposition(&self.d3d, &desc, None)?;
                let dev: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
                let target = dev.CreateTargetForHwnd(hwnd, true)?;
                let visual = dev.CreateVisual()?;
                visual.SetContent(&chain)?;
                target.SetRoot(&visual)?;
                dev.Commit()?;
                comp = Some((dev, target, visual));
                chain
            } else {
                factory.CreateSwapChainForHwnd(&self.d3d, hwnd, &desc, None, None)?
            };
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    alphaMode: if transparent { D2D1_ALPHA_MODE_PREMULTIPLIED } else { D2D1_ALPHA_MODE_IGNORE },
                    ..PMA
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target = self.dc.CreateBitmapFromDxgiSurface(&chain.GetBuffer::<IDXGISurface>(0)?, Some(&props))?;
            Ok(Surface { chain, target, _comp: comp })
        }
    }

    /// Makes the GPU let go of released swap chains now rather than eventually.
    pub fn flush(&self) {
        unsafe {
            if let Ok(c) = self.d3d.GetImmediateContext() {
                c.ClearState();
                c.Flush();
            }
        }
    }

    pub fn begin(&mut self, target: &ID2D1Bitmap1) {
        if self.masks.len() > 4000 {
            self.masks.clear();
        }
        if self.runs.len() > 4000 {
            self.runs.clear();
        }
        self.glass.reset();
        unsafe {
            self.bottom = target.GetPixelSize().height as f32;
            self.dc.SetTarget(target);
            self.dc.BeginDraw();
            self.reset();
            self.dc.Clear(Some(&color(Rgb::BLACK, 0.0)));
        }
    }
    pub fn end(&self) -> Result<()> {
        unsafe {
            let r = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            r
        }
    }

    fn bitmap(&self, w: u32, h: u32, options: D2D1_BITMAP_OPTIONS, px: Option<&[u8]>) -> Result<ID2D1Bitmap1> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: PMA,
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: options,
            ..Default::default()
        };
        let size = D2D_SIZE_U { width: w.max(1), height: h.max(1) };
        unsafe { self.dc.CreateBitmap(size, px.map(|p| p.as_ptr().cast()), w * 4, &props) }
    }
    pub fn image(&self, w: u32, h: u32, bgra: &[u8]) -> Result<ID2D1Bitmap1> {
        assert!(bgra.len() >= (w * h * 4) as usize);
        self.bitmap(w, h, D2D1_BITMAP_OPTIONS_NONE, Some(bgra))
    }
    pub fn offscreen(&self, w: u32, h: u32) -> Result<ID2D1Bitmap1> {
        self.bitmap(w, h, D2D1_BITMAP_OPTIONS_TARGET, None)
    }

    /// Reads a target back as tightly packed BGRA.
    pub fn read(&self, src: &ID2D1Bitmap1) -> Result<Vec<u8>> {
        unsafe {
            let s = src.GetPixelSize();
            let cpu =
                self.bitmap(s.width, s.height, D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW, None)?;
            cpu.CopyFromBitmap(None, src, None)?;
            let m = cpu.Map(D2D1_MAP_OPTIONS_READ)?;
            let row = s.width as usize * 4;
            let mut out = Vec::with_capacity(row * s.height as usize);
            for y in 0..s.height as usize {
                out.extend_from_slice(std::slice::from_raw_parts(m.bits.add(y * m.pitch as usize), row));
            }
            cpu.Unmap()?;
            Ok(out)
        }
    }

    fn effect(&self, id: &windows::core::GUID, input: &ID2D1Bitmap1) -> Result<ID2D1Effect> {
        unsafe {
            let e = self.aux.CreateEffect(id)?;
            e.SetInput(0, input, true);
            Ok(e)
        }
    }

    /// Runs `draw` on a new w x h bitmap using the auxiliary context.
    fn bake(&self, w: u32, h: u32, draw: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<ID2D1Bitmap1> {
        let out = self.offscreen(w, h)?;
        unsafe {
            self.aux.SetTarget(&out);
            self.aux.BeginDraw();
            self.aux.Clear(Some(&color(Rgb::BLACK, 0.0)));
            let r = draw(&self.aux);
            let e = self.aux.EndDraw(None, None);
            self.aux.SetTarget(None);
            r.and(e)?;
        }
        Ok(out)
    }

    pub fn blurred(&self, src: &ID2D1Bitmap1, sigma: f32) -> Result<ID2D1Bitmap1> {
        unsafe {
            let s = src.GetPixelSize();
            let fx = self.effect(&CLSID_D2D1GaussianBlur, src)?;
            set_f32(&fx, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, &[sigma])?;
            // Hard border: the cover must stay opaque up to its edges.
            fx.SetValue(D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_PROPERTY_TYPE_UNKNOWN, &1u32.to_ne_bytes())?;
            self.bake(s.width, s.height, |aux| {
                aux.DrawImage(&fx.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                Ok(())
            })
        }
    }

    // ---- glyphs --------------------------------------------------------------------------

    fn format(&mut self, font: &str, size: f32, weight: i32) -> Result<IDWriteTextFormat> {
        let key = (font.to_string(), (size * 4.0) as u32, weight);
        if let Some(f) = self.formats.get(&key) {
            return Ok(f.clone());
        }
        let f = unsafe {
            let f = self.dwrite.CreateTextFormat(
                PCWSTR(wide(font).as_ptr()),
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size.max(1.0),
                w!("en-us"),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            // Same baseline for every glyph, including emoji that use a fallback font.
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * LINE_H, size * 1.02)?;
            f
        };
        if self.formats.len() > 400 {
            self.formats.clear();
        }
        self.formats.insert(key, f.clone());
        Ok(f)
    }

    /// Splits text into glyph clusters with kerned positions, in units of font size.
    pub fn run(&mut self, text: &str) -> Rc<Run> {
        if let Some(r) = self.runs.get(text) {
            return r.clone();
        }
        let font = self.font.clone();
        let r = Rc::new(self.shape(&font, text).unwrap_or(Run { glyphs: vec![], w: 0.0 }));
        self.runs.insert(text.to_string(), r.clone());
        r
    }
    fn shape(&mut self, font: &str, text: &str) -> Result<Run> {
        const S: f32 = 100.0;
        let format = self.format(font, S, 700)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout = self.dwrite.CreateTextLayout(&utf16, &format, 1e5, 1e3)?;
            let mut n = 0;
            let _ = layout.GetClusterMetrics(None, &mut n); // fails with "buffer too small", sets n
            let mut m = vec![DWRITE_CLUSTER_METRICS::default(); n as usize];
            layout.GetClusterMetrics(Some(&mut m), &mut n)?;
            let (mut x, mut at) = (0.0, 0);
            let mut glyphs = Vec::new();
            for c in &m {
                let end = at + c.length as usize;
                glyphs.push(Glyph { text: String::from_utf16_lossy(&utf16[at..end]), x });
                x += c.width / S;
                at = end;
            }
            if crate::styles::joined(text) {
                glyphs = vec![Glyph { text: text.to_string(), x: 0.0 }];
            }
            Ok(Run { glyphs, w: x })
        }
    }

    /// A white mask of one glyph (or tinted-emoji luminance), blurred by `level` steps.
    fn mask(&mut self, text: &str, size: u16, level: u8, icon: bool) -> Result<ID2D1Bitmap1> {
        let key = (text.to_string(), size, level, icon);
        if let Some(b) = self.masks.get(&key) {
            return Ok(b.clone());
        }
        let s = size as f32;
        let font = if icon { "Segoe UI Emoji".to_string() } else { self.font.clone() };
        let w = if icon { 1.4 } else { self.run(text).w };
        let (bw, bh) = (((w + 2.0 * PAD) * s).ceil() as u32, ((LINE_H + 2.0 * PAD) * s).ceil() as u32);
        let format = self.format(&font, s, 700)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut out = self.bake(bw, bh, |aux| unsafe {
            let white = aux.CreateSolidColorBrush(&color(Rgb::WHITE, 1.0), None)?;
            let options = if icon { D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT } else { D2D1_DRAW_TEXT_OPTIONS_NONE };
            let area = rect(PAD * s, PAD * s, 1e4, s * LINE_H);
            aux.DrawText(&utf16, &format, &area, &white, options, DWRITE_MEASURING_MODE_NATURAL);
            Ok(())
        })?;
        if icon {
            // Brightness becomes opacity, so any emoji can be tinted with a single colour.
            let fx = self.effect(&CLSID_D2D1ColorMatrix, &out)?;
            #[rustfmt::skip]
            set_f32(&fx, D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32, &[
                0.0, 0.0, 0.0, 0.35,
                0.0, 0.0, 0.0, 0.40,
                0.0, 0.0, 0.0, 0.15,
                0.0, 0.0, 0.0, 0.25,
                1.0, 1.0, 1.0, 0.0,
            ])?;
            out = self.bake(bw, bh, |aux| unsafe {
                aux.DrawImage(&fx.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                Ok(())
            })?;
        }
        if level > 0 {
            let fx = self.effect(&CLSID_D2D1GaussianBlur, &out)?;
            let sigma = level as f32 / BLUR_STEPS * BLUR_MAX * s;
            set_f32(&fx, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, &[sigma])?;
            out = self.bake(bw, bh, |aux| unsafe {
                aux.DrawImage(&fx.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
                Ok(())
            })?;
        }
        self.masks.insert(key, out.clone());
        Ok(out)
    }

    /// Draws one glyph. (x, y) is the top-left of its line box before scaling; `scale` is about the
    /// glyph centre; `blur` runs 0..1.
    #[allow(clippy::too_many_arguments)]
    pub fn glyph(&mut self, text: &str, icon: bool, x: f32, y: f32, size: f32, scale: f32, blur: f32, c: Rgb, a: f32) {
        if a < 0.004 || text.trim().is_empty() || size < 2.0 {
            return;
        }
        // Rasterise near the final size, on a coarse grid so animated sizes reuse masks.
        let px = ((size * scale / 4.0).round() * 4.0).clamp(4.0, 400.0);
        let level = (blur.clamp(0.0, 1.0) * BLUR_STEPS).round() as u8;
        let Ok(bmp) = self.mask(text, px as u16, level, icon) else { return };
        unsafe {
            let s = bmp.GetPixelSize();
            let k = size * scale / px;
            let (w, h) = (s.width as f32 * k, s.height as f32 * k);
            let gw = w - 2.0 * PAD * size * scale;
            let (cx, cy) = (x + gw / scale / 2.0, y + size * LINE_H / 2.0);
            self.brush.SetColor(&color(c, a));
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.dc.FillOpacityMask(&bmp, &self.brush, Some(&rect(cx - w / 2.0, cy - h / 2.0, w, h)), None);
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    // ---- shapes & plain text ---------------------------------------------------------------

    pub fn fill(&self, r: D2D_RECT_F, radius: f32, c: Rgb, a: f32) {
        unsafe {
            self.brush.SetColor(&color(c, a));
            if radius > 0.0 {
                self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &self.brush);
            } else {
                self.dc.FillRectangle(&r, &self.brush);
            }
        }
    }
    pub fn stroke(&self, r: D2D_RECT_F, radius: f32, width: f32, c: Rgb, a: f32) {
        unsafe {
            self.brush.SetColor(&color(c, a));
            let rr = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
            self.dc.DrawRoundedRectangle(&rr, &self.brush, width, None);
        }
    }
    pub fn circle(&self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        unsafe {
            self.brush.SetColor(&color(c, a));
            self.dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: r, radiusY: r }, &self.brush);
        }
    }
    pub fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Rgb, alpha: f32) {
        unsafe {
            self.brush.SetColor(&color(c, alpha));
            let v = |p: (f32, f32)| Vector2 { X: p.0, Y: p.1 };
            self.dc.DrawLine(v(a), v(b), &self.brush, width, None);
        }
    }

    pub fn text_width(&mut self, text: &str, font: &str, size: f32, weight: i32) -> f32 {
        let key = (text.to_string(), font.to_string(), size.to_bits(), weight);
        if let Some(w) = self.widths.get(&key) {
            return *w;
        }
        let Ok(f) = self.format(font, size, weight) else { return 0.0 };
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            if let Ok(l) = self.dwrite.CreateTextLayout(&utf16, &f, 1e5, 1e3) {
                let _ = l.GetMetrics(&mut m);
            }
        }
        if self.widths.len() > 2000 {
            self.widths.clear();
        }
        self.widths.insert(key, m.widthIncludingTrailingWhitespace);
        m.widthIncludingTrailingWhitespace
    }
    /// Whether anything between these heights can be seen, with some room for things that grow.
    pub fn in_view(&self, top: f32, bottom: f32) -> bool {
        bottom > -24.0 && top < self.bottom + 24.0
    }

    /// Unanimated text. `x` is the left, centre or right according to `align`; `y` the top.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, s: &str, font: &str, x: f32, y: f32, size: f32, weight: i32, align: Align, c: Rgb, a: f32) {
        let w = if align == Align::Left { 0.0 } else { self.text_width(s, font, size, weight) };
        let x = match align {
            Align::Left => x,
            Align::Center => x - w / 2.0,
            Align::Right => x - w,
        };
        let Ok(f) = self.format(font, size, weight) else { return };
        let utf16: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.brush.SetColor(&color(c, a));
            let area = rect(x, y, 1e5, size * LINE_H);
            self.dc.DrawText(&utf16, &f, &area, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    pub fn draw_bitmap(&self, b: &ID2D1Bitmap1, dst: D2D_RECT_F, a: f32) {
        unsafe {
            self.dc.DrawBitmap(b, Some(&dst), a, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
        }
    }

    /// A picture with rounded corners.
    pub fn draw_rounded(&self, b: &ID2D1Bitmap1, dst: D2D_RECT_F, radius: f32, a: f32) {
        unsafe {
            let s = b.GetPixelSize();
            let (w, h) = (dst.right - dst.left, dst.bottom - dst.top);
            let modes = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            };
            let place = D2D1_BRUSH_PROPERTIES {
                opacity: a.clamp(0.0, 1.0),
                transform: Matrix3x2 {
                    M11: w / s.width as f32, M12: 0.0, M21: 0.0, M22: h / s.height as f32, M31: dst.left, M32: dst.top,
                },
            };
            let Ok(brush) = self.dc.CreateBitmapBrush(b, Some(&modes), Some(&place)) else {
                return self.draw_bitmap(b, dst, a);
            };
            self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: dst, radiusX: radius, radiusY: radius }, &brush);
        }
    }

    /// Scales what follows about a point, until `reset`.
    pub fn grow(&self, x: f32, y: f32, s: f32) {
        self.transform(Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: x * (1.0 - s), M32: y * (1.0 - s) });
    }
    pub fn transform(&self, m: Matrix3x2) {
        unsafe { self.dc.SetTransform(&m) }
    }
    pub fn reset(&self) {
        self.transform(Matrix3x2::identity());
    }
    pub fn clip(&self, r: D2D_RECT_F) {
        unsafe { self.dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED) }
    }
    pub fn unclip(&self) {
        unsafe { self.dc.PopAxisAlignedClip() }
    }
    /// Everything up to `unfade` is seen as one picture of this opacity.
    pub fn fade(&self, a: f32) {
        let all = D2D_RECT_F { left: f32::MIN, top: f32::MIN, right: f32::MAX, bottom: f32::MAX };
        let layer = D2D1_LAYER_PARAMETERS1 { contentBounds: all, maskTransform: Matrix3x2::identity(), opacity: a.clamp(0.0, 1.0), ..Default::default() };
        unsafe { self.dc.PushLayer(&layer, None) }
    }
    pub fn unfade(&self) {
        unsafe { self.dc.PopLayer() }
    }

    fn gradient(&self, a: (f32, f32), b: (f32, f32), stops: &[(f32, Rgb, f32)]) -> Result<ID2D1LinearGradientBrush> {
        let stops: Vec<D2D1_GRADIENT_STOP> =
            stops.iter().map(|&(p, c, al)| D2D1_GRADIENT_STOP { position: p, color: color(c, al) }).collect();
        unsafe {
            let target: &ID2D1RenderTarget = &self.dc;
            let col = target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: a.0, Y: a.1 },
                endPoint: Vector2 { X: b.0, Y: b.1 },
            };
            self.dc.CreateLinearGradientBrush(&props, None, &col)
        }
    }

    pub fn fill_gradient(&self, r: D2D_RECT_F, a: (f32, f32), b: (f32, f32), stops: &[(f32, Rgb, f32)]) {
        if let Ok(g) = self.gradient(a, b, stops) {
            unsafe { self.dc.FillRectangle(&r, &g) }
        }
    }

    /// One glowing screen edge of length `len`, drawn along +x with the glow falling towards +y.
    /// `stops` colour it lengthwise. Position it with `transform`.
    pub fn glow_edge(&mut self, len: f32, core: f32, reach: f32, stops: &[(f32, Rgb, f32)]) {
        let key = (core.max(0.5) as u32, reach.max(4.0) as u32);
        if !self.edges.contains_key(&key) {
            let (core, reach) = (key.0 as f32, key.1 as f32);
            let h = (core + reach).ceil() as u32;
            let mut px = Vec::with_capacity(h as usize * 16);
            for y in 0..h {
                let d = (y as f32 + 0.5 - core).max(0.0) / reach;
                let v = if d == 0.0 { 1.0 } else { 0.62 * (-d * 5.0).exp() * (1.0 - d) };
                px.extend([(v * 255.0) as u8; 16]);
            }
            let Ok(b) = self.image(4, h, &px) else { return };
            // Moving a slider asks for many sizes.
            if self.edges.len() >= 8 {
                self.edges.clear();
            }
            self.edges.insert(key, b);
        }
        let Some(mask) = self.edges.get(&key) else { return };
        let Ok(brush) = self.gradient((0.0, 0.0), (len, 0.0), stops) else { return };
        unsafe {
            let h = mask.GetPixelSize().height as f32;
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.dc.FillOpacityMask(mask, &brush, Some(&rect(0.0, 0.0, len, h)), None);
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    /// Frees GPU memory held by this device's pool, called when everything is hidden.
    pub fn trim(&mut self) {
        self.masks.clear();
        self.glass.clear();
        unsafe { self.device.ClearResources(0) }
    }
}

fn set_f32(e: &ID2D1Effect, index: u32, v: &[f32]) -> Result<()> {
    let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_ne_bytes()).collect();
    unsafe { e.SetValue(index, D2D1_PROPERTY_TYPE_UNKNOWN, &bytes) }
}
