//! Material You: a colour scheme made from the cover, and the shapes and movements that go with it.
//! `Look` holds the colours of either design, so every screen is drawn by the same code.
use super::{Layout, Player, UI, clock, sung};
use crate::config::{Design, Rgb};
use crate::drop::Spring;
use crate::look::Look;
use crate::painter::{Align, Icon, LINE_H, Rect, rect};
use std::time::Instant;

/// Seconds for a ripple to spread and to fade, and the least it is seen after a quick touch.
const SPREAD: f32 = 0.4;
const FADE: f32 = 0.28;
const SEEN: f32 = 0.22;
/// Seconds for the player to grow out of the small one, and for each row of a page to arrive.
const OPEN: f32 = 0.5;
const ARRIVE: f32 = 0.4;
const STAGGER: f32 = 0.028;
/// Shapes the loading indicator goes through: corners and how deep they are.
const SHAPES: [(f32, f32); 5] = [(9.0, 0.05), (5.0, 0.09), (2.0, 0.16), (8.0, 0.08), (4.0, 0.1)];
const SHAPE_TIME: f32 = 0.65;

/// Material's "emphasized" arrival: quick, then a long gentle stop.
fn arrive(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(4)
}
fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// What a finger is on: its shape and the colour of the ripple in it.
#[derive(Clone, Copy)]
pub(super) struct Aim {
    pub(super) r: Rect,
    pub(super) radius: f32,
    pub(super) c: Rgb,
}
struct Touch {
    aim: Aim,
    x: f32,
    y: f32,
    began: Instant,
    up: Option<Instant>,
    /// It became a movement, so the ripple goes at once.
    dragged: bool,
    /// On the settings bar, which moves up.
    bar: bool,
}
impl Touch {
    fn age(&self) -> f32 {
        self.began.elapsed().as_secs_f32()
    }
    /// 1 while held, then down to 0.
    fn left(&self) -> f32 {
        let Some(up) = self.up else { return 1.0 };
        let wait = if self.dragged { 0.0 } else { (SEEN - (up - self.began).as_secs_f32()).max(0.0) };
        1.0 - ((up.elapsed().as_secs_f32() - wait) / FADE).clamp(0.0, 1.0)
    }
}

pub(super) struct Motion {
    last: Instant,
    /// Runs on, for waves and turning shapes.
    time: f32,
    /// Where the marker of the chosen design is: its place in `Design::ALL`.
    pub(super) at: Option<Spring>,
    /// The design shown, the colours it came from and how far it has come.
    design: Option<Design>,
    from: Option<Look>,
    turn: Spring,
    touch: Option<Touch>,
    squeeze: Spring,
    /// How high the waves are, and how square the play button is.
    wave: Spring,
    square: Spring,
    page: String,
    turned: Instant,
    opened: Option<Instant>,
    was_starting: bool,
}
impl Motion {
    pub(super) fn new() -> Motion {
        let now = Instant::now();
        Motion {
            last: now,
            time: 0.0,
            at: None,
            design: None,
            from: None,
            turn: Spring::at(1.0),
            touch: None,
            squeeze: Spring::default(),
            wave: Spring::default(),
            square: Spring::default(),
            page: String::new(),
            turned: now,
            opened: None,
            was_starting: true,
        }
    }
}

