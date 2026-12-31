//! The settings column on the right of the window: music service, live style previews and controls.
//! It scrolls when the window is too short to show it all.
//! Immediate mode: every frame draws all controls and reports what was changed.
use crate::config::{Config, Design, Edge, FONTS, PRESETS, Palette, Rgb, SERVICES, Service, Style};
use crate::look::Look;
use crate::lyrics::{Song, Status};
use crate::motion::{Feel, Motion, ease_out, key};
use crate::painter::{Align, Painter, rect};
use crate::scene;
use crate::styles::{self, View};
use crate::update;

pub const W: f32 = 372.0;
pub const UI: &str = "Segoe UI Variable Text";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    /// Spotify's check for robots was allowed or kept out.
    SpotifyCheck,
    Night,
    Player,
    /// Another music service was chosen.
    Service,
    /// The ad blocker was switched on or off.
    BlockAds,
    NextDisplay,
    /// Something in the config changed; `done` once the mouse is released.
    Changed,
    Autostart(bool),
    CheckUpdate,
    InstallUpdate,
    /// The version written in Blood was chosen.
    Blood,
}

#[derive(Default)]
pub struct Input {
    pub x: f32,
    pub y: f32,
    pub down: bool,
    /// Pressed since the last frame.
    pub press: bool,
    /// Pressed with the right button since the last frame.
    pub menu: bool,
    /// Wheel movement since the last frame, in logical pixels.
    pub wheel: f32,
}

pub struct Info<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub status: Status,
    pub song: &'a Song,
    pub t: f32,
    pub displays: usize,
    pub autostart: bool,
    pub update: update::State,
}

#[derive(Default)]
pub struct Panel {
    pub input: Input,
    pub motion: Motion,
    drag: Option<&'static str>,
    scroll: f32,
    /// Where the pointer was last, for the light on the glass.
    lamp: (f32, f32),
    shift: Shift,
    /// Height of everything, measured by the previous frame.
    full: f32,
    /// Why the version written in Blood can't be chosen, if it can't.
    pub no_blood: Option<&'static str>,
}

/// The colours in use, gliding over when another design is chosen.
#[derive(Default)]
pub struct Shift {
    design: Option<Design>,
    from: Option<Look>,
    shown: Option<Look>,
    /// How often the design has changed.
    count: f32,
}
impl Shift {
    pub fn look(&mut self, mo: &mut Motion, design: Design, pal: Palette) -> Look {
        if self.design.is_some_and(|d| d != design) {
            (self.from, self.count) = (self.shown, self.count + 1.0);
        }
        self.design = Some(design);
        let k = 1.0 - (self.count - mo.to(key("design shift"), self.count, Feel::Open));
        let to = Look::of(design, pal);
        let now = match self.from {
            Some(from) if k < 1.0 => from.mix(to, k),
            _ => to,
        };
        self.shown = Some(now);
        now
    }
}

/// Shared by the settings and the music library.
pub struct Ui<'a> {
    pub p: &'a mut Painter,
    pub k: f32,
    pub pal: Palette,
    pub look: Look,
    pub input: &'a Input,
    pub drag: &'a mut Option<&'static str>,
    pub mo: &'a mut Motion,
    /// Opacity of what is drawn next.
    pub a: f32,
}

