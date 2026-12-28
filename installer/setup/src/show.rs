//! The animation: a moon rises, stars rush past while files are copied, and the ring bursts when done.
use crate::config::{Palette, Rgb};
use crate::install::Work;
use crate::painter::{Align, LINE_H, Painter, rect};
use std::f32::consts::TAU;
use std::path::PathBuf;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::core::Result;
use windows_numerics::Matrix3x2;

pub const W: f32 = 900.0;
pub const H: f32 = 590.0;
/// The middles of the memory limit's two buttons.
const LESS: f32 = W / 2.0 - 10.0;
const MORE: f32 = W / 2.0 + 100.0;
const TITLE: &str = "Segoe UI Variable Display";
const UI: &str = "Segoe UI Variable Text";
const MOON: (f32, f32) = (W / 2.0, 178.0);
const TICKS: usize = 120;
const RING: f32 = 104.0;
const GREY: Rgb = Rgb(0.62, 0.59, 0.57);
const SOFT: Rgb = Rgb(0.93, 0.91, 0.89);
pub const PAL: Palette = Palette {
    lyric: Rgb(0.961, 0.549, 0.604),
    accent: Rgb(0.702, 0.094, 0.247),
    glow_a: Rgb(1.0, 0.18, 0.478),
    glow_b: Rgb(0.847, 0.078, 0.18),
};
const LINES: [&str; 4] = ["Hanging up the moon", "Waking the stars", "Teaching words to dance", "Keeping the ads out"];
const LINE_TIME: f32 = 2.3;

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}
fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}
/// Fixed "random" number in 0..1.
fn rnd(i: usize, k: u32) -> f32 {
    let x = (i as u32).wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA6B);
    let x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((x ^ (x >> 13)) & 0xFFFF) as f32 / 65535.0
}

#[derive(Clone, PartialEq)]
pub enum Phase {
    Welcome,
    Installing,
    Done,
    Failed([String; 2]),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    Main,
    Close,
    Shortcut,
    Folder,
    Less,
    More,
}

/// Everything on screen follows from this.
pub struct Show {
    pub phase: Phase,
    pub age: f32,
    pub t: f32,
    pub progress: f32,
    pub shortcut: bool,
    /// The most memory NightRust may use, in MB.
    pub memory: u32,
    pub folder: PathBuf,
    /// The folder last picked cannot be used.
    pub refused: bool,
    pub update: bool,
    pub webview2: bool,
    pub preview: bool,
    /// Windows' "Animation effects" setting is off.
    pub still: bool,
    /// Where the pointer is, in layout units.
    pub mouse: (f32, f32),
    travel: f32,
    speed: f32,
    hover: [f32; 6],
    knob: f32,
}

impl Show {
    /// The memory limit one step up or down.
    pub fn memory_after(&self, more: bool) -> u32 {
        let m = if more { self.memory + 50 } else { self.memory.saturating_sub(50) };
        m.clamp(crate::config::LEAST_MEMORY, self.memory.max(2000))
    }

    pub fn new(update: bool, shortcut: bool, webview2: bool, preview: bool, still: bool) -> Show {
        let knob = shortcut as u8 as f32;
        let mouse = (-1.0, -1.0);
        let phase = Phase::Welcome;
        Show { phase, age: 0.0, t: 0.0, progress: 0.0, shortcut, memory: crate::install::memory(), folder: crate::install::usual_folder(), refused: false, update, webview2, preview, still, mouse, travel: 0.0, speed: 0.02, hover: [0.0; 6], knob }
    }

    pub fn go(&mut self, phase: Phase) {
        if phase == Phase::Installing {
            self.progress = 0.0;
        }
        self.phase = phase;
        self.age = 0.0;
    }

