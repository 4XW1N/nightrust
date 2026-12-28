//! Liquid glass: what lies behind a pane is blurred and bent at its edge, and a light that follows
//! the pointer runs along the rim. Without a snapshot of the scene a pane is only tinted.
use super::*;

/// Blur (std. dev.) and how far in from the edge a pane bends, both in logical pixels.
const SOFT: f32 = 9.0;
const DEPTH: f32 = 16.0;
/// How far the edge reaches for what it shows, relative to the depth.
const REACH: f32 = 1.6;

struct Pane {
    shift: ID2D1Effect,
    bend: ID2D1Effect,
    fade: ID2D1Effect,
}
struct Behind {
    scene: ID2D1Bitmap1,
    soft: ID2D1Bitmap1,
    size: (u32, u32),
    format: D2D1_PIXEL_FORMAT,
    sigma: f32,
    blur: ID2D1Effect,
}

pub(super) struct Glass {
    behind: Option<Behind>,
    /// Where the snapshot lies on the target, once there is one for this frame.
    at: Option<(f32, f32)>,
    /// By width, height and radius.
    panes: HashMap<(u32, u32, u32), Pane>,
    /// Where the light is, -1..1 each way, and device pixels per logical pixel.
    lamp: (f32, f32),
    k: f32,
}
impl Default for Glass {
    fn default() -> Glass {
        Glass { behind: None, at: None, panes: HashMap::new(), lamp: (0.0, 0.0), k: 1.0 }
    }
}
impl Glass {
    /// A new frame: the old snapshot shows something else.
    pub(super) fn reset(&mut self) {
        self.at = None;
    }
    pub(super) fn clear(&mut self) {
        (self.behind, self.at) = (None, None);
        self.panes.clear();
    }
}

/// How a pane bends what is behind it (red: x, green: y, one half: not at all), and its shape in alpha.
fn lens(w: u32, h: u32, radius: f32, depth: f32) -> (Vec<u8>, Vec<u8>) {
    let (bx, by) = (w as f32 / 2.0, h as f32 / 2.0);
    let radius = radius.min(bx).min(by);
    let depth = depth.min(bx.min(by)).max(1.0);
    let mut map = Vec::with_capacity((w * h * 4) as usize);
    let mut mask = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5 - bx, y as f32 + 0.5 - by);
            let (qx, qy) = (px.abs() - bx + radius, py.abs() - by + radius);
            let far = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            let (nx, ny) = if qx > 0.0 && qy > 0.0 {
                let l = qx.hypot(qy).max(0.001);
                (qx / l, qy / l)
            } else if qx > qy {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            };
            let e = (1.0 + far / depth).clamp(0.0, 1.0);
            let bend = 1.0 - (1.0 - e * e).max(0.0).sqrt();
            let to = |n: f32, p: f32| ((0.5 - 0.5 * n * p.signum() * bend) * 255.0).round() as u8;
            map.extend([0, to(ny, py), to(nx, px), 255]);
            mask.extend([((0.5 - far).clamp(0.0, 1.0) * 255.0) as u8; 4]);
        }
    }
    (map, mask)
}

fn set_u32(e: &ID2D1Effect, index: u32, v: u32) -> Result<()> {
    unsafe { e.SetValue(index, D2D1_PROPERTY_TYPE_UNKNOWN, &v.to_ne_bytes()) }
}

impl Painter {
    /// Puts the light at a place on a surface of this size, all in device pixels.
    pub fn light(&mut self, at: (f32, f32), w: f32, h: f32, k: f32) {
        let to = |p: f32, size: f32| (p / size.max(1.0) * 2.0 - 1.0).clamp(-1.0, 1.0);
        (self.glass.lamp, self.glass.k) = ((to(at.0, w), to(at.1, h)), k);
    }

