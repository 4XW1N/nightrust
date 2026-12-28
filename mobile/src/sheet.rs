//! The settings, drawn like the panel of the PC version: live lyric styles, switches, sliders and
//! colours. Also the light that runs along the edges of the screen.
use super::shell::{BG, LINE, MUTED, RAISED, Room, TEXT};
use super::{Player, Tap};
use crate::config::{PRESETS, Rgb, Style};
use crate::drop::Spring;
use crate::lyrics::{DEMO_LEN, Song};
use crate::painter::{Align, Rect, rect};
use crate::styles::{self, View};
use std::time::Instant;

const TOGGLES: [&str; 3] = ["Edge lighting", "Icons in lyrics", "Match the album cover"];
/// Name, lowest and highest value.
const SLIDERS: [(&str, f32, f32); 4] =
    [("Text size", 0.5, 1.8), ("Edge thickness", 0.0, 1.0), ("Glow spread", 0.0, 1.0), ("Lyrics timing", -2.0, 2.0)];
const STEPS: usize = 24;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Part {
    Full,
    Head(&'static str),
    Style(usize),
    Toggle(usize),
    Slider(usize),
    Preset(usize),
}

struct Hold {
    x: f32,
    y: f32,
    slider: Option<usize>,
    /// Decided by the first movement.
    sliding: Option<bool>,
}

pub(super) struct Sheet {
    scroll: f32,
    speed: f32,
    hold: Option<Hold>,
    demo: Song,
    began: Instant,
    /// Where the knobs of the switches and sliders are, 0..1; nothing while the sheet is closed.
    knobs: Option<([Spring; TOGGLES.len()], [Spring; SLIDERS.len()])>,
    /// How far each slider's knob has lifted off under a finger.
    grip: [Spring; SLIDERS.len()],
}
impl Sheet {
    pub(super) fn new() -> Sheet {
        Sheet { scroll: 0.0, speed: 0.0, hold: None, demo: Song::demo(), began: Instant::now(), knobs: None, grip: Default::default() }
    }
    fn time(&self) -> f32 {
        self.began.elapsed().as_secs_f32()
    }
}

/// The part of the open sheet that scrolls.
pub(super) fn list(r: &Room) -> Rect {
    let top = r.header.h + r.u * 0.13;
    rect(0.0, top, r.bar.w, r.bar.y + r.bar.h - top)
}

/// Everything in the sheet from its top, and the whole height.
pub(super) fn parts(r: &Room) -> (Vec<(Rect, Part)>, f32) {
    let u = r.u;
    let w = (r.bar.w - u * 0.1).min(u * 1.1);
    let x = (r.bar.w - w) / 2.0;
    let mut v = vec![];
    let mut y = u * 0.01;
    let mut row = |v: &mut Vec<(Rect, Part)>, high: f32, p: Part| {
        v.push((rect(x, y, w, high), p));
        y += high;
        y
    };
    row(&mut v, u * 0.12, Part::Full);
    let top = row(&mut v, u * 0.12, Part::Head("Lyrics style"));
    let gap = u * 0.03;
    let (cw, ch) = ((w - gap) / 2.0, (w - gap) / 2.0 * 0.57);
    for i in 0..Style::ALL.len() {
        v.push((rect(x + (i % 2) as f32 * (cw + gap), top + (i / 2) as f32 * (ch + gap), cw, ch), Part::Style(i)));
    }
    let mut y = top + Style::ALL.len().div_ceil(2) as f32 * (ch + gap) + u * 0.02;
    for i in 0..TOGGLES.len() {
        v.push((rect(x, y, w, u * 0.12), Part::Toggle(i)));
        y += u * 0.12;
    }
    for i in 0..SLIDERS.len() {
        v.push((rect(x, y, w, u * 0.16), Part::Slider(i)));
        y += u * 0.16;
    }
    v.push((rect(x, y, w, u * 0.12), Part::Head("Colours")));
    y += u * 0.12;
    let pw = w / PRESETS.len() as f32;
    for i in 0..PRESETS.len() {
        v.push((rect(x + i as f32 * pw, y, pw, u * 0.17), Part::Preset(i)));
    }
    // Android's own bar lies over the end.
    (v, y + u * 0.17 + u * 0.05 + (r.bar.h - u * 0.13))
}

impl Player {
    fn value(&mut self, i: usize) -> &mut f32 {
        match i {
            0 => &mut self.cfg.size,
            1 => &mut self.cfg.thickness,
            2 => &mut self.cfg.glow,
            _ => &mut self.cfg.offset,
        }
    }
    fn switch(&mut self, i: usize) -> &mut bool {
        match i {
            0 => &mut self.cfg.show_glow,
            1 => &mut self.cfg.icons,
            _ => &mut self.cfg.match_album,
        }
    }
    fn preset_chosen(&self, i: usize) -> bool {
        let c = PRESETS[i].1;
        !self.cfg.match_album && self.cfg.lyric_color == c[0] && self.cfg.glow_a == c[2]
    }

    fn slide(&mut self, i: usize, x: f32) {
        let r = self.room();
        let Some((q, _)) = parts(&r).0.into_iter().find(|(_, p)| *p == Part::Slider(i)) else { return };
        let (_, low, high) = SLIDERS[i];
        let v = low + (high - low) * ((x - q.x) / q.w).clamp(0.0, 1.0);
        // Whole steps, so that the middle can be found again.
        *self.value(i) = ((v * 20.0).round() / 20.0).clamp(low, high);
    }

    fn sheet_scroll(&mut self, by: f32) {
        let r = self.room();
        let end = (parts(&r).1 - list(&r).h).max(0.0);
        let s = &mut self.shell.sheet;
        let to = (s.scroll + by).clamp(0.0, end);
        if to == s.scroll {
            s.speed = 0.0;
        }
        s.scroll = to;
    }

    /// Moves the knobs to where the settings are.
    fn knobs(&mut self, dt: f32) {
        let on: [f32; TOGGLES.len()] = std::array::from_fn(|i| *self.switch(i) as u8 as f32);
        let at: [f32; SLIDERS.len()] = std::array::from_fn(|i| {
            let (_, low, high) = SLIDERS[i];
            ((*self.value(i) - low) / (high - low)).clamp(0.0, 1.0)
        });
        let s = &mut self.shell.sheet;
        let held = s.hold.as_ref().filter(|h| h.sliding != Some(false)).and_then(|h| h.slider);
        let (a, b) = s.knobs.get_or_insert_with(|| (on.map(Spring::at), at.map(Spring::at)));
        for i in 0..on.len() {
            a[i].step(on[i], 420.0, 28.0, 0.002, dt);
        }
        for i in 0..at.len() {
            b[i].step(at[i], 900.0, 52.0, 0.001, dt);
            s.grip[i].step((held == Some(i)) as u8 as f32, 380.0, 24.0, 0.002, dt);
        }
    }

    /// A glass knob on a line: the line shows through it, larger, up to `end`.
    pub(super) fn knob(&mut self, q: Rect, lifted: f32, before: Rgb, after: Rgb, end: f32) {
        // A little shade keeps the edge visible on bright covers.
        let (mid, b) = (q.x + q.w / 2.0, q.h * 0.04);
        self.p.fill(rect(q.x - b, q.y - b, q.w + 2.0 * b, q.h + 2.0 * b), q.h / 2.0 + b, Rgb::BLACK, 0.35);
        self.p.fill(q, q.h / 2.0, before.mix(after, 0.5).mix(TEXT, 0.45), 0.5 - 0.25 * lifted);
        let (t, edge) = (q.h * (0.34 + 0.1 * lifted), q.h * 0.16);
        self.p.fill(rect(q.x + edge, q.y + (q.h - t) / 2.0, q.w / 2.0 - edge, t), t / 2.0, before, 0.95);
        let right = end.min(q.x + q.w - edge);
        if right > mid + 1.0 {
            self.p.fill(rect(mid, q.y + (q.h - t) / 2.0, right - mid, t), t / 2.0, after, 0.8);
        }
        self.p.bead(q, 1.0);
    }

    // ---- fingers ----

    pub(super) fn press_sheet(&mut self, x: f32, y: f32) -> bool {
        let r = self.room();
        let area = list(&r);
        let s = &mut self.shell.sheet;
        s.hold = None;
        let moved = std::mem::take(&mut s.speed) != 0.0;
        if !area.has(x, y) {
            return false;
        }
        let at = y - area.y + s.scroll;
        let slider = parts(&r).0.into_iter().find_map(|(q, p)| match p {
            Part::Slider(i) if q.has(x, at) => Some(i),
            _ => None,
        });
        s.hold = Some(Hold { x, y, slider, sliding: None });
        moved
    }
    pub(super) fn drag_sheet(&mut self, x: f32, y: f32) -> bool {
        let Some(h) = &mut self.shell.sheet.hold else { return false };
        let (dx, dy) = (h.x - x, h.y - y);
        let sliding = *h.sliding.get_or_insert(h.slider.is_some() && dx.abs() > dy.abs());
        (h.x, h.y) = (x, y);
        match h.slider {
            Some(i) if sliding => self.slide(i, x),
            _ => self.sheet_scroll(dy),
        }
        true
    }
    pub(super) fn release_sheet(&mut self, vy: f32) {
        match self.shell.sheet.hold.take().and_then(|h| h.sliding) {
            Some(true) => self.cfg.save(),
            Some(false) => self.shell.sheet.speed = -vy,
            None => {}
        }
    }

    pub(super) fn tap_sheet(&mut self, x: f32, y: f32) -> Tap {
        let r = self.room();
        let area = list(&r);
        if !area.has(x, y) {
            self.shell.settings = false;
            return Tap::Nothing;
        }
        let at = y - area.y + self.shell.sheet.scroll;
        let Some((_, part)) = parts(&r).0.into_iter().find(|(q, _)| q.has(x, at)) else { return Tap::Nothing };
        match part {
            Part::Head(_) => return Tap::Nothing,
            Part::Full => {
                self.set_night(true);
                return Tap::Full;
            }
            Part::Style(i) => self.cfg.style = Style::ALL[i],
            Part::Toggle(i) => {
                let s = self.switch(i);
                *s = !*s;
            }
            Part::Slider(i) => self.slide(i, x),
            Part::Preset(i) => {
                let c = PRESETS[i].1.map(String::from);
                [self.cfg.lyric_color, self.cfg.accent_color, self.cfg.glow_a, self.cfg.glow_b] = c;
                self.cfg.match_album = false;
            }
        }
        self.cfg.save();
        Tap::Nothing
    }

    // ---- drawing ----

    /// Draws the bar, or as much of the sheet as has come up. Returns whether it moves.
    pub(super) fn settings(&mut self, r: &Room, w: f32, h: f32, dt: f32) -> bool {
        // A little below 0 or above 1 while it springs; `k` stays inside.
        let open = self.shell.drawer.x;
        let k = open.clamp(0.0, 1.0);
        let (u, pad) = (r.u, r.u * (0.075 - 0.025 * k));
        if k > 0.0 {
            self.p.fill(rect(0.0, 0.0, w, h), 0.0, Rgb::BLACK, 0.6 * k);
        }
        let shift = (r.bar.y - r.header.h) * (1.0 - open);
        let y = r.header.h + shift;
        // A floating bar that grows into the sheet, whose lower corners lie outside the screen.
        let (side, corner) = (u * 0.03 * (1.0 - k), u * 0.06);
        let high = u * 0.122 + (h - y + corner - u * 0.122) * (k * 8.0).min(1.0);
        self.p.glass(rect(side, y + u * 0.004, w - 2.0 * side, high), corner, RAISED.mix(BG, k), 0.45 + 0.3 * k, 1.0);
        let mid = y + u * 0.065;
        self.label("Settings", pad, mid, u * 0.042, 700, Align::Left, TEXT, 1.0);
        // An arrow that turns over as the sheet opens.
        let (x, d, t) = (w - pad - u * 0.025, u * 0.02, u * 0.012 * (1.0 - 2.0 * k));
        self.p.line((x - d, mid + t), (x, mid - t), u * 0.007, TEXT, 0.9);
        self.p.line((x, mid - t), (x + d, mid + t), u * 0.007, TEXT, 0.9);
        if k <= 0.0 {
            self.shell.sheet.knobs = None;
            return false;
        }
        self.knobs(dt);
        let v = self.shell.sheet.speed;
        if v != 0.0 {
            self.sheet_scroll(v * dt);
            let v = self.shell.sheet.speed * (-2.6 * dt).exp();
            self.shell.sheet.speed = if v.abs() < 24.0 { 0.0 } else { v };
        }
        let mut area = list(r);
        area.y += shift;
        area.h += (-shift).max(0.0);
        // The screen may have been turned since.
        self.sheet_scroll(0.0);
        let up = self.shell.sheet.scroll;
        self.p.clip(area);
        for (mut q, part) in parts(r).0 {
            q.y += area.y - up;
            if q.y < area.y + area.h && q.y + q.h > area.y {
                self.part(q, part, u);
            }
        }
        self.p.unclip();
        // The demos keep singing.
        true
    }

    fn part(&mut self, q: Rect, part: Part, u: f32) {
        let mid = q.y + q.h / 2.0;
        let accent = self.palette.lyric;
        let size = u * 0.038;
        match part {
            Part::Full => {
                let b = rect(q.x, q.y + u * 0.01, q.w, u * 0.1);
                self.p.fill(b, u * 0.025, accent, 1.0);
                self.label("Full-screen player", q.x + q.w / 2.0, mid, size, 600, Align::Center, Rgb(0.08, 0.05, 0.05), 1.0);
            }
            Part::Head(s) => self.label(s, q.x, mid + u * 0.015, u * 0.036, 600, Align::Left, MUTED, 1.0),
            Part::Style(i) => self.card(q, Style::ALL[i], u),
            Part::Toggle(i) => {
                let at = self.shell.sheet.knobs.as_ref().map_or(0.0, |k| k.0[i].x);
                self.label(TOGGLES[i], q.x, mid, size, 500, Align::Left, TEXT, 1.0);
                let (sw, sh, edge) = (u * 0.122, u * 0.062, u * 0.006);
                let track = rect(q.x + q.w - sw, mid - sh / 2.0, sw, sh);
                self.p.fill(track, sh / 2.0, LINE.mix(accent, at.clamp(0.0, 1.0)), 1.0);
                // It is longest halfway, like the drop on the tabs.
                let long = u * (0.066 + 0.024 * (1.0 - (2.0 * at - 1.0).abs()).max(0.0));
                let x = track.x + edge + (sw - 2.0 * edge - long) * at.clamp(-0.04, 1.04);
                let drop = rect(x, track.y + edge, long, sh - 2.0 * edge);
                self.p.fill(drop, drop.h / 2.0, TEXT, 0.42);
                self.p.bead(drop, 1.0);
            }
            Part::Slider(i) => {
                let (name, low, high) = SLIDERS[i];
                let v = *self.value(i);
                let text = if i == 3 { format!("{v:+.2} s") } else { format!("{:.0}%", v * 100.0) };
                let (top, y) = (q.y + q.h * 0.32, q.y + q.h * 0.72);
                self.label(name, q.x, top, size, 500, Align::Left, TEXT, 1.0);
                self.label(&text, q.x + q.w, top, size * 0.9, 500, Align::Right, MUTED, 1.0);
                let s = &self.shell.sheet;
                let moved = s.knobs.as_ref().map_or(Spring::at((v - low) / (high - low)), |k| k.1[i]);
                let (k, lift) = (moved.x.clamp(0.0, 1.0), s.grip[i].x);
                let t = u * 0.012;
                // Speed stretches it.
                let fast = (moved.v.abs() * 0.08).min(0.35);
                let (kw, kh) = (u * (0.066 + 0.02 * lift) * (1.0 + fast), u * (0.044 + 0.016 * lift) * (1.0 - fast * 0.4));
                let x = q.x + kw / 2.0 + (q.w - kw) * k;
                self.p.fill(rect(q.x, y - t / 2.0, q.w, t), t / 2.0, LINE, 1.0);
                self.p.fill(rect(q.x, y - t / 2.0, x - q.x, t), t / 2.0, accent, 1.0);
                self.knob(rect(x - kw / 2.0, y - kh / 2.0, kw, kh), lift.clamp(0.0, 1.0), accent, LINE, q.x + q.w);
            }
            Part::Preset(i) => {
                let (name, c) = PRESETS[i];
                let on = self.preset_chosen(i);
                let (x, y, rad) = (q.x + q.w / 2.0, q.y + q.h * 0.36, u * 0.042);
                self.p.circle(x, y, rad, Rgb::hex(c[0]).unwrap_or(accent), 1.0);
                self.p.circle(x, y, rad * 0.45, Rgb::hex(c[2]).unwrap_or(accent), 1.0);
                if on {
                    self.p.ring(x, y, rad * 1.25, u * 0.006, TEXT, 1.0);
                }
                self.label(name, x, q.y + q.h * 0.82, u * 0.029, 500, Align::Center, if on { TEXT } else { MUTED }, 1.0);
            }
        }
    }

    /// A lyric style at work, on the playing song if its lyrics are known.
    fn card(&mut self, q: Rect, style: Style, u: f32) {
        let own = self.music.playing && self.music.track().is_some_and(|t| t.title == self.track.title && t.artist == self.track.artist);
        let at = self.music.position() + self.cfg.offset;
        let demo = (self.shell.sheet.time() + 6.0) % DEMO_LEN;
        let radius = u * 0.028;
        let on = self.cfg.style == style;
        // A larger box behind makes the border.
        let b = if on { u * 0.007 } else { u * 0.003 };
        self.p.fill(rect(q.x - b, q.y - b, q.w + 2.0 * b, q.h + 2.0 * b), radius + b, if on { self.palette.lyric } else { LINE }, 1.0);
        self.p.fill(q, radius, Rgb::BLACK, 1.0);
        let (song, t) = match &self.song {
            Some(s) if own => (s, at),
            _ => (&self.shell.sheet.demo, demo),
        };
        let v = View {
            cx: q.x + q.w / 2.0,
            cy: q.y + q.h * 0.42,
            w: q.w * 0.96,
            h: q.h,
            size: q.w * 0.093,
            alpha: 1.0,
            icons: self.cfg.icons,
            shadow: false,
        };
        let inner = rect(q.x + b, q.y + b, q.w - 2.0 * b, q.h - 2.0 * b);
        self.p.clip(inner);
        styles::draw(style, &mut self.p, song, t, v, self.palette);
        self.p.unclip();
        let low = rect(q.x + radius * 0.3, q.y + q.h * 0.6, q.w - radius * 0.6, q.h * 0.4 - radius * 0.3);
        self.p.gradient(low, (Rgb::BLACK, 0.0), (Rgb::BLACK, 0.95));
        self.label(style.name(), q.x + u * 0.025, q.y + q.h - u * 0.036, u * 0.031, 600, Align::Left, if on { self.palette.lyric } else { TEXT }, 1.0);
    }

    /// Light running around the edges of the screen, as on the PC.
    pub(super) fn edge_light(&mut self) {
        let (w, h) = self.size;
        let t = self.shell.sheet.time();
        let unit = w.min(h) / 1080.0;
        let core = (1.0 + self.cfg.thickness * 9.0) * unit;
        let deep = core + (20.0 + self.cfg.glow * 130.0) * unit;
        let around = 2.0 * (w + h);
        let pal = self.palette;
        let at = |d: f32| {
            let u = d / around;
            let wave = |speed: f32, phase: f32, width: f32| {
                let x = (u - t * speed + phase).rem_euclid(1.0) - 0.5;
                (-(x / width).powi(4)).exp()
            };
            let on = wave(0.055, 0.0, 0.24).max(wave(0.085, 0.45, 0.15) * 0.8) * 0.85;
            let mix = 0.5 + 0.5 * ((u * 2.0 - t * 0.07) * std::f32::consts::TAU).sin();
            (pal.glow_a.mix(pal.glow_b, mix), on.min(1.0))
        };
        // Colours are given from the left or the top; the way around is clockwise.
        let edges = [
            (rect(0.0, 0.0, w, deep), 0.0, w, false),
            (rect(w - deep, 0.0, deep, h), w, h, false),
            (rect(0.0, h - deep, w, deep), w + h, w, true),
            (rect(0.0, 0.0, deep, h), 2.0 * w + h, h, true),
        ];
        for (i, (r, from, long, back)) in edges.into_iter().enumerate() {
            let colours: Vec<_> = (0..=STEPS)
                .map(|n| {
                    let k = n as f32 / STEPS as f32;
                    at(from + long * if back { 1.0 - k } else { k })
                })
                .collect();
            self.p.glow(i as i32, r, core / deep, &colours);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SCREENS, player};
    use super::super::{Access, shell::Side};
    use super::*;

    fn open(w: f32, h: f32) -> Player {
        let mut p = player();
        p.size = (w, h);
        p.access = Access::Nothing;
        p.shell.stay(Side::YouTubeMusic);
        p.shell.settings = true;
        p
    }
    /// Scrolls to a part and gives the middle of it.
    fn find(p: &mut Player, want: Part) -> (f32, f32) {
        let r = p.room();
        let q = parts(&r).0.into_iter().find(|(_, x)| *x == want).unwrap().0;
        p.sheet_scroll(-1e6);
        p.sheet_scroll(q.y - list(&r).h * 0.3);
        (q.x + q.w / 2.0, list(&r).y + q.y + q.h / 2.0 - p.shell.sheet.scroll)
    }

    #[test]
    fn everything_in_the_sheet_can_be_reached() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            let r = p.room();
            let (all, _) = parts(&r);
            for (i, (a, _)) in all.iter().enumerate() {
                assert!(a.x >= 0.0 && a.x + a.w <= w + 0.5);
                let apart = |b: &Rect| a.x + a.w <= b.x + 0.5 || b.x + b.w <= a.x + 0.5 || a.y + a.h <= b.y + 0.5 || b.y + b.h <= a.y + 0.5;
                assert!(all[i + 1..].iter().all(|(b, _)| apart(b)), "parts overlap on {w}x{h}");
            }
            for (_, part) in all {
                let (_, y) = find(&mut p, part);
                assert!(list(&r).has(w / 2.0, y), "{part:?} is out of reach on {w}x{h}");
            }
        }
    }

    #[test]
    fn touches_change_the_settings() {
        let (w, h) = SCREENS[0];
        let mut p = open(w, h);
        let (x, y) = find(&mut p, Part::Style(3));
        p.tap(x, y);
        assert!(p.cfg.style == Style::ALL[3]);
        let before = p.cfg.show_glow;
        let (x, y) = find(&mut p, Part::Toggle(0));
        p.tap(x, y);
        assert_ne!(p.cfg.show_glow, before);
        let (x, y) = find(&mut p, Part::Preset(2));
        p.tap(x, y);
        assert!(p.preset_chosen(2));
        let (x, y) = find(&mut p, Part::Full);
        assert_eq!(p.tap(x, y), Tap::Full);
        p.tap(w / 2.0, 5.0);
        assert!(!p.shell.settings);
    }

    #[test]
    fn a_slider_slides_and_the_rest_scrolls() {
        let (w, h) = SCREENS[0];
        let mut p = open(w, h);
        let (x, y) = find(&mut p, Part::Slider(0));
        let up = p.shell.sheet.scroll;
        p.press(x, y);
        assert!(p.drag(w - 2.0, y));
        p.release(0.0, 0.0);
        assert!((p.cfg.size - 1.8).abs() < 0.01 && p.shell.sheet.scroll == up);
        p.press(x, y);
        p.drag(x, y + 60.0);
        p.release(0.0, 0.0);
        assert!((p.cfg.size - 1.8).abs() < 0.01 && p.shell.sheet.scroll < up);
    }

    #[test]
    fn knobs_lift_under_a_finger_and_follow_the_settings() {
        let (w, h) = SCREENS[0];
        let mut p = open(w, h);
        p.knobs(0.016);
        let on = p.cfg.show_glow;
        let (x, y) = find(&mut p, Part::Toggle(0));
        p.tap(x, y);
        let (x, y) = find(&mut p, Part::Slider(0));
        p.press(x, y);
        p.drag(w - 2.0, y);
        p.knobs(0.016);
        let first = p.shell.sheet.knobs.unwrap().0[0].x;
        assert!(first > 0.0 && first < 1.0, "the switch jumped");
        for _ in 0..90 {
            p.knobs(0.016);
        }
        let (a, b) = p.shell.sheet.knobs.unwrap();
        assert_eq!((a[0].x, b[0].x, p.shell.sheet.grip[0].x), (!on as u8 as f32, 1.0, 1.0));
        p.release(0.0, 0.0);
        for _ in 0..90 {
            p.knobs(0.016);
        }
        assert_eq!(p.shell.sheet.grip[0].x, 0.0);
    }

    #[test]
    fn the_sheet_draws_every_demo() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            for _ in 0..3 {
                p.shell.drawer = crate::drop::Spring::at(1.0);
                assert!(p.frame(w, h, 0.0, false));
            }
            assert!(p.p.out.len() > 300);
        }
    }
}