    /// Clickable areas of the current screen.
    pub fn hits(&self) -> Vec<(Hit, D2D_RECT_F)> {
        let close = (Hit::Close, rect(W - 52.0, 14.0, 36.0, 36.0));
        let mid = |w: f32| rect((W - w) / 2.0, 424.0, w, 46.0);
        match self.phase {
            Phase::Installing => vec![],
            Phase::Welcome => {
                let mut v = vec![close, (Hit::Main, mid(200.0)), (Hit::Shortcut, rect(W / 2.0 - 120.0, 482.0, 240.0, 30.0))];
                v.push((Hit::Less, rect(LESS - 15.0, 512.0, 30.0, 30.0)));
                v.push((Hit::More, rect(MORE - 15.0, 512.0, 30.0, 30.0)));
                // An update has to go where NightRust already is.
                if !self.update {
                    v.push((Hit::Folder, rect(W / 2.0 - 230.0, 544.0, 460.0, 30.0)));
                }
                v
            }
            _ => vec![close, (Hit::Main, mid(200.0))],
        }
    }
    pub fn at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits().into_iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|h| h.0)
    }

    /// `work` is the real installer; without it the progress is made up.
    pub fn step(&mut self, dt: f32, work: Option<&mut Work>) {
        self.t += dt;
        self.age += dt;
        let over = self.at(self.mouse.0, self.mouse.1);
        for (h, hit) in self.hover.iter_mut().zip([Hit::Main, Hit::Close, Hit::Shortcut, Hit::Folder, Hit::Less, Hit::More]) {
            *h += ((over == Some(hit)) as u8 as f32 - *h) * (dt * 14.0).min(1.0);
        }
        self.knob += (self.shortcut as u8 as f32 - self.knob) * (dt * 16.0).min(1.0);
        let mut next = None;
        if self.phase == Phase::Installing {
            // Never faster than four seconds, so the animation can be seen.
            let (goal, result) = match work {
                Some(w) if matches!(w.result, Some(Err(_))) => (self.progress, w.result.take()),
                Some(w) => (if w.result.is_some() { 1.0 } else { w.progress }, w.result.clone()),
                None => (1.0, Some(Ok(()))),
            };
            let limit = if self.preview { 0.11 } else { 0.25 };
            self.progress += ((goal - self.progress) * dt * 6.0).clamp(0.0, limit * dt);
            match result {
                Some(Err(e)) => next = Some(Phase::Failed(e)),
                Some(Ok(())) if self.progress > 0.995 => next = Some(Phase::Done),
                _ => {}
            }
        }
        let goal = if self.phase == Phase::Installing { 0.16 + 0.5 * self.progress } else { 0.018 };
        self.speed += (goal - self.speed) * (dt * 2.2).min(1.0);
        if !self.still {
            self.travel += self.speed * dt;
        }
        if let Some(p) = next {
            self.progress = 1.0;
            self.go(p);
        }
    }
}

/// The moon, sharp and at three strengths of blur. It fills the middle half of each picture.
pub struct Moon([ID2D1Bitmap1; 4]);
impl Moon {
    pub fn new(p: &Painter) -> Result<Moon> {
        const N: u32 = 720;
        let unit = N as f32 / 64.0;
        let mut px = Vec::with_capacity((N * N * 4) as usize);
        for y in 0..N {
            for x in 0..N {
                let (fx, fy) = ((x as f32 + 0.5) / unit - 16.0, (y as f32 + 0.5) / unit - 16.0);
                let disc = ((14.0 - (fx - 15.5).hypot(fy - 16.5)) * unit).clamp(0.0, 1.0);
                let bite = ((11.5 - (fx - 21.0).hypot(fy - 11.5)) * unit).clamp(0.0, 1.0);
                let a = disc * (1.0 - bite);
                let c = PAL.lyric.mix(Rgb::WHITE, 0.35).mix(PAL.lyric.mix(PAL.accent, 0.35), smooth((fx + fy) / 44.0));
                px.extend([c.2, c.1, c.0, 1.0].map(|v| (v * a * 255.0) as u8));
            }
        }
        let sharp = p.image(N, N, &px)?;
        Ok(Moon([p.blurred(&sharp, 6.0)?, p.blurred(&sharp, 18.0)?, p.blurred(&sharp, 46.0)?, sharp]))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&self, p: &Painter, k: f32, blur: f32, a: f32, size: f32, turn: f32, dy: f32, halo: f32) {
        let (sin, cos) = turn.sin_cos();
        let (cx, cy) = (MOON.0, MOON.1 + dy);
        p.transform(Matrix3x2 { M11: cos * k, M12: sin * k, M21: -sin * k, M22: cos * k, M31: cx * k, M32: cy * k });
        let half = size;
        let r = rect(-half, -half, half * 2.0, half * 2.0);
        let [b1, b2, b3, sharp] = &self.0;
        p.draw_bitmap(b3, r, a * halo);
        // Cross-fade between neighbouring strengths.
        let steps = [sharp, b1, b2, b3];
        let x = blur.clamp(0.0, 1.0) * 3.0;
        for (i, b) in steps.into_iter().enumerate() {
            let near = 1.0 - (x - i as f32).abs();
            if near > 0.0 {
                p.draw_bitmap(b, r, a * near);
            }
        }
        p.reset();
    }
}