impl Player {
    /// Colours and movements for the next frame. Returns whether they still change.
    pub(super) fn step_look(&mut self, playing: bool) -> bool {
        let design = self.cfg.design;
        let you = design == Design::Expressive;
        let before = self.look;
        let starting = self.starting();
        let m = &mut self.motion;
        let dt = m.last.elapsed().as_secs_f32().min(0.05);
        m.last = Instant::now();
        m.time = (m.time + dt) % 3600.0;
        let to = Design::ALL.iter().position(|d| *d == design).unwrap_or(0) as f32;
        let mut moving = m.at.get_or_insert(Spring::at(to)).step(to, 260.0, 27.0, 0.002, dt);
        if m.design.replace(design).is_some_and(|d| d != design) {
            (m.from, m.turn) = (Some(before), Spring::at(0.0));
        }
        moving |= m.turn.step(1.0, 260.0, 27.0, 0.002, dt);
        let (k, from) = (m.turn.x, m.from);
        if you {
            let on = playing as u8 as f32;
            moving |= m.wave.step(on, 120.0, 20.0, 0.005, dt);
            moving |= m.square.step(on, 420.0, 26.0, 0.005, dt);
            let down = m.touch.as_ref().is_some_and(|t| !t.dragged && (t.up.is_none() || t.age() < 0.12));
            moving |= m.squeeze.step(down as u8 as f32, 700.0, 34.0, 0.005, dt);
            if m.touch.as_ref().is_some_and(|t| t.left() <= 0.0) && m.squeeze.x < 0.01 {
                m.touch = None;
            }
            moving |= m.touch.is_some();
            if m.was_starting != starting {
                m.touch = None;
            }
            if m.was_starting && !starting {
                m.opened = Some(Instant::now());
            }
        } else {
            (m.touch, m.opened) = (None, None);
        }
        m.was_starting = starting;
        let look = Look::of(design, self.palette);
        // A settled design is taken as it is, so mixing leaves no rounding behind.
        self.look = match from {
            Some(from) if k != 1.0 => from.mix(look, k),
            _ => look,
        };
        moving
    }

    /// A bar or a button's ground: glass in one design, a plain surface in the others.
    pub(super) fn pane(&mut self, r: Rect, radius: f32, tint: Rgb, strength: f32, a: f32) {
        if self.look.you || self.look.flat {
            self.p.fill(r, radius, tint, a);
        } else {
            self.p.glass(r, radius, tint, strength, a);
        }
    }
    pub(super) fn behind(&mut self) {
        if !self.look.you && !self.look.flat {
            self.p.behind_glass();
        }
    }

    // ---- touches ----

    pub(super) fn feel(&mut self, x: f32, y: f32) {
        if !self.look.you {
            return;
        }
        let bar = self.starting() && self.shell.side.is_some() && !self.shell.settings && self.room().bar.has(x, y);
        self.motion.squeeze = Spring::default();
        self.motion.touch = self.aim(x, y).map(|aim| Touch { aim, x, y, began: Instant::now(), up: None, dragged: false, bar });
    }
    /// Another screen is shown, so the ripple has no place any more.
    pub(super) fn forget_touch(&mut self) {
        self.motion.touch = None;
    }
    pub(super) fn let_go(&mut self, dragged: bool) {
        if let Some(t) = self.motion.touch.as_mut().filter(|t| t.up.is_none()) {
            (t.up, t.dragged) = (Some(Instant::now()), dragged);
        }
    }

    fn aim(&mut self, x: f32, y: f32) -> Option<Aim> {
        let text = self.look.text;
        if self.starting() {
            return self.aim_shell(x, y);
        }
        if self.night.on {
            return self.aim_night(x, y);
        }
        let l = super::layout(self.size.0, self.size.1);
        let [previous, toggle, next] = transport(&l);
        let (main, pick) = (self.look.on_main, self.look.on_pick);
        [(toggle, main), (previous, pick), (next, pick), (chip(&l, l.style), text), (chip(&l, l.source), text), (l.full, text)]
            .into_iter()
            .find(|q| q.0.has(x, y))
            .map(|(r, c)| Aim { r, radius: r.h / 2.0, c })
    }