impl Ui<'_> {
    pub fn over(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let i = self.input;
        i.x >= x && i.x < x + w && i.y >= y && i.y < y + h
    }
    pub fn clicked(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.input.press && self.over(x, y, w, h)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, s: &str, x: f32, y: f32, size: f32, weight: i32, align: Align, c: Rgb) {
        let k = self.k;
        if self.p.in_view(y * k, (y + size * 1.5) * k) {
            self.p.text(s, UI, x * k, y * k, size * k, weight, align, c, self.a);
        }
    }
    pub fn fill(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb) {
        let k = self.k;
        if self.p.in_view(y * k, (y + h) * k) {
            self.p.fill(rect(x * k, y * k, w * k, h * k), r * k, c, self.a);
        }
    }
    pub fn stroke(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Rgb) {
        let k = self.k;
        if self.p.in_view(y * k, (y + h) * k) {
            self.p.stroke(rect(x * k, y * k, w * k, h * k), r * k, width * k, c, self.a);
        }
    }
    pub fn circle(&self, x: f32, y: f32, r: f32, c: Rgb) {
        let k = self.k;
        if self.p.in_view((y - r) * k, (y + r) * k) {
            self.p.circle(x * k, y * k, r * k, c, self.a);
        }
    }
    /// Floating glass; `tint` is how much of the dark colour lies over what is behind it.
    /// The ground of a floating bar or button: glass, a tinted surface, or a plain one.
    pub fn glass(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, tint: f32) {
        let look = self.look;
        if look.you {
            return self.fill(x, y, w, h, r, look.card);
        }
        if look.flat {
            return self.fill(x, y, w, h, r.min(10.0), look.raised);
        }
        let k = self.k;
        if self.p.in_view(y * k, (y + h) * k) {
            self.p.pane(rect(x * k, y * k, w * k, h * k), r * k, look.raised, tint, self.a);
        }
    }
    pub fn bead(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if self.look.you || self.look.flat {
            return;
        }
        let k = self.k;
        if self.p.in_view(y * k, (y + h) * k) {
            self.p.bead(rect(x * k, y * k, w * k, h * k), self.a);
        }
    }
    /// The knob of a slider around `x`, `y`; `grown` (0..1) while pointed at or held.
    pub fn knob(&mut self, x: f32, y: f32, grown: f32, c: Rgb) {
        let look = self.look;
        if look.flat {
            return self.circle(x, y, 5.0 + 2.0 * grown, look.text);
        }
        let (w, h) = (20.0 + 6.0 * grown, 13.0 + 4.0 * grown);
        self.fill(x - w / 2.0, y - h / 2.0, w, h, h / 2.0, look.raised.mix(c, 0.35));
        // The filled part of the bar, seen through the glass.
        self.fill(x - w / 2.0 + 3.0, y - 2.5, w / 2.0, 5.0, 2.5, c);
        self.bead(x - w / 2.0, y - h / 2.0, w, h);
    }
    /// Material's slider: a bar for a handle, with a gap on both sides. `t` is how thick the track is.
    /// While `wave` (0..1) is up, the part before the handle runs along as a wave.
    #[allow(clippy::too_many_arguments)]
    pub fn bar(&mut self, x: f32, y: f32, w: f32, u: f32, t: f32, grown: f32, wave: f32) {
        let look = self.look;
        let at = x + 2.0 + (w - 4.0) * u.clamp(0.0, 1.0);
        let (left, right) = (at - 6.0 - x, x + w - at - 6.0);
        if right > 1.0 {
            self.fill(at + 6.0, y - t / 2.0, right, t, t.min(right) / 2.0, look.pick);
        }
        if left > 1.0 && wave > 0.01 {
            let (k, a, time) = (self.k, self.a, self.mo.flow());
            let end = x + left - t / 2.0;
            let place = |px: f32| {
                // The wave dies down towards the handle.
                let high = 3.0 * wave * ((end - px) / 14.0).clamp(0.0, 1.0);
                (px * k, (y + high * ((px - x) / 24.0 - time * 0.7).mul_add(std::f32::consts::TAU, 0.0).sin()) * k)
            };
            let mut px = x + t / 2.0;
            let mut last = place(px);
            self.p.circle(last.0, last.1, t / 2.0 * k, look.main, a);
            while px < end {
                px = (px + 1.5).min(end);
                let next = place(px);
                self.p.line(last, next, t * k, look.main, a);
                self.p.circle(next.0, next.1, t / 2.0 * k, look.main, a);
                last = next;
            }
        } else if left > 1.0 {
            self.fill(x, y - t / 2.0, left, t, t.min(left) / 2.0, look.main);
        }
        let (wide, tall) = (4.0 - 1.0 * grown.clamp(0.0, 1.0), t + 10.0 + 3.0 * grown);
        self.fill(at - wide / 2.0, y - tall / 2.0, wide, tall, wide / 2.0, look.main);
    }
    /// A row of choices with a marker that moves between them. Returns another one that was clicked.
    fn choices(&mut self, id: &'static str, names: &[&str], chosen: usize, x: f32, y: f32, w: f32) -> Option<usize> {
        let look = self.look;
        self.glass(x, y, w, 36.0, 18.0, 0.5);
        let each = (w - 4.0) / names.len() as f32;
        let places: Vec<_> = (0..names.len()).map(|n| (x + 2.0 + n as f32 * each, each)).collect();
        // Scrolling moves the row up and down only, so the drop follows sideways changes alone.
        let under = self.drop(id, &places, chosen, y + 2.0, 32.0);
        let mut hit = None;
        for (n, name) in names.iter().enumerate() {
            let fx = places[n].0;
            let over = self.over(fx, y, each, 36.0);
            let lit = self.hover(key((id, n)), over || n == chosen);
            self.text(name, fx + each / 2.0, y + 9.0, 13.5, 600, Align::Center, look.muted.mix(look.text, lit).mix(look.on_pick, under[n]));
            if self.clicked(fx, y, each, 36.0) && n != chosen {
                hit = Some(n);
            }
        }
        hit
    }
    /// One of several choices in a grid. Returns whether it was clicked.
    fn chip(&mut self, name: &str, family: &str, on: bool, x: f32, y: f32) -> bool {
        let (look, k) = (self.look, self.k);
        let id = key(("chip", name));
        let over = self.over(x, y, 108.0, 32.0);
        let hover = self.hover(id, over);
        let lit = self.mo.to(key((id, "on")), on as u8 as f32, Feel::Fade);
        let s = self.press(id, over, 0.05);
        self.grow(x, y, 108.0, 32.0, s);
        if look.you {
            // The chosen one is rounder.
            self.fill(x, y, 108.0, 32.0, 9.0 + 7.0 * lit, look.card.mix(look.high, hover).mix(look.pick, lit));
        } else {
            self.fill(x, y, 108.0, 32.0, 8.0, look.bg.mix(look.line, lit.max(hover * 0.6)));
            self.stroke(x, y, 108.0, 32.0, 8.0, 1.0, look.line.mix(look.accent, lit));
        }
        let c = look.muted.mix(if look.you { look.on_pick } else { look.text }, lit);
        self.p.text(name, family, (x + 54.0) * k, (y + 7.5) * k, 12.5 * k, 600, Align::Center, c, self.a);
        self.p.reset();
        self.clicked(x, y, 108.0, 32.0)
    }
    /// The marker of a row of choices: a light pill that lifts into a drop of glass and stretches on
    /// its way to another one. Returns how much of it lies under each of `places` (left, width).
    pub fn drop(&mut self, id: &str, places: &[(f32, f32)], on: usize, y: f32, h: f32) -> Vec<f32> {
        let look = self.look;
        let (left, wide) = places[on];
        if look.flat {
            let l = self.mo.to(key((id, "left")), left, Feel::Glide);
            let r = self.mo.to(key((id, "right")), left + wide, Feel::Glide);
            self.fill(l, y, r - l, h, 8.0, look.pick);
            return places.iter().map(|&(x, w)| ((r.min(x + w) - l.max(x)) / w.min(wide)).clamp(0.0, 1.0) * self.a).collect();
        }
        let (a, b) = (key((id, "left")), key((id, "right")));
        let right = left + wide;
        let onward = self.mo.at(a).is_some_and(|x| left > x);
        let l = self.mo.to(a, left, if onward { Feel::Trail } else { Feel::Lead });
        let r = self.mo.to(b, right, if onward { Feel::Lead } else { Feel::Trail }).max(l + h * 0.6);
        let away = (l - left).abs().max((r - right).abs()) > 5.0;
        let lift = self.mo.to(key((id, "lift")), away as u8 as f32, Feel::Snappy).clamp(0.0, 1.1);
        // The longer the thinner, as if there were only so much of it.
        let thin = ((r - l) / wide - 1.0).clamp(0.0, 1.0) * 0.16;
        let tall = h * (1.0 - thin) + 5.0 * lift;
        let top = y + (h - tall) / 2.0;
        let solid = if look.you { 1.0 } else { 1.0 - 0.88 * lift.min(1.0) };
        self.faded(solid, |ui| ui.fill(l, top, r - l, tall, tall / 2.0, look.pick));
        self.faded(lift.min(1.0), |ui| ui.bead(l, top, r - l, tall));
        let shown = solid * self.a;
        places.iter().map(|&(x, w)| ((r.min(x + w) - l.max(x)) / w.min(wide)).clamp(0.0, 1.0).powi(2) * shown).collect()
    }
    /// Draws with only part of the present opacity.
    pub fn faded(&mut self, a: f32, draw: impl FnOnce(&mut Self)) {
        let before = self.a;
        self.a *= a;
        if self.a > 0.003 {
            draw(self);
        }
        self.a = before;
    }
    /// How far the pointer's highlight has come, 0..1.
    pub fn hover(&mut self, id: u64, over: bool) -> f32 {
        self.mo.to(key((id, "hover")), over as u8 as f32, Feel::Fade)
    }
    /// The size of something being pressed: `depth` smaller while held, with a small bounce back.
    pub fn press(&mut self, id: u64, over: bool, depth: f32) -> f32 {
        let held = over && (self.input.down || self.input.press);
        1.0 - depth * self.mo.to(key((id, "press")), held as u8 as f32, Feel::Snappy)
    }
    /// What is drawn until `reset` is `s` times as large, around the middle of this box.
    pub fn grow(&self, x: f32, y: f32, w: f32, h: f32, s: f32) {
        self.p.grow((x + w / 2.0) * self.k, (y + h / 2.0) * self.k, s);
    }
    pub fn toggle(&mut self, x: f32, y: f32, w: f32, label: &str, on: &mut bool) -> bool {
        let look = self.look;
        let hit = self.clicked(x, y, w, TOGGLE);
        if hit {
            *on = !*on;
        }
        let id = key(("toggle", label));
        let over = self.over(x, y, w, TOGGLE);
        let hover = self.hover(id, over);
        let u = self.mo.to(key((id, "on")), *on as u8 as f32, Feel::Snappy);
        let lit = self.mo.to(key((id, "lit")), *on as u8 as f32, Feel::Fade);
        // The knob gets wider while it is held.
        let wide = (1.0 - self.press(id, over, 1.0)).clamp(0.0, 1.2) * 3.0;
        self.text(label, x, y + 7.0, 13.5, 400, Align::Left, look.text);
        if look.you {
            let (tx, my) = (x + w - 40.0, y + TOGGLE / 2.0);
            self.fill(tx, my - 12.0, 40.0, 24.0, 12.0, look.card.mix(look.high, hover).mix(look.main, lit));
            self.faded(1.0 - lit, |ui| ui.stroke(tx + 0.75, my - 11.25, 38.5, 22.5, 11.25, 1.5, look.muted));
            // The thumb is larger when on, and larger still while held.
            let r = 6.0 + 3.0 * u.clamp(0.0, 1.1) + 0.5 * wide;
            let cx = tx + 12.0 + 16.0 * u;
            self.circle(cx, my, r, look.muted.mix(look.on_main, lit));
            let (k, a) = (self.k, self.a * lit);
            let at = |dx: f32, dy: f32| ((cx + dx) * k, (my + dy) * k);
            self.p.line(at(-3.6, 0.2), at(-1.1, 2.8), 1.7 * k, look.main, a);
            self.p.line(at(-1.6, 2.8), at(3.8, -2.8), 1.7 * k, look.main, a);
            return hit;
        }
        let tx = x + w - 36.0;
        self.fill(tx, y + 6.0, 36.0, 20.0, 10.0, look.line.mix(Rgb::WHITE, hover * 0.08).mix(self.pal.accent, lit));
        let left = tx + 3.0 + u * 16.0 - wide * lit;
        let on = if look.flat { Rgb::WHITE } else { self.pal.accent.mix(Rgb::WHITE, 0.45) };
        self.fill(left, y + 9.0, 14.0 + wide, 14.0, 7.0, look.muted.mix(on, lit));
        self.bead(left, y + 9.0, 14.0 + wide, 14.0);
        hit
    }
    #[allow(clippy::too_many_arguments)]
    pub fn slider(&mut self, x: f32, y: f32, w: f32, label: &'static str, shown: &str, v: &mut f32, lo: f32, hi: f32) -> bool {
        let look = self.look;
        if self.clicked(x - 6.0, y + 16.0, w + 12.0, 24.0) {
            *self.drag = Some(label);
        }
        let mut changed = false;
        let held = *self.drag == Some(label);
        if held {
            let to = lo + ((self.input.x - x) / w).clamp(0.0, 1.0) * (hi - lo);
            changed = to != *v;
            *v = to;
        }
        self.text(label, x, y, 13.0, 400, Align::Left, look.text);
        self.text(shown, x + w, y, 13.0, 400, Align::Right, look.muted);
        let u = ((*v - lo) / (hi - lo)).clamp(0.0, 1.0);
        let near = held || (self.drag.is_none() && self.over(x - 6.0, y + 16.0, w + 12.0, 24.0));
        let size = if held { 1.0 } else if near { 0.5 } else { 0.0 };
        let grown = self.mo.to(key(("knob", label)), size, Feel::Snappy);
        if look.you {
            self.bar(x, y + 29.0, w, u, 8.0, grown, 0.0);
            return changed;
        }
        self.fill(x, y + 26.0, w, 4.0, 2.0, look.line);
        self.fill(x, y + 26.0, (w * u).max(4.0), 4.0, 2.0, look.accent);
        self.knob(x + w * u, y + 28.0, grown, look.accent);
        changed
    }
    pub fn button(&mut self, x: f32, y: f32, w: f32, label: &str, primary: bool) -> bool {
        let look = self.look;
        let id = key(("button", label));
        let over = self.over(x, y, w, 34.0);
        let hover = self.hover(id, over);
        let s = self.press(id, over, 0.05);
        let (bg, fg) = if primary {
            (look.accent.mix(Rgb::WHITE, hover * 0.25), look.on_main)
        } else {
            (look.line, look.text)
        };
        if look.you {
            // Pressing squares the corners instead of shrinking it.
            let r = 17.0 - 9.0 * ((1.0 - s) / 0.05).clamp(0.0, 1.1);
            let (bg, fg) = if primary { (look.main, look.on_main) } else { (look.pick, look.on_pick) };
            self.fill(x, y, w, 34.0, r, bg.mix(fg, 0.1 * hover));
            self.text(label, x + w / 2.0, y + 8.0, 13.5, 600, Align::Center, fg);
            return self.clicked(x, y, w, 34.0);
        }
        self.grow(x, y, w, 34.0, s);
        if look.flat {
            self.fill(x, y, w, 34.0, 8.0, if primary { bg } else { bg.mix(Rgb::WHITE, hover * 0.08) });
        } else if primary {
            self.fill(x, y, w, 34.0, 17.0, bg);
        } else {
            self.glass(x, y, w, 34.0, 17.0, 0.45);
            self.faded(hover * 0.08, |ui| ui.fill(x, y, w, 34.0, 17.0, Rgb::WHITE));
        }
        self.text(label, x + w / 2.0, y + 8.0, 13.5, 600, Align::Center, fg);
        self.p.reset();
        self.clicked(x, y, w, 34.0)
    }
    fn heading(&mut self, s: &str, y: f32) {
        let look = self.look;
        self.text(s, X, y, 13.0, 600, Align::Left, look.text);
    }
    /// Keycaps, ending at `right`.
    fn keys(&mut self, keys: &str, mut right: f32, y: f32) {
        let look = self.look;
        for name in keys.split('+').rev() {
            let w = (self.p.text_width(name, UI, 11.0 * self.k, 600) / self.k + 12.0).max(22.0);
            right -= w;
            self.fill(right, y, w, 20.0, 5.0, look.raised);
            self.stroke(right, y, w, 20.0, 5.0, 1.0, look.line);
            self.text(name, right + w / 2.0, y + 2.5, 11.0, 600, Align::Center, look.muted);
            right -= 4.0;
        }
    }
}