/// Drawing in layout units: the painter works in pixels, so every frame goes through one scale.
struct Pen<'a> {
    p: &'a mut Painter,
    k: f32,
}
impl std::ops::Deref for Pen<'_> {
    type Target = Painter;
    fn deref(&self) -> &Painter {
        self.p
    }
}
impl Pen<'_> {
    fn r(&self, r: D2D_RECT_F) -> D2D_RECT_F {
        D2D_RECT_F { left: r.left * self.k, top: r.top * self.k, right: r.right * self.k, bottom: r.bottom * self.k }
    }
    fn fill(&self, r: D2D_RECT_F, radius: f32, c: Rgb, a: f32) {
        self.p.fill(self.r(r), radius * self.k, c, a);
    }
    fn stroke(&self, r: D2D_RECT_F, radius: f32, width: f32, c: Rgb, a: f32) {
        self.p.stroke(self.r(r), radius * self.k, width * self.k, c, a);
    }
    fn circle(&self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        self.p.circle(x * self.k, y * self.k, r * self.k, c, a);
    }
    fn line(&self, a: (f32, f32), b: (f32, f32), width: f32, c: Rgb, alpha: f32) {
        let k = self.k;
        self.p.line((a.0 * k, a.1 * k), (b.0 * k, b.1 * k), width * k, c, alpha);
    }
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, s: &str, x: f32, y: f32, size: f32, weight: i32, align: Align, c: Rgb, a: f32) {
        let k = self.k;
        if a > 0.004 {
            self.p.text(s, UI, x * k, y * k, size * k, weight, align, c, a);
        }
    }
    /// Letters melt into place one after another; `out` 0..1 dissolves them again.
    #[allow(clippy::too_many_arguments)]
    fn melt(&mut self, s: &str, y: f32, size: f32, t: f32, gap: f32, out: f32, c: Rgb) {
        if t <= 0.0 || out >= 1.0 {
            return;
        }
        let k = self.k;
        self.p.set_font(TITLE);
        let run = self.p.run(s);
        let left = W / 2.0 - run.w * size / 2.0;
        for (i, g) in run.glyphs.iter().enumerate() {
            let age = t - i as f32 * gap;
            let on = ease_out(age / 0.55);
            let flash = smooth(age / 0.15) * (1.0 - smooth((age - 0.2) / 0.7));
            let (x, y) = (left + g.x * size, y + (1.0 - on) * size * 0.28 - out * size * 0.15);
            let blur = (1.0 - on) + out * 0.8;
            self.p.glyph(&g.text, false, x * k, y * k, size * k, 0.75 + 0.25 * on, blur, c.mix(Rgb::WHITE, flash * 0.7), on * (1.0 - out));
        }
    }
}