    /// How far this button is pressed.
    fn pressed(&self, r: Rect) -> f32 {
        let on = |t: &Touch| (t.aim.r.x - r.x).abs() < 1.0 && (t.aim.r.y - r.y).abs() < 1.0 && (t.aim.r.w - r.w).abs() < 1.0;
        if self.look.you && self.motion.touch.as_ref().is_some_and(on) { self.motion.squeeze.x.clamp(0.0, 1.2) } else { 0.0 }
    }
    /// Round ends, which become corners under a finger.
    pub(super) fn corner(&self, r: Rect) -> f32 {
        mix(r.h * 0.5, r.h * 0.24, self.pressed(r))
    }

    /// The ripple of the last touch, over everything.
    pub(super) fn ripple(&mut self) {
        let Some(t) = self.motion.touch.as_ref().filter(|_| self.look.you) else { return };
        let (mut r, mut y) = (t.aim.r, t.y);
        if t.bar {
            let room = self.room();
            let up = self.shell.drawer.x.clamp(0.0, 1.0) * (room.bar.y - room.header.h);
            (r.y, y) = (r.y - up, y - up);
        }
        let far = [(r.x, r.y), (r.x + r.w, r.y), (r.x, r.y + r.h), (r.x + r.w, r.y + r.h)];
        let far = far.iter().map(|c| (c.0 - t.x).hypot(c.1 - y)).fold(0.0, f32::max);
        let left = t.left();
        let radius = t.aim.radius.min(mix(t.aim.radius, self.corner(t.aim.r), (t.aim.radius * 2.0 >= r.h - 1.0) as u8 as f32));
        // The whole shape lightens a little, and the ripple spreads in it.
        self.p.fill(r, radius, t.aim.c, 0.07 * left * (t.age() / 0.1).min(1.0));
        self.p.ripple(r, radius, t.x, y, far * mix(0.15, 1.0, arrive(t.age() / SPREAD)), t.aim.c, 0.13 * left);
    }

    /// Colours of the field while typing.
    pub fn field_look(&self) -> [i32; 3] {
        let ground = if self.look.you { self.look.card } else { self.look.raised };
        [self.look.text, self.look.muted, ground].map(|c| crate::painter::argb(c, 1.0))
    }

    // ---- pages ----

    /// Notes when another page is shown. Returns whether its rows are still arriving.
    /// Ripples below `top` belong to the old page and go with it.
    pub(super) fn turn_page(&mut self, top: f32) -> bool {
        if !self.look.you {
            return false;
        }
        let page = self.music.page();
        let waiting = page.load == crate::music::Load::Waiting;
        let name = format!("{:?} {:?} {} {:?}", page.kind, page.load, self.music.pages.len(), self.shell.side);
        if name != self.motion.page {
            (self.motion.page, self.motion.turned) = (name, Instant::now());
            self.motion.touch = self.motion.touch.take().filter(|t| t.bar || t.aim.r.y + t.aim.r.h <= top);
        }
        waiting || self.motion.turned.elapsed().as_secs_f32() < ARRIVE + 24.0 * STAGGER
    }
    /// How far the row that is `n`th on the screen has arrived.
    pub(super) fn arrived(&self, n: usize) -> f32 {
        if !self.look.you {
            return 1.0;
        }
        arrive((self.motion.turned.elapsed().as_secs_f32() - n.min(24) as f32 * STAGGER) / ARRIVE)
    }
    /// The player's window while it grows out of the small player, and how far it has.
    pub(super) fn window(&mut self) -> Option<(Rect, f32, f32)> {
        let k = self.motion.opened?.elapsed().as_secs_f32() / OPEN;
        if k >= 1.0 || !self.look.you || self.night.on {
            self.motion.opened = None;
            return None;
        }
        let (w, h) = self.size;
        let room = self.room();
        let u = room.u;
        let from = rect(u * 0.03, room.bar.y - u * 0.146, w - u * 0.06, u * 0.142);
        let k = arrive(k);
        let r = rect(mix(from.x, 0.0, k), mix(from.y, 0.0, k), mix(from.w, w, k), mix(from.h, h, k));
        Some((r, u * 0.055, k))
    }