    /// Keeps what has been drawn in `area` so far, for the panes that follow. Not while clipping.
    pub fn behind(&mut self, area: D2D_RECT_F) {
        self.glass.at = self.snapshot(area).ok();
    }
    fn snapshot(&mut self, area: D2D_RECT_F) -> Result<(f32, f32)> {
        unsafe {
            let full = self.dc.GetPixelSize();
            let from = D2D_RECT_U {
                left: area.left.max(0.0) as u32,
                top: area.top.max(0.0) as u32,
                right: (area.right.max(0.0).ceil() as u32).min(full.width),
                bottom: (area.bottom.max(0.0).ceil() as u32).min(full.height),
            };
            if from.right <= from.left || from.bottom <= from.top {
                return Err(E_INVALIDARG.into());
            }
            let size = (from.right - from.left, from.bottom - from.top);
            let (format, sigma) = (self.dc.GetPixelFormat(), SOFT * self.glass.k);
            if self.glass.behind.as_ref().is_none_or(|b| b.size != size || b.format != format || b.sigma != sigma) {
                // The panes still point at the old picture.
                self.glass.clear();
                let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: format, dpiX: 96.0, dpiY: 96.0, ..Default::default() };
                let scene = self.dc.CreateBitmap(D2D_SIZE_U { width: size.0, height: size.1 }, None, 0, &props)?;
                let blur = self.effect(&CLSID_D2D1GaussianBlur, &scene)?;
                set_f32(&blur, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, &[sigma])?;
                set_u32(&blur, D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32, D2D1_BORDER_MODE_HARD.0 as u32)?;
                let soft = self.offscreen(size.0, size.1)?;
                self.glass.behind = Some(Behind { scene, soft, size, format, sigma, blur });
            }
            let Some(b) = &self.glass.behind else { return Err(E_FAIL.into()) };
            b.scene.CopyFromRenderTarget(None, &self.dc, Some(&from))?;
            self.aux.SetTarget(&b.soft);
            self.aux.BeginDraw();
            self.aux.Clear(Some(&color(Rgb::BLACK, 0.0)));
            let drawn = b.blur.GetOutput().map(|o| {
                self.aux.DrawImage(&o, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER)
            });
            let ended = self.aux.EndDraw(None, None);
            self.aux.SetTarget(None);
            drawn.and(ended)?;
            Ok((from.left as f32, from.top as f32))
        }
    }

    fn make_pane(&self, soft: &ID2D1Bitmap1, w: u32, h: u32, radius: f32) -> Result<Pane> {
        let depth = (DEPTH * self.glass.k).min(w.min(h) as f32 / 2.0).max(1.0);
        let (map, mask) = lens(w, h, radius, depth);
        let (map, mask) = (self.image(w, h, &map)?, self.image(w, h, &mask)?);
        unsafe {
            let shift = self.dc.CreateEffect(&CLSID_D2D12DAffineTransform)?;
            shift.SetInput(0, soft, true);
            set_u32(&shift, D2D1_2DAFFINETRANSFORM_PROP_BORDER_MODE.0 as u32, D2D1_BORDER_MODE_HARD.0 as u32)?;
            let bend = self.dc.CreateEffect(&CLSID_D2D1DisplacementMap)?;
            bend.SetInput(0, &shift.GetOutput()?, true);
            bend.SetInput(1, &map, true);
            set_f32(&bend, D2D1_DISPLACEMENTMAP_PROP_SCALE.0 as u32, &[2.0 * REACH * depth])?;
            set_u32(&bend, D2D1_DISPLACEMENTMAP_PROP_X_CHANNEL_SELECT.0 as u32, D2D1_CHANNEL_SELECTOR_R.0 as u32)?;
            set_u32(&bend, D2D1_DISPLACEMENTMAP_PROP_Y_CHANNEL_SELECT.0 as u32, D2D1_CHANNEL_SELECTOR_G.0 as u32)?;
            let cut = self.dc.CreateEffect(&CLSID_D2D1AlphaMask)?;
            cut.SetInput(0, &bend.GetOutput()?, true);
            cut.SetInput(1, &mask, true);
            let fade = self.dc.CreateEffect(&CLSID_D2D1Opacity)?;
            fade.SetInput(0, &cut.GetOutput()?, true);
            Ok(Pane { shift, bend, fade })
        }
    }
    fn refract(&mut self, r: D2D_RECT_F, radius: f32, a: f32) -> Result<()> {
        let (Some(at), Some(b)) = (self.glass.at, &self.glass.behind) else { return Err(E_FAIL.into()) };
        let (w, h) = ((r.right - r.left).round().max(2.0) as u32, (r.bottom - r.top).round().max(2.0) as u32);
        let id = (w, h, radius.round() as u32);
        if !self.glass.panes.contains_key(&id) {
            let made = self.make_pane(&b.soft.clone(), w, h, radius)?;
            // Panes that stretch or a window being resized leave many sizes behind.
            if self.glass.panes.len() > 40 {
                self.glass.panes.clear();
            }
            self.glass.panes.insert(id, made);
        }
        let pane = &self.glass.panes[&id];
        set_f32(
            &pane.shift,
            D2D1_2DAFFINETRANSFORM_PROP_TRANSFORM_MATRIX.0 as u32,
            &[1.0, 0.0, 0.0, 1.0, at.0 - r.left, at.1 - r.top],
        )?;
        set_f32(&pane.fade, D2D1_OPACITY_PROP_OPACITY.0 as u32, &[a.clamp(0.0, 1.0)])?;
        debug_assert!(unsafe { pane.bend.GetInputCount() } == 2);
        unsafe {
            let to = Vector2 { X: r.left, Y: r.top };
            let area = rect(0.0, 0.0, w as f32, h as f32);
            let out = pane.fade.GetOutput()?;
            self.dc.DrawImage(&out, Some(&to), Some(&area), D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
        }
        Ok(())
    }

    /// A pane of glass, with `strength` (0..1) of its tint over what is behind it.
    pub fn pane(&mut self, r: D2D_RECT_F, radius: f32, tint: Rgb, strength: f32, a: f32) {
        if a <= 0.003 {
            return;
        }
        // Nothing to look through: a little more colour keeps the text on it readable.
        let strength = if self.refract(r, radius, a).is_ok() { strength } else { strength.max(0.8) };
        self.fill(r, radius, tint, strength * a);
        self.shine(r, radius, 0.05, a);
        self.rim(r, radius, 0.0, a);
    }

    /// A small drop of clear glass, for knobs.
    pub fn bead(&mut self, r: D2D_RECT_F, a: f32) {
        if a <= 0.003 {
            return;
        }
        let radius = (r.bottom - r.top).min(r.right - r.left) / 2.0;
        let top = ((r.left + r.right) / 2.0, r.top);
        let stops = [(0.0, Rgb::WHITE, 0.42 * a), (0.4, Rgb::WHITE, 0.10 * a), (0.7, Rgb::WHITE, 0.08 * a), (1.0, Rgb::WHITE, 0.30 * a)];
        if let Ok(g) = self.gradient(top, (top.0, r.bottom), &stops) {
            unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &g) }
        }
        self.shine(r, radius, 0.16, a);
        self.rim(r, radius, 0.25, a);
    }

    /// A soft band of light across the pane, where the lamp is.
    fn shine(&self, r: D2D_RECT_F, radius: f32, strength: f32, a: f32) {
        let w = r.right - r.left;
        let at = r.left + w * (0.5 + 0.5 * self.glass.lamp.0);
        let wide = (w * 0.35).max(1.0);
        let white = Rgb::WHITE;
        let stops = [(0.0, white, 0.0), (0.5, white, strength * a), (1.0, white, 0.0)];
        if let Ok(g) = self.gradient((at - wide, r.top), (at + wide, r.top + (r.bottom - r.top) * 0.3), &stops) {
            unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &g) }
        }
    }
    /// The edge catches the light on the side of the lamp, and a little on the far side.
    fn rim(&self, r: D2D_RECT_F, radius: f32, more: f32, a: f32) {
        let (x, y) = self.glass.lamp;
        let (sin, cos) = (-120.0 + 110.0 * x.max(-0.5) + 50.0 * y).to_radians().sin_cos();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let (cx, cy) = (r.left + w / 2.0, r.top + h / 2.0);
        let long = (cos.abs() * w + sin.abs() * h) / 2.0;
        let white = Rgb::WHITE;
        let stops = [
            (0.0, white, (0.30 + more) * a),
            (0.35, white, (0.10 + more * 0.6) * a),
            (0.65, white, (0.12 + more * 0.6) * a),
            (1.0, white, (0.62 + more) * a),
        ];
        let Ok(g) = self.gradient((cx - cos * long, cy - sin * long), (cx + cos * long, cy + sin * long), &stops) else { return };
        let k = self.glass.k;
        let inner = D2D_RECT_F { left: r.left + k / 2.0, top: r.top + k / 2.0, right: r.right - k / 2.0, bottom: r.bottom - k / 2.0 };
        let radius = (radius - k / 2.0).max(0.0);
        unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: inner, radiusX: radius, radiusY: radius }, &g, k, None) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_bends_only_its_edge_and_inwards() {
        let (w, h) = (120, 40);
        let (map, mask) = lens(w, h, 20.0, 16.0);
        let at = |x: u32, y: u32| ((y * w + x) * 4) as usize;
        // Red is x, green is y; the middle is left alone.
        let mid = at(60, 20);
        assert!(map[mid + 2].abs_diff(128) <= 1 && map[mid + 1].abs_diff(128) <= 3);
        assert!(map[at(0, 20) + 2] > 200, "the left edge looks right");
        assert!(map[at(119, 20) + 2] < 55, "the right edge looks left");
        assert!(map[at(60, 0) + 1] > 200 && map[at(60, 39) + 1] < 55);
        assert_eq!((mask[at(0, 0) + 3], mask[mid + 3]), (0, 255));
    }

    #[test]
    fn glass_blurs_what_is_behind_it() {
        let mut p = Painter::new().unwrap();
        let target = p.offscreen(200, 100).unwrap();
        p.begin(&target);
        p.fill(rect(0.0, 0.0, 200.0, 100.0), 0.0, Rgb::BLACK, 1.0);
        p.fill(rect(100.0, 0.0, 100.0, 100.0), 0.0, Rgb::WHITE, 1.0);
        p.light((0.0, 0.0), 200.0, 100.0, 1.0);
        p.behind(rect(0.0, 10.0, 200.0, 90.0));
        assert!(p.glass.at.is_some(), "no snapshot");
        p.pane(rect(40.0, 20.0, 120.0, 60.0), 20.0, Rgb::BLACK, 0.0, 1.0);
        p.end().unwrap();
        let px = p.read(&target).unwrap();
        let at = |x: usize, y: usize| px[(y * 200 + x) * 4];
        assert!((60..220).contains(&at(98, 50)), "{} is not soft", at(98, 50));
        assert_eq!((at(98, 5), at(102, 5)), (0, 255), "outside it stays sharp");
        assert!(at(150, 50) > 235 && at(60, 50) < 40, "{} {}", at(150, 50), at(60, 50));
        // The next frame starts without it.
        p.begin(&target);
        assert!(p.glass.at.is_none());
        p.end().unwrap();
    }
}