pub fn draw(p: &mut Painter, moon: &Moon, k: f32, s: &Show) {
    let mut p = Pen { p, k };
    p.p.fill(rect(0.0, 0.0, W * k, H * k), 0.0, Rgb::BLACK, 1.0);
    let settled = s.still && !s.preview;
    // With animations off every entrance is already over.
    let age = if settled { s.age + 30.0 } else { s.age };
    let first = if settled { s.t + 30.0 } else { s.t };
    let burst = if s.phase == Phase::Done && !settled { age } else { 99.0 };

    // Stars fly outwards from the moon.
    let show = smooth(first / 1.6);
    for i in 0..190 {
        let depth = 0.35 + 0.65 * rnd(i, 1);
        let u = (rnd(i, 2) + s.travel * depth).fract();
        let angle = rnd(i, 3) * TAU;
        let (sin, cos) = angle.sin_cos();
        let d = 60.0 + u * u * 620.0;
        let tail = (s.speed - 0.03).max(0.0) * depth * u * 190.0;
        let twinkle = 0.65 + 0.35 * (s.t * (0.8 + rnd(i, 4) * 1.6) + rnd(i, 5) * TAU).sin();
        let a = smooth(u * 5.0) * depth * twinkle * 0.8 * show;
        let c = SOFT.mix(PAL.lyric, rnd(i, 6) * 0.8);
        let (x, y) = (MOON.0 + cos * d, MOON.1 + sin * d);
        if tail > 0.8 {
            p.line((x - cos * tail, y - sin * tail), (x, y), 0.7 + depth * u, c, a * 0.8);
        } else {
            p.circle(x, y, 0.5 + depth * u * 1.1, c, a);
        }
    }

    // Glow around the window, brighter as the work goes on.
    let level = match s.phase {
        Phase::Installing => 0.3 + 0.6 * s.progress,
        Phase::Done => 0.45 + 0.55 * (1.0 - smooth(burst / 1.6)),
        _ => 0.3,
    };
    edges(&mut p, s.t, level * show);

    // Moon.
    let rise = ease_out((first - 0.15) / 1.5);
    let beat = if s.phase == Phase::Installing { 0.5 + 0.5 * (s.t * 5.0).sin() } else { 0.5 + 0.5 * (s.t * 1.3).sin() };
    let pop = if burst < 1.0 { (burst * TAU / 2.0).sin() * 0.14 * (1.0 - burst) } else { 0.0 };
    let bob = if s.still { 0.0 } else { (s.t * 0.9).sin() * 3.0 };
    let size = 150.0 * (0.82 + 0.18 * rise + pop);
    moon.draw(p.p, k, 1.0 - rise, rise, size, (1.0 - rise) * -0.6, bob + (1.0 - rise) * 40.0, 0.35 + 0.3 * beat);

    // Progress ring, which flies apart at the end.
    let ring_in = if s.phase == Phase::Installing { ease_out(age / 0.7) } else { 1.0 };
    let apart = if s.phase == Phase::Done { ease_out(burst / 1.3) } else { 0.0 };
    if s.phase == Phase::Installing || burst < 1.3 {
        let head = s.progress * TICKS as f32;
        for i in 0..TICKS {
            let u = i as f32 / TICKS as f32;
            let (sin, cos) = (u * TAU - TAU / 4.0).sin_cos();
            let lit = smooth(head - i as f32);
            let near = (1.0 - (head - i as f32).abs() / 9.0).max(0.0) * lit;
            let fly = apart * (90.0 + 260.0 * rnd(i, 7));
            let r = RING + (1.0 - ring_in) * 50.0 + fly;
            let len = 6.0 + 7.0 * near + apart * 12.0;
            let a = ring_in * (1.0 - apart) * (0.16 + 0.84 * lit) * smooth(ring_in * 3.0 - u);
            let at = |r: f32| (MOON.0 + cos * r, MOON.1 + bob + sin * r);
            p.line(at(r), at(r + len), 2.0, GREY.mix(PAL.lyric, lit).mix(Rgb::WHITE, near * 0.7), a);
        }
    }
    if burst < 1.1 {
        let r = RING + ease_out(burst / 1.1) * 420.0;
        let b = rect(MOON.0 - r, MOON.1 - r, r * 2.0, r * 2.0);
        p.stroke(b, r, 2.5, PAL.lyric, 0.6 * (1.0 - smooth(burst / 1.1)));
    }

    // Words and buttons.
    match &s.phase {
        Phase::Welcome => welcome(&mut p, s, age, 0.0),
        Phase::Installing => {
            if s.age < 0.5 && !settled {
                welcome(&mut p, s, 30.0, smooth(s.age / 0.5));
            }
            let t = (s.age - 0.4).max(0.0);
            let i = (t / LINE_TIME) as usize;
            let at = t - i as f32 * LINE_TIME;
            let at = if settled { 1.5 } else { at };
            p.melt(LINES[i % LINES.len()], 316.0, 34.0, at, 0.022, smooth((at - LINE_TIME + 0.35) / 0.35), PAL.lyric);
            let percent = format!("{:.0}%", s.progress * 100.0);
            p.text(&percent, W / 2.0, 382.0, 15.0, 400, Align::Center, GREY, smooth((age - 0.5) / 0.4));
        }
        Phase::Done => {
            p.melt(if s.update { "NightRust is up to date" } else { "NightRust is ready" }, 300.0, 42.0, age - 0.25, 0.03, 0.0, SOFT);
            let a = smooth((age - 1.1) / 0.5);
            if s.webview2 {
                p.text("Put on a song and watch the words.", W / 2.0, 368.0, 16.0, 400, Align::Center, GREY, a);
            } else {
                p.text("The music player also needs Microsoft's free WebView2 Runtime.", W / 2.0, 368.0, 16.0, 400, Align::Center, PAL.lyric, a);
            }
            button(&mut p, s, if s.preview { "Play again" } else { "Open NightRust" }, smooth((age - 1.3) / 0.5));
        }
        Phase::Failed([what, detail]) => {
            p.melt("That did not work", 300.0, 38.0, age, 0.025, 0.0, SOFT);
            let a = smooth((age - 0.5) / 0.4);
            p.text(what, W / 2.0, 358.0, 15.0, 400, Align::Center, SOFT, a);
            p.text(detail, W / 2.0, 384.0, 12.0, 400, Align::Center, GREY, a);
            button(&mut p, s, "Try again", a);
        }
    }

    if s.phase != Phase::Installing {
        let (x, y, h) = (W - 34.0, 32.0, s.hover[1]);
        let a = smooth((first - 1.8) / 0.5);
        p.fill(rect(x - 18.0, y - 18.0, 36.0, 36.0), 8.0, Rgb::WHITE, 0.1 * h * a);
        let c = GREY.mix(Rgb::WHITE, h);
        p.line((x - 5.0, y - 5.0), (x + 5.0, y + 5.0), 1.4, c, a);
        p.line((x - 5.0, y + 5.0), (x + 5.0, y - 5.0), 1.4, c, a);
    }
    if s.preview {
        p.text("Preview, nothing is installed", 24.0, H - 36.0, 12.0, 400, Align::Left, GREY, 0.8);
    }
}