    /// Material's loading indicator: one shape turning into the next.
    pub(super) fn loader(&mut self, x: f32, y: f32, r: f32, a: f32) {
        let t = self.motion.time / SHAPE_TIME;
        let i = t as usize;
        let k = arrive((t.fract() * 1.3).min(1.0));
        let (from, to) = (SHAPES[i % SHAPES.len()], SHAPES[(i + 1) % SHAPES.len()]);
        let angle = (i as f32 + k) * std::f32::consts::FRAC_PI_2 + self.motion.time * 0.8;
        self.p.circle(x, y, r * 1.55, self.look.pick, a);
        self.p.blob((x, y), r, (from.0, from.1 * (1.0 - k)), (to.0, to.1 * k), angle, self.look.accent, a);
    }

    // ---- parts ----

    /// A thick line with round outer ends.
    fn track(&mut self, x0: f32, x1: f32, y: f32, t: f32, open_left: bool, c: Rgb) {
        if x1 - x0 < 1.0 {
            return;
        }
        let q = rect(x0, y - t / 2.0, x1 - x0, t);
        self.p.fill(q, (t / 2.0).min(q.w / 2.0), c, 1.0);
        // The end at the handle is nearly square.
        let w = (q.w / 2.0).max(q.w - t);
        self.p.fill(rect(if open_left { x0 } else { x1 - w }, q.y, w, t), t * 0.13, c, 1.0);
    }

    /// The part played as a wave, a handle if there is room for one, and the rest as a line.
    pub(super) fn wavy(&mut self, b: Rect, u: f32, at: f32, handle: bool, a: f32) {
        let k = self.look;
        let (y, t) = (b.y + b.h / 2.0, if handle { u * 0.0105 } else { u * 0.008 });
        let end = b.x + b.w;
        let x = b.x + b.w * at.clamp(0.0, 1.0);
        let gap = if handle { u * 0.02 } else { u * 0.013 };
        if x + gap < end {
            self.p.line((x + gap, y), (end, y), t, k.line.mix(k.accent, 0.12), a);
            self.p.circle(end, y, t * 0.32, k.accent, a);
        }
        let to = if handle { x - gap } else { x };
        if to > b.x {
            let high = u * if handle { 0.009 } else { 0.0065 } * self.motion.wave.x.clamp(0.0, 1.0);
            let long = u * if handle { 0.095 } else { 0.07 };
            self.p.wave(b.x, to, y, high, long, self.motion.time * 0.55, t, k.accent, a);
        }
        if handle {
            let (w, h) = (u * 0.0105, u * 0.056);
            self.p.fill(rect(x - w / 2.0, y - h / 2.0, w, h), w / 2.0, k.accent, a);
        }
    }

    /// Play or pause: round while it waits, squarer while it plays.
    pub(super) fn play_button(&mut self, r: Rect, playing: bool, a: f32) {
        let k = mix(r.h * 0.5, r.h * 0.3, self.motion.square.x);
        let press = self.pressed(r);
        self.p.fill(wider(r, press), mix(k, r.h * 0.2, press), self.look.main, a);
        let icon = if playing { Icon::Pause } else { Icon::Play };
        self.p.icon(icon, r.x + r.w / 2.0, r.y + r.h / 2.0, r.h * 0.21, self.look.on_main, a);
    }