/// The light on the glass drifts after the pointer, and stays where that left.
pub fn lamp(p: &mut Painter, mo: &mut Motion, at: &mut (f32, f32), input: &Input, w: f32, h: f32, k: f32) {
    if input.x >= 0.0 {
        *at = (input.x, input.y);
    }
    let x = mo.to(key("lamp x"), at.0, Feel::Glide);
    let y = mo.to(key("lamp y"), at.1, Feel::Glide);
    p.light((x * k, y * k), w * k, h * k, k);
}

const X: f32 = 20.0;
/// Height of a row with a switch.
const TOGGLE: f32 = 32.0;
/// Below the switch for direct.rs.
const DISCLAIMER: [&str; 4] = [
    "Uses your Spotify sign-in the way its web player",
    "does. Spotify hasn't approved this: it may break its",
    "terms, put your account at risk or stop working.",
    "Use it at your own risk. Songs play as before.",
];

impl Panel {
    /// `k` is device pixels per logical pixel, `h` the visible height in logical pixels.
    pub fn draw(&mut self, p: &mut Painter, k: f32, h: f32, cfg: &mut Config, pal: Palette, info: &Info) -> Vec<Action> {
        let mut out = Vec::new();
        if !self.input.down {
            self.drag = None;
        }
        let hidden = (self.full - h).max(0.0);
        self.scroll -= std::mem::take(&mut self.input.wheel);
        let bar = (h * h / self.full.max(1.0)).max(36.0);
        if hidden > 0.0 && self.input.press && self.input.x > W - 14.0 {
            self.drag = Some("scroll");
        }
        if self.drag == Some("scroll") {
            self.scroll = (self.input.y - bar / 2.0) / (h - bar).max(1.0) * hidden;
        }
        self.scroll = self.scroll.clamp(0.0, hidden);
        let scrolling = self.drag == Some("scroll");
        self.motion.begin();
        let look = self.shift.look(&mut self.motion, cfg.design, pal);
        p.fill(rect(0.0, 0.0, W * k, h * k), 0.0, look.bg, 1.0);
        let scroll = self.motion.to(key("scroll"), self.scroll, Feel::Glide);
        lamp(p, &mut self.motion, &mut self.lamp, &self.input, W, h, k);
        let mut ui = Ui { p, k, pal, look, input: &self.input, drag: &mut self.drag, mo: &mut self.motion, a: 1.0 };
        let mut changed = false;
        let (x, w) = (X, 332.0);
        let mut y = 20.0 - scroll;

        // ---- a new version ----
        let news = match &info.update {
            update::State::Available(r) => Some(format!("Nightline {} is ready", r.version)),
            update::State::Downloading(k) => Some(format!("Downloading the update… {:.0}%", k * 100.0)),
            update::State::Installing => Some("Installing, Nightline will reopen…".into()),
            _ => None,
        };
        if let Some(news) = news {
            ui.text(&news, x, y + 8.0, 13.5, 600, Align::Left, look.accent);
            if matches!(info.update, update::State::Available(_)) && ui.button(x + w - 96.0, y, 96.0, "Update", true) {
                out.push(Action::InstallUpdate);
            }
            y += 48.0;
        }

        // ---- music service ----
        ui.heading("Music player", y);
        y += 24.0;
        let chosen = SERVICES.iter().position(|s| s.1 == cfg.service).unwrap_or(0);
        if let Some(n) = ui.choices("service", &SERVICES.map(|s| s.0), chosen, x, y, w) {
            cfg.service = SERVICES[n].1;
            changed = true;
            out.push(Action::Service);
        }
        y += 56.0;
        if cfg.service == Service::Spotify {
            // Without it Spotify's own page is shown.
            let mut ours = cfg.built_in();
            if ui.toggle(x, y - 8.0, w, "NightRust screens for Spotify (beta)", &mut ours) {
                cfg.spotify_built_in = ours;
                out.push(Action::Service);
                changed = true;
            }
            y += TOGGLE;
            if cfg.spotify_built_in {
                if ui.toggle(x, y - 8.0, w, "Allow Spotify's bot check (if it glitches)", &mut cfg.spotify_check) {
                    out.push(Action::SpotifyCheck);
                    changed = true;
                }
                y += TOGGLE;
                if ui.toggle(x, y - 8.0, w, "Load Spotify lists directly (unofficial)", &mut cfg.spotify_direct) {
                    out.push(Action::Service);
                    changed = true;
                }
                y += TOGGLE;
                for line in DISCLAIMER {
                    ui.text(line, x, y - 8.0, 12.0, 400, Align::Left, look.muted);
                    y += 16.0;
                }
                y += 8.0;
            }
        }

        // ---- now playing ----
        let playing = !info.title.is_empty();
        let new = ease_out(ui.mo.age(key(("now", info.title, info.artist))) / 0.28);
        let sy = y + 6.0 * (1.0 - new);
        ui.faded(new, |ui| {
            ui.short(if playing { info.title } else { "Nothing playing" }, x, sy, w, 17.0, 600, look.text);
            ui.short(if playing { info.artist } else { "Previews use built-in lines" }, x, sy + 24.0, w, 13.0, 400, look.muted);
        });
        let status = match info.status {
            Status::Idle => "Play a song on the left to see its lyrics",
            Status::Searching => "Looking for lyrics…",
            Status::Found { loose: true, .. } => "Lyrics from another version, may drift",
            Status::Found { word_sync: true, .. } => "Lyrics found, timed word by word",
            Status::Found { word_sync: false, .. } => "Lyrics found, word timing estimated",
            Status::Missing => "No synced lyrics for this one",
            Status::Offline => "Can't reach LRCLIB, retrying",
        };
        let new = ease_out(ui.mo.age(key(("status", status))) / 0.28);
        ui.faded(new, |ui| ui.short(status, x, y + 44.0, w, 12.5, 400, if playing { look.accent } else { look.muted }));
        y += 76.0;
        if ui.button(x, y, 162.0, "Night screen", true) {
            out.push(Action::Night);
        }
        if ui.button(x + 170.0, y, 162.0, "Full-screen player", false) {
            out.push(Action::Player);
        }
        y += 58.0;

        // ---- design ----
        ui.heading("Design", y);
        y += 24.0;
        let chosen = Design::ALL.iter().position(|d| *d == cfg.design).unwrap_or(0);
        if let Some(n) = ui.choices("design", &Design::ALL.map(Design::name), chosen, x, y, w) {
            cfg.design = Design::ALL[n];
            changed = true;
        }
        y += 56.0;

        // ---- styles ----
        ui.heading("Lyrics style", y);
        y += 24.0;
        let (cw, ch, gap) = (162.0, 92.0, 8.0);
        for (n, style) in Style::ALL.into_iter().enumerate() {
            let (x, y) = (x + (n % 2) as f32 * (cw + gap), y + (n / 2) as f32 * (ch + gap));
            if y > h || y + ch < 0.0 {
                continue;
            }
            let on = cfg.style == style;
            let id = key(("style", n));
            let over = ui.over(x, y, cw, ch);
            let hover = ui.hover(id, over);
            let lit = ui.mo.to(key((id, "on")), on as u8 as f32, Feel::Fade);
            ui.fill(x, y, cw, ch, 10.0, Rgb::BLACK);
            ui.p.clip(rect(x * k, y * k, cw * k, ch * k));
            let view = View {
                cx: (x + cw / 2.0) * k,
                cy: (y + ch / 2.0 - 8.0) * k,
                w: cw * k,
                h: ch * k,
                size: 15.0 * k,
                alpha: 1.0,
                icons: cfg.icons,
                shadow: false,
            };
            styles::draw(style, ui.p, info.song, info.t, view, pal);
            ui.p.unclip();
            ui.p.fill_gradient(
                rect((x + 2.0) * k, (y + ch - 34.0) * k, (cw - 4.0) * k, 31.0 * k),
                (0.0, (y + ch - 34.0) * k),
                (0.0, (y + ch - 18.0) * k),
                &[(0.0, Rgb::BLACK, 0.0), (1.0, Rgb::BLACK, 1.0)],
            );
            ui.text(style.name(), x + 12.0, y + ch - 24.0, 12.0, 600, Align::Left, look.muted.mix(look.text, lit.max(hover)));
            ui.stroke(x, y, cw, ch, 10.0, 1.0 + lit, look.line.mix(look.muted, hover).mix(look.accent, lit));
            if ui.clicked(x, y, cw, ch) {
                cfg.style = style;
                changed = true;
            }
        }
        y += Style::ALL.len().div_ceil(2) as f32 * (ch + gap) + 16.0;

        // ---- controls ----
        for (label, v) in [
            ("Lyrics on desktop", &mut cfg.show_lyrics),
            ("Edge glow", &mut cfg.show_glow),
            ("Edge light follows the music", &mut cfg.pulse),
            ("Icons in lyrics", &mut cfg.icons),
            ("Keep display awake while playing", &mut cfg.keep_awake),
            ("Follow music outside NightRust", &mut cfg.follow_others),
        ] {
            changed |= ui.toggle(x, y, w, label, v);
            y += TOGGLE;
        }
        if ui.toggle(x, y, w, "Block ads in the player", &mut cfg.block_ads) {
            out.push(Action::BlockAds);
            changed = true;
        }
        y += TOGGLE;
        changed |= ui.toggle(x, y, w, "Full-screen player when idle", &mut cfg.auto_player);
        y += TOGGLE;
        let open = ui.mo.to(key("idle"), cfg.auto_player as u8 as f32, Feel::Open);
        if open > 0.0 {
            let shown = format!("{} min", cfg.idle_minutes);
            let mut minutes = cfg.idle_minutes as f32;
            ui.p.clip(rect(0.0, y * k, W * k, 48.0 * open * k));
            ui.faded(open, |ui| {
                ui.slider(x, y + 4.0, w, "Idle time before it opens", &shown, &mut minutes, 1.0, 60.0);
            });
            ui.p.unclip();
            let minutes = minutes.round() as u32;
            changed |= minutes != cfg.idle_minutes;
            cfg.idle_minutes = minutes;
            y += 48.0 * open;
        }
        changed |= ui.toggle(x, y, w, "Interface animations", &mut cfg.animations);
        y += TOGGLE;
        let mut auto = info.autostart;
        if ui.toggle(x, y, w, "Start with Windows", &mut auto) {
            out.push(Action::Autostart(auto));
        }
        y += TOGGLE + 16.0;

        // Two columns of sliders.
        let half = 154.0;
        let right = x + w - half;
        let pct = |v: f32| format!("{:.0}%", v * 100.0);
        let s = pct(cfg.size);
        changed |= ui.slider(x, y, half, "Text size", &s, &mut cfg.size, 0.5, 1.8);
        let s = pct(1.0 - cfg.position);
        changed |= ui.slider(right, y, half, "Height", &s, &mut cfg.position, 0.9, 0.1);
        y += 48.0;
        let s = pct(cfg.thickness);
        changed |= ui.slider(x, y, half, "Edge thickness", &s, &mut cfg.thickness, 0.0, 1.0);
        let s = pct(cfg.glow);
        changed |= ui.slider(right, y, half, "Glow spread", &s, &mut cfg.glow, 0.0, 1.0);
        y += 48.0;
        let s = format!("{:+.1} s", cfg.offset);
        if ui.slider(x, y, w, "Lyrics timing", &s, &mut cfg.offset, -2.0, 2.0) {
            cfg.offset = (cfg.offset * 10.0).round() / 10.0;
            changed = true;
        }
        y += 56.0;

        ui.heading("Edge light", y);
        y += 24.0;
        for (n, edge) in Edge::ALL.into_iter().enumerate() {
            // A small screen with its light at work, and the name below.
            let (x, y, cw, ch) = (x + (n % 3) as f32 * 112.0, y + (n / 3) as f32 * 92.0, 108.0, 62.0);
            if y > h || y + 84.0 < 0.0 {
                continue;
            }
            let id = key(("edge", n));
            let over = ui.over(x, y, cw, 84.0);
            let hover = ui.hover(id, over);
            let lit = ui.mo.to(key((id, "on")), (cfg.edge == edge) as u8 as f32, Feel::Fade);
            ui.fill(x + 4.0, y + 4.0, cw - 8.0, ch - 8.0, 0.0, Rgb::BLACK);
            // Quicker than the real one, to show the movement at a glance.
            let t = ui.mo.flow() * 2.0 + 1.3;
            let screen = rect((x + 4.0) * k, (y + 4.0) * k, (cw - 8.0) * k, (ch - 8.0) * k);
            let (core, fall) = ((1.0 + cfg.thickness * 2.0) * k, (6.0 + cfg.glow * 14.0) * k);
            scene::glow_in(ui.p, screen, t, 0.5, core, fall, edge, pal, 1.0);
            ui.stroke(x, y, cw, ch, 6.0, 1.0 + lit, look.line.mix(look.muted, hover).mix(look.accent, lit));
            ui.text(edge.name(), x + cw / 2.0, y + ch + 4.0, 12.0, 600, Align::Center, look.muted.mix(look.text, lit.max(hover)));
            if ui.clicked(x, y, cw, 84.0) {
                // Choosing one is asking to see it.
                (cfg.edge, cfg.show_glow) = (edge, true);
                changed = true;
            }
        }
        y += Edge::ALL.len().div_ceil(3) as f32 * 92.0 + 16.0;

        ui.heading("Colour", y);
        y += 28.0;
        for (n, (name, c)) in PRESETS.iter().enumerate() {
            let sx = x + n as f32 * 57.0;
            let get = |i: usize| Rgb::hex(c[i]).unwrap();
            let on = !cfg.match_album && cfg.lyric_color == c[0] && cfg.glow_a == c[2];
            ui.fill(sx, y, 23.0, 26.0, 6.0, get(0));
            ui.fill(sx + 17.0, y, 27.0, 26.0, 6.0, get(1));
            ui.fill(sx + 12.0, y, 10.0, 26.0, 0.0, get(0));
            let lit = ui.mo.to(key(("preset", n)), on as u8 as f32, Feel::Snappy);
            // The ring closes in around the chosen one.
            let out = 3.0 + 3.0 * (1.0 - lit);
            ui.faded(lit.clamp(0.0, 1.0), |ui| ui.stroke(sx - out, y - out, 44.0 + out * 2.0, 26.0 + out * 2.0, 6.0 + out, 1.5, look.text));
            if ui.clicked(sx, y, 44.0, 26.0) {
                [&mut cfg.lyric_color, &mut cfg.accent_color, &mut cfg.glow_a, &mut cfg.glow_b]
                    .into_iter()
                    .zip(c)
                    .for_each(|(to, from)| *to = from.to_string());
                cfg.match_album = false;
                changed = true;
            }
            if ui.over(sx, y, 44.0, 26.0) {
                ui.text(name, x + w, y - 28.0, 12.5, 400, Align::Right, look.muted);
            }
        }
        y += 36.0;
        changed |= ui.toggle(x, y, w, "Match the album cover", &mut cfg.match_album);
        y += TOGGLE + 16.0;

        ui.heading("Font", y);
        y += 24.0;
        for (n, (name, family)) in FONTS.iter().enumerate() {
            let (fx, fy) = (x + (n % 3) as f32 * 112.0, y + (n / 3) as f32 * 36.0);
            if ui.chip(name, family, cfg.font == *family, fx, fy) {
                cfg.font = family.to_string();
                changed = true;
            }
        }
        y += FONTS.len().div_ceil(3) as f32 * 36.0 + 20.0;

        if info.displays > 1 {
            let label = format!("Display {} of {}, click to switch", cfg.display.min(info.displays - 1) + 1, info.displays);
            if ui.clicked(x, y, w, 20.0) {
                out.push(Action::NextDisplay);
            }
            ui.text(&label, x, y, 12.5, 400, Align::Left, look.muted);
            y += 28.0;
        }
        ui.heading("Shortcuts", y);
        y += 28.0;
        for (n, (keys, what)) in [
            ("Ctrl+Alt+L", "Lyrics on desktop"),
            ("Ctrl+Alt+N", "Night screen"),
            ("Ctrl+Alt+P", "Full-screen player"),
            ("Ctrl+Alt+S", "Next style"),
        ].into_iter().enumerate() {
            let line = y + n as f32 * 28.0;
            ui.text(what, x, line + 1.5, 12.5, 400, Align::Left, look.muted);
            ui.keys(keys, x + w, line);
        }
        y += 4.0 * 28.0 + 12.0;

        // ---- edition ----
        ui.heading("Edition", y);
        y += 24.0;
        // The program that runs is the choice shown.
        if ui.choices("built with", &["NightRust", "NightBlood"], 0, x, y, w) == Some(1) && self.no_blood.is_none() {
            out.push(Action::Blood);
        }
        y += 56.0;
        if let Some(why) = self.no_blood {
            ui.text(why, x, y - 12.0, 12.0, 400, Align::Left, look.muted);
            y += 16.0;
        }

        // ---- version ----
        changed |= ui.toggle(x, y, w, "Look for updates every day", &mut cfg.check_updates);
        y += 40.0;
        let state = match &info.update {
            update::State::Checking => "Checking…",
            update::State::Current => "Up to date",
            update::State::Failed(why) => why,
            _ => "",
        };
        ui.text(&format!("Version {}", update::VERSION), x, y, 12.5, 400, Align::Left, look.text);
        ui.text(state, x, y + 18.0, 12.0, 400, Align::Left, look.muted);
        if ui.button(x + w - 96.0, y, 96.0, "Check now", false) {
            out.push(Action::CheckUpdate);
        }
        y += 52.0;
        if hidden > 0.0 {
            let top = scroll / hidden * (h - bar);
            let near = scrolling || ui.over(W - 14.0, 0.0, 14.0, h);
            let lit = ui.hover(key("scrollbar"), near);
            ui.fill(W - 9.0, top + 3.0, 5.0, bar - 6.0, 2.5, look.line.mix(look.muted, lit));
        }
        self.full = y + scroll;
        if changed {
            out.push(Action::Changed);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_a_music_player() {
        let mut p = crate::painter::Painter::new().unwrap();
        let mut cfg = Config::default();
        let target = p.offscreen(W as u32, 700).unwrap();
        let song = Song::demo();
        let mut ui = Panel::default();
        let mut click = |x: f32, cfg: &mut Config| {
            let info =
                Info { title: "", artist: "", status: Status::Idle, song: &song, t: 6.0, displays: 1, autostart: false, update: update::State::Unknown };
            (ui.input.x, ui.input.y, ui.input.press) = (x, 60.0, true);
            p.begin(&target);
            let pal = cfg.palette();
            let out = ui.draw(&mut p, 1.0, 700.0, cfg, pal, &info);
            p.end().unwrap();
            out.iter().any(|a| matches!(a, Action::Service))
        };
        assert!(click(100.0, &mut cfg));
        assert!(cfg.service == Service::Spotify);
        // Choosing the current one again must not reload its page.
        assert!(!click(100.0, &mut cfg));
        assert!(click(270.0, &mut cfg));
        assert!(cfg.service == Service::YouTubeMusic);
    }

    #[test]
    fn spotify_has_its_own_page_or_our_screens() {
        let mut p = Painter::new().unwrap();
        let target = p.offscreen(W as u32, 700).unwrap();
        let song = Song::demo();
        let mut ui = Panel::default();
        let mut cfg = Config::default();
        cfg.service = Service::Spotify;
        let mut click = |cfg: &mut Config| {
            // The switch is somewhere right below the music players.
            (90..150).step_by(4).any(|y| {
                let info =
                    Info { title: "", artist: "", status: Status::Idle, song: &song, t: 6.0, displays: 1, autostart: false, update: update::State::Unknown };
                (ui.input.x, ui.input.y, ui.input.press) = (W - 40.0, y as f32, true);
                p.begin(&target);
                let pal = cfg.palette();
                let out = ui.draw(&mut p, 1.0, 700.0, cfg, pal, &info);
                p.end().unwrap();
                out.iter().any(|a| matches!(a, Action::Service))
            })
        };
        assert!(!cfg.built_in());
        assert!(click(&mut cfg) && cfg.spotify_built_in);
        assert!(click(&mut cfg) && !cfg.spotify_built_in);
        cfg.service = Service::YouTubeMusic;
        assert!(!click(&mut cfg));

        // With NightRust's screens, the switch below decides about Spotify's check for robots.
        assert!(!cfg.blocks() || cfg.block_ads);
        (cfg.service, cfg.spotify_built_in) = (Service::Spotify, true);
        assert!(cfg.blocks() && !cfg.spotify_check);
        let mut asked = false;
        for y in (90..230).step_by(4) {
            let info =
                Info { title: "", artist: "", status: Status::Idle, song: &song, t: 6.0, displays: 1, autostart: false, update: update::State::Unknown };
            (ui.input.x, ui.input.y, ui.input.press) = (W - 40.0, y as f32, true);
            p.begin(&target);
            let pal = cfg.palette();
            let out = ui.draw(&mut p, 1.0, 700.0, &mut cfg, pal, &info);
            p.end().unwrap();
            if out.iter().any(|a| matches!(a, Action::SpotifyCheck)) {
                asked = true;
                break;
            }
            cfg.spotify_built_in = true;
        }
        assert!(asked && cfg.spotify_check && !cfg.blocks());
    }

    #[test]
    fn choosing_a_design() {
        let mut p = crate::painter::Painter::new().unwrap();
        let mut cfg = Config::default();
        let target = p.offscreen(W as u32, 1900).unwrap();
        let song = Song::demo();
        let mut ui = Panel::default();
        for (x, design) in [(180.0, Design::Expressive), (300.0, Design::Legacy), (80.0, Design::Glass)] {
            let info =
                Info { title: "", artist: "", status: Status::Idle, song: &song, t: 6.0, displays: 1, autostart: false, update: update::State::Unknown };
            // The second time it is drawn in the new design.
            for press in [true, false] {
                (ui.input.x, ui.input.y, ui.input.press) = (x, 276.0, press);
                p.begin(&target);
                let pal = cfg.palette();
                let out = ui.draw(&mut p, 1.0, 1900.0, &mut cfg, pal, &info);
                p.end().unwrap();
                assert_eq!(out.contains(&Action::Changed), press);
            }
            assert_eq!(cfg.design, design);
        }
    }

    #[test]
    fn blood_is_chosen_above_the_updates() {
        let mut p = crate::painter::Painter::new().unwrap();
        let target = p.offscreen(W as u32, 1900).unwrap();
        let song = Song::demo();
        let mut press = |x: f32, no_blood: Option<&'static str>| {
            let info =
                Info { title: "", artist: "", status: Status::Idle, song: &song, t: 6.0, displays: 1, autostart: false, update: update::State::Unknown };
            let mut cfg = Config::default();
            let mut ui = Panel { no_blood, ..Default::default() };
            let mut out = Vec::new();
            for press in [false, true] {
                // The first picture tells how long the settings are. The updates below are 92 high, and a reason 16.
                let above = 92.0 + 40.0 + if no_blood.is_some() { 16.0 } else { 0.0 };
                (ui.input.x, ui.input.y, ui.input.press) = (x, ui.full - above, press);
                p.begin(&target);
                let pal = cfg.palette();
                out = ui.draw(&mut p, 1.0, 1900.0, &mut cfg, pal, &info);
                p.end().unwrap();
            }
            out
        };
        assert!(press(W - 60.0, None) == [Action::Blood]);
        // Rust already runs.
        assert!(press(60.0, None).is_empty());
        assert!(press(W - 60.0, Some("Not here")).is_empty());
    }

    #[test]
    fn idle_time_can_be_changed() {
        let mut p = crate::painter::Painter::new().unwrap();
        let target = p.offscreen(W as u32, 1900).unwrap();
        let song = Song::demo();
        let mut press = |x: f32, y: f32, auto_player: bool| {
            let info =
                Info { title: "", artist: "", status: Status::Idle, song: &song, t: 6.0, displays: 1, autostart: false, update: update::State::Unknown };
            let mut cfg = Config::default();
            cfg.auto_player = auto_player;
            let mut ui = Panel::default();
            (ui.input.x, ui.input.y, ui.input.press, ui.input.down) = (x, y, true, true);
            p.begin(&target);
            let pal = cfg.palette();
            let out = ui.draw(&mut p, 1.0, 1900.0, &mut cfg, pal, &info);
            p.end().unwrap();
            (cfg.idle_minutes, out.iter().any(|a| matches!(a, Action::Changed)))
        };
        // Find the slider, then press both of its ends.
        let y = (600..1600).step_by(10).map(|y| y as f32).find(|&y| press(352.0, y, true).0 != 5).unwrap();
        assert_eq!(press(352.0, y, true), (60, true));
        assert_eq!(press(20.0, y, true), (1, true));
        assert_eq!(press(352.0, y, false).0, 5);
    }
}