fn welcome(p: &mut Pen, s: &Show, age: f32, out: f32) {
    p.melt("NightRust", 282.0, 58.0, age - 0.8, 0.07, out, SOFT);
    let line = "Your music, with words that move";
    p.text(line, W / 2.0, 366.0, 17.0, 400, Align::Center, GREY, smooth((age - 1.7) / 0.6) * (1.0 - out));
    let a = smooth((age - 2.1) / 0.5) * (1.0 - out);
    button(p, s, if s.update { "Update" } else { "Install" }, a);
    let label = "Desktop shortcut";
    let k = p.k;
    let w = p.p.text_width(label, UI, 14.0 * k, 400) / k;
    let x = (W - w - 48.0) / 2.0;
    let a = smooth((age - 2.3) / 0.5) * (1.0 - out);
    p.text(label, x, 487.0, 14.0, 400, Align::Left, GREY.mix(SOFT, 0.4 + 0.6 * s.hover[2]), a);
    let (tx, ty) = (x + w + 14.0, 488.0);
    p.fill(rect(tx, ty, 34.0, 18.0), 9.0, Rgb(0.17, 0.16, 0.16).mix(PAL.accent, s.knob), a);
    p.circle(tx + 9.0 + 16.0 * s.knob, ty + 9.0, 6.5, GREY.mix(Rgb::WHITE, s.knob), a);

    let a = smooth((age - 2.38) / 0.5) * (1.0 - out);
    p.text("Memory limit", LESS - 24.0, 517.0, 14.0, 400, Align::Right, GREY.mix(SOFT, 0.4), a);
    p.text(&format!("{} MB", s.memory), (LESS + MORE) / 2.0, 517.0, 14.0, 600, Align::Center, SOFT, a);
    for (x, more, h) in [(LESS, false, s.hover[4]), (MORE, true, s.hover[5])] {
        let a = if s.memory == s.memory_after(more) { a * 0.35 } else { a };
        p.circle(x, 527.0, 11.0, Rgb(0.17, 0.16, 0.16).mix(PAL.accent, 0.6 * h), a);
        p.fill(rect(x - 4.5, 526.2, 9.0, 1.6), 0.8, SOFT, a);
        if more {
            p.fill(rect(x - 0.8, 522.5, 1.6, 9.0), 0.8, SOFT, a);
        }
    }

    let a = smooth((age - 2.45) / 0.5) * (1.0 - out);
    let mut wide = |s: &str, weight| p.p.text_width(s, UI, 13.0 * k, weight) / k;
    let (note, link) = match (s.update, s.refused) {
        (true, _) => ("Installed in", ""),
        (_, true) => ("That folder needs administrator rights. Using", "Change"),
        _ => ("Install in", "Change"),
    };
    let (nw, lw) = (wide(note, 400) + 6.0, if link.is_empty() { 0.0 } else { wide(link, 600) + 12.0 });
    let path = shorten(&s.folder.display().to_string(), |t| wide(t, 400) <= 440.0 - nw - lw);
    let pw = wide(&path, 400);
    let x = (W - nw - pw - lw) / 2.0;
    let h = s.hover[3];
    p.text(note, x, 550.0, 13.0, 400, Align::Left, if s.refused { PAL.lyric } else { GREY }, a);
    p.text(&path, x + nw, 550.0, 13.0, 400, Align::Left, SOFT, a);
    p.text(link, x + nw + pw + 12.0, 550.0, 13.0, 600, Align::Left, PAL.lyric.mix(Rgb::WHITE, 0.5 * h), a);
}