    /// The bar and buttons of the player.
    pub(super) fn controls(&mut self, l: &Layout, t: f32, playing: bool) {
        let (b, u, k) = (l.bar, l.u, self.look);
        let long = self.track.duration;
        let at = if long > 1.0 { (t / long).clamp(0.0, 1.0) } else { 0.0 };
        self.wavy(b, u, at, true, 1.0);
        // The sung parts still to come.
        if long > 1.0 {
            let (off, from) = (self.cfg.offset, b.x + b.w * at + u * 0.02);
            let to = |t: f32| b.x + b.w * ((t - off) / long).clamp(0.0, 1.0);
            for (s, e) in self.song.as_ref().map(|s| sung(&s.lines)).unwrap_or_default() {
                let (s, e, y) = (to(s).max(from), to(e), b.y + b.h / 2.0);
                if e > s {
                    self.p.line((s, y), (e, y), u * 0.0105, k.accent, 0.22);
                }
            }
        }
        let (y, s) = (b.y + b.h * 3.4, u * 0.029);
        self.p.text(&clock(t.min(long.max(0.0))), UI, b.x, y, s, 500, Align::Left, k.muted, 1.0);
        self.p.text(&clock(long), UI, b.x + b.w, y, s, 500, Align::Right, k.muted, 1.0);

        let [previous, toggle, next] = transport(l);
        for (r, icon) in [(previous, Icon::Previous), (next, Icon::Next)] {
            let c = self.corner(r);
            self.p.fill(wider(r, self.pressed(r)), c, k.pick, 1.0);
            self.p.icon(icon, r.x + r.w / 2.0, r.y + r.h / 2.0, r.h * 0.22, k.on_pick, 1.0);
        }
        self.play_button(toggle, playing, 1.0);
        let source = if self.access == super::Access::Spotify { "Spotify" } else { self.music.service.name() };
        for (r, label) in [(chip(l, l.style), self.cfg.style.name()), (chip(l, l.source), source), (l.full, "Full screen")] {
            let c = self.corner(r);
            self.p.fill(r, c, k.high, 1.0);
            let s = u * if r.w < u * 0.21 { 0.0255 } else { 0.028 };
            self.p.text(label, UI, r.x + r.w / 2.0, r.y + r.h / 2.0 - s * LINE_H / 2.0, s, 500, Align::Center, k.text, 1.0);
        }
    }

    /// Material's switch, whose thumb grows on the way to "on".
    pub(super) fn switch_you(&mut self, right: f32, mid: f32, u: f32, at: f32, row: Rect) {
        let k = self.look;
        let on = at.clamp(0.0, 1.0);
        let (w, h) = (u * 0.126, u * 0.078);
        let q = rect(right - w, mid - h / 2.0, w, h);
        let d = u * 0.005;
        self.p.fill(q, h / 2.0, k.muted.mix(k.main, on), 1.0);
        self.p.fill(rect(q.x + d, q.y + d, w - 2.0 * d, h - 2.0 * d), h / 2.0 - d, k.high.mix(k.main, on), 1.0);
        let r = mix(mix(u * 0.0195, u * 0.029, on), u * 0.034, self.pressed(row).min(1.0));
        let x = q.x + h / 2.0 + (w - h) * at.clamp(-0.03, 1.03);
        self.p.circle(x, mid, r, k.muted.mix(k.on_main, on), 1.0);
        if on > 0.5 {
            let (s, a) = (u * 0.012, on * 2.0 - 1.0);
            self.p.line((x - s, mid), (x - s * 0.25, mid + s * 0.75), u * 0.005, k.main, a);
            self.p.line((x - s * 0.25, mid + s * 0.75), (x + s, mid - s * 0.7), u * 0.005, k.main, a);
        }
    }

    /// Material's slider: two thick tracks with a bar between them, thinner while held.
    pub(super) fn slider_you(&mut self, q: Rect, y: f32, u: f32, at: f32, held: f32) {
        let k = self.look;
        let t = u * 0.039;
        let w = u * mix(0.0105, 0.0055, held);
        let gap = w / 2.0 + u * 0.0145;
        let x = q.x + w / 2.0 + (q.w - w) * at;
        self.track(q.x, x - gap, y, t, false, k.main);
        self.track(x + gap, q.x + q.w, y, t, true, k.pick);
        if x + gap + t < q.x + q.w {
            self.p.circle(q.x + q.w - t / 2.0, y, u * 0.005, k.main, 1.0);
        }
        self.p.fill(rect(x - w / 2.0, y - u * 0.045, w, u * 0.09), w / 2.0, k.main, 1.0);
    }