/// Leaves out the middle of a path that is too long, keeping the drive and the end.
fn shorten(path: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    if fits(path) {
        return path.into();
    }
    let c: Vec<char> = path.chars().collect();
    let head: String = c.iter().take(3).collect();
    (4..c.len()).map(|i| format!("{head}…{}", c[i..].iter().collect::<String>())).find(|s| fits(s)).unwrap_or(head)
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_paths_lose_their_middle() {
        let short = |s: &str, n| super::shorten(s, |t| t.chars().count() <= n);
        assert_eq!(short("D:\\apps\\nightrust", 40), "D:\\apps\\nightrust");
        assert_eq!(short("D:\\one\\two\\three\\nightrust", 14), "D:\\…\\nightrust");
    }
}

fn button(p: &mut Pen, s: &Show, label: &str, a: f32) {
    let h = s.hover[0];
    let (w, tall) = (200.0 + 8.0 * h, 46.0 + 2.0 * h);
    let y = 447.0 + (1.0 - a) * 10.0;
    p.fill(rect((W - w) / 2.0, y - tall / 2.0, w, tall), 11.0, PAL.lyric.mix(Rgb::WHITE, 0.25 * h), a);
    p.text(label, W / 2.0, y - 16.0 * LINE_H / 2.0, 16.0, 600, Align::Center, Rgb(0.1, 0.03, 0.05), a);
}

/// Light wandering around the window's edge, like the one NightRust puts around the screen.
fn edges(p: &mut Pen, t: f32, level: f32) {
    let k = p.k;
    let (w, h) = (W * k, H * k);
    let total = 2.0 * (w + h);
    let m = |a, b, c, d, x, y| Matrix3x2 { M11: a, M12: b, M21: c, M22: d, M31: x, M32: y };
    let sides = [
        (w, 0.0, m(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)),
        (h, w, m(0.0, 1.0, -1.0, 0.0, w, 0.0)),
        (w, w + h, m(-1.0, 0.0, 0.0, -1.0, w, h)),
        (h, 2.0 * w + h, m(0.0, -1.0, 1.0, 0.0, 0.0, h)),
    ];
    for (len, from, matrix) in sides {
        let stops: Vec<_> = (0..=20)
            .map(|i| {
                let u = i as f32 / 20.0;
                let d = (from + u * len) / total;
                let wave = 0.5 + 0.5 * ((d * 2.0 - t * 0.12) * TAU).sin();
                let mix = 0.5 + 0.5 * ((d - t * 0.05) * TAU).sin();
                (u, PAL.glow_a.mix(PAL.glow_b, mix), level * (0.25 + 0.75 * wave))
            })
            .collect();
        p.p.transform(matrix);
        p.p.glow_edge(len, 1.5 * k, 70.0 * k, &stops);
    }
    p.p.reset();
}