    /// The designs side by side, with the chosen one marked.
    pub(super) fn designs(&mut self, q: Rect, u: f32) {
        let k = self.look;
        let places = thirds(q, u);
        let d = u * 0.008;
        let all = rect(q.x, places[0].y, q.w, places[0].h);
        self.p.fill(all, all.h / 2.0, if k.you { k.card } else if k.flat { k.raised } else { k.line }, 1.0);
        let at = self.motion.at.unwrap_or_default().x;
        // It is longest halfway, like the drop on the tabs.
        let long = places[0].w * (1.0 + 0.16 * (at - at.round()).abs() * 2.0) - 2.0 * d;
        let last = (places.len() - 1) as f32;
        let x = all.x + d + (all.w - 2.0 * d - long) * (at / last).clamp(-0.01, 1.01);
        let pill = rect(x, all.y + d, long, all.h - 2.0 * d);
        self.p.fill(pill, pill.h / 2.0, k.pick, 1.0);
        for (i, (h, design)) in places.into_iter().zip(Design::ALL).enumerate() {
            let near = 1.0 - (at - i as f32).abs().min(1.0);
            self.label(design.name(), h.x + h.w / 2.0, h.y + h.h / 2.0, u * 0.037, 600, Align::Center, k.muted.mix(k.on_pick, near), 1.0);
        }
    }
}

/// Where the designs can be touched.
pub(super) fn thirds(q: Rect, u: f32) -> [Rect; 3] {
    let (y, h, w) = (q.y + u * 0.008, u * 0.108, q.w / 3.0);
    [0.0, 1.0, 2.0].map(|n| rect(q.x + w * n, y, w, h))
}
/// The previous, play and next buttons; play is a wide one here.
pub(super) fn transport(l: &Layout) -> [Rect; 3] {
    let (t, d) = (l.toggle, l.u * 0.018);
    [l.previous, rect(t.x - d, t.y, t.w + 2.0 * d, t.h), l.next]
}
/// The lyrics style and source buttons have a ground here, so they keep clear of the edges.
fn chip(l: &Layout, r: Rect) -> Rect {
    let (w, away) = (l.u * 0.205, l.u * 0.005);
    let x = r.x + r.w / 2.0 + if r.x < l.cx { away } else { -away };
    rect(x - w / 2.0, r.y, w, r.h)
}
/// A pressed button gets a little wider.
fn wider(r: Rect, k: f32) -> Rect {
    let d = r.h * 0.03 * k;
    rect(r.x - d, r.y, r.w + 2.0 * d, r.h)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SCREENS, player};
    use super::super::{Access, Tap};
    use super::*;
    use crate::config::Palette;
    use crate::look::lab;
    use crate::lyrics::Song;
    use super::super::shell::Side;

    fn you(w: f32, h: f32) -> Player {
        let mut p = player();
        p.cfg.design = Design::Expressive;
        p.frame(w, h, 0.0, false);
        p
    }
    fn light(c: Rgb) -> f32 {
        let y = (lab(c).0 + 16.0) / 116.0;
        y * y * y
    }

    #[test]
    fn words_are_readable_on_every_cover() {
        for i in 0..36 {
            for s in [0.0, 0.3, 0.6, 0.9] {
                let c = Rgb::hsv(i as f32 * 10.0, s, 0.72);
                let k = Look::material(Palette { lyric: c, accent: c, glow_a: c, glow_b: c });
                for (front, back) in [(k.text, k.bg), (k.text, k.high), (k.muted, k.card), (k.on_main, k.main), (k.on_pick, k.pick), (k.accent, k.pick), (k.accent, k.raised)] {
                    let (a, b) = (light(front), light(back));
                    let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(contrast >= 4.5, "{contrast} between {front:?} and {back:?}");
                }
            }
        }
    }

    #[test]
    fn colours_keep_the_hue_of_the_cover() {
        for (c, strongest) in [(Rgb(0.72, 0.15, 0.15), 0), (Rgb(0.1, 0.6, 0.15), 1), (Rgb(0.15, 0.25, 0.72), 2)] {
            let k = Look::material(Palette { lyric: c, accent: c, glow_a: c, glow_b: c });
            for x in [k.main, k.pick, k.raised] {
                let v = [x.0, x.1, x.2];
                assert!(v.iter().all(|o| *o <= v[strongest] + 1e-4), "{x:?} is not like {c:?}");
            }
        }
        let grey = Rgb(0.52, 0.52, 0.54);
        let m = Look::material(Palette { lyric: grey, accent: grey, glow_a: grey, glow_b: grey }).main;
        assert!((m.0 - m.2).abs() < 0.06);
    }

    #[test]
    fn the_design_changes_smoothly_and_back() {
        let mut p = player();
        p.frame(1080.0, 2400.0, 0.0, false);
        let glass = p.look;
        assert_eq!(glass, Look::glass(p.palette));
        for on in [true, false] {
            p.cfg.design = if on { Design::Expressive } else { Design::Glass };
            for _ in 0..200 {
                p.motion.last -= std::time::Duration::from_millis(16);
                p.step_look(false);
            }
            assert_eq!(p.look, if on { Look::material(p.palette) } else { glass });
        }
    }

    #[test]
    fn glass_is_only_in_its_own_design() {
        for ((w, h), design) in SCREENS.into_iter().flat_map(|s| [(s, Design::Expressive), (s, Design::Legacy)]) {
            let mut p = player();
            p.cfg.design = design;
            p.frame(w, h, 0.0, false);
            p.song = Some(Song::demo());
            for t in [0.0, 4.5] {
                p.p.panes = 0;
                p.frame(w, h, t, true);
                p.set_night(true);
                p.frame(w, h, t, true);
                p.set_night(false);
                p.access = Access::Nothing;
                p.frame(w, h, t, true);
                p.shell.stay(Side::YouTubeMusic);
                p.frame(w, h, t, true);
                p.shell.settings = true;
                p.shell.drawer = Spring::at(1.0);
                p.frame(w, h, t, true);
                assert_eq!(p.p.panes, 0);
                p.shell.settings = false;
                p.access = Access::Spotify;
            }
        }
    }

    #[test]
    fn a_touch_ripples_and_fades() {
        for (w, h) in SCREENS {
            let mut p = you(w, h);
            let l = super::super::layout(w, h);
            let (x, y) = (l.toggle.x + l.toggle.w / 2.0, l.toggle.y + l.toggle.h / 2.0);
            p.press(x, y);
            p.release(0.0, 0.0);
            assert_eq!(p.tap(x, y), Tap::Toggle);
            assert!(p.motion.touch.is_some() && p.frame(w, h, 0.0, false));
            p.motion.touch.as_mut().unwrap().up = Some(Instant::now() - std::time::Duration::from_secs(1));
            p.motion.squeeze = Spring::default();
            p.step_look(false);
            p.step_look(false);
            assert!(p.motion.touch.is_none());
            // Nothing ripples under glass.
            p.cfg.design = Design::Glass;
            p.frame(w, h, 0.0, false);
            p.press(x, y);
            assert!(p.motion.touch.is_none());
        }
    }

    #[test]
    fn the_buttons_stay_apart() {
        for (w, h) in SCREENS {
            let l = super::super::layout(w, h);
            let [a, b, c] = transport(&l).map(|r| wider(r, 1.2));
            assert!(l.style.x + l.style.w <= a.x && a.x + a.w < b.x && b.x + b.w < c.x && c.x + c.w <= l.source.x, "{w}x{h}");
        }
    }
}
