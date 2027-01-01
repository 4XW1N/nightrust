//! The settings, drawn like the panel of the PC version: live lyric styles, switches, sliders and
//! colours. Also the light that runs along the edges of the screen.
use super::material::{Aim, thirds};
use super::shell::Room;
use super::{Player, Tap};
use crate::config::{Design, Edge, PRESETS, Rgb, Style};
use crate::drop::Spring;
use crate::look::{EDGE_STEPS, edge_light};
use crate::lyrics::{DEMO_LEN, Song};
use crate::painter::{Align, Rect, rect};
use crate::styles::{self, View, smooth};
use crate::update::{self, State};
use std::time::Instant;

/// The last one stands with the version.
const TOGGLES: [&str; 8] = ["Edge lighting", "Icons in lyrics", "Match the album cover", "Edge light follows the words", "Nightline screens for Spotify", "Show over other apps", "Lyrics over other apps", "Look for updates every day"];
const SPOTIFY: usize = 4;
const OVER: usize = 5;
/// Name, lowest and highest value.
const SLIDERS: [(&str, f32, f32); 7] = [
    ("Text size", 0.5, 1.8),
    ("Edge thickness", 0.0, 1.0),
    ("Glow spread", 0.0, 1.0),
    ("Lyrics timing", -2.0, 2.0),
    ("Stay over apps after pausing", 0.0, 30.0),
    ("Hours", 0.0, 24.0),
    ("Minutes", 0.0, 59.0),
];
const STAY: usize = 4;
/// These two stand below the sleep timer while it runs.
const HOURS: usize = 5;
const MINUTES: usize = 6;
/// Seconds the demos go on after a touch when the settings are always in sight.
const USED: f32 = 20.0;
/// Kinds of edge light in a row.
const EDGES: usize = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Part {
    Full,
    /// The design.
    Look,
    Head(&'static str),
    Style(usize),
    Toggle(usize),
    Slider(usize),
    /// The sleep timer.
    Stop,
    /// How the edge light moves.
    Edge(usize),
    Preset(usize),
    /// The newer version, at the top.
    News,
    /// This version, and the button that looks for a newer one.
    Version,
    Check,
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
    /// The last touch, for settings that are always in sight.
    touched: Option<Instant>,
}
impl Sheet {
    pub(super) fn new() -> Sheet {
        Sheet { scroll: 0.0, speed: 0.0, hold: None, demo: Song::demo(), began: Instant::now(), knobs: None, grip: Default::default(), touched: None }
    }
    /// Whether the settings were touched a moment ago. Nothing has to move all day beside the songs.
    pub(super) fn used(&self) -> bool {
        self.hold.is_some() || self.speed != 0.0 || self.touched.is_some_and(|t| t.elapsed().as_secs_f32() < USED)
    }
    pub(super) fn held(&self) -> bool {
        self.hold.is_some()
    }
    fn time(&self) -> f32 {
        self.began.elapsed().as_secs_f32()
    }
}

/// The part of the open sheet that scrolls.
pub(super) fn list(r: &Room) -> Rect {
    if let Some(c) = r.column {
        return rect(c.x, r.header.h, c.w, c.h - r.header.h);
    }
    let top = r.header.h + r.u * 0.13;
    rect(0.0, top, r.bar.w, r.bar.y + r.bar.h - top)
}

/// Everything in the sheet from its top, and the whole height.
pub(super) fn parts(r: &Room) -> (Vec<(Rect, Part)>, f32) {
    let u = r.u;
    let all = list(r);
    let w = (all.w - u * 0.1).min(u * 1.1);
    let x = all.x + (all.w - w) / 2.0;
    let mut v = vec![];
    let mut y = u * 0.01;
    let mut row = |v: &mut Vec<(Rect, Part)>, high: f32, p: Part| {
        v.push((rect(x, y, w, high), p));
        y += high;
        y
    };
    if r.news {
        row(&mut v, u * 0.13, Part::News);
    }
    row(&mut v, u * 0.12, Part::Full);
    row(&mut v, u * 0.13, Part::Look);
    let top = row(&mut v, u * 0.12, Part::Head("Lyrics style"));
    let gap = u * 0.03;
    let (cw, ch) = ((w - gap) / 2.0, (w - gap) / 2.0 * 0.57);
    for i in 0..Style::ALL.len() {
        v.push((rect(x + (i % 2) as f32 * (cw + gap), top + (i / 2) as f32 * (ch + gap), cw, ch), Part::Style(i)));
    }
    let mut y = top + Style::ALL.len().div_ceil(2) as f32 * (ch + gap) + u * 0.02;
    for i in (0..TOGGLES.len() - 1).filter(|i| !r.ios || ![SPOTIFY, OVER, OVER + 1].contains(i)) {
        v.push((rect(x, y, w, u * 0.12), Part::Toggle(i)));
        y += u * 0.12;
    }
    v.push((rect(x, y, w, u * 0.14), Part::Stop));
    y += u * 0.14;
    if r.timer {
        for i in [HOURS, MINUTES] {
            v.push((rect(x, y, w, u * 0.16), Part::Slider(i)));
            y += u * 0.16;
        }
    }
    // iOS lets no app draw over others.
    for i in (0..HOURS).filter(|i| !r.ios || *i != STAY) {
        v.push((rect(x, y, w, u * 0.16), Part::Slider(i)));
        y += u * 0.16;
    }
    v.push((rect(x, y, w, u * 0.12), Part::Head("Edge light")));
    y += u * 0.12;
    let (ew, eh, eg) = ((w - u * 0.02 * (EDGES - 1) as f32) / EDGES as f32, u * 0.2, u * 0.02);
    for i in 0..Edge::ALL.len() {
        v.push((rect(x + (i % EDGES) as f32 * (ew + eg), y + (i / EDGES) as f32 * (eh + eg), ew, eh), Part::Edge(i)));
    }
    y += Edge::ALL.len().div_ceil(EDGES) as f32 * (eh + eg);
    v.push((rect(x, y, w, u * 0.12), Part::Head("Colours")));
    y += u * 0.12;
    let pw = w / PRESETS.len() as f32;
    for i in 0..PRESETS.len() {
        v.push((rect(x + i as f32 * pw, y, pw, u * 0.17), Part::Preset(i)));
    }
    y += u * 0.17;
    // The system's own bar lies over the end.
    let end = u * 0.05 + if r.column.is_some() { r.bar.h } else { r.bar.h - u * 0.13 };
    if r.ios {
        return (v, y + end);
    }
    v.push((rect(x, y, w, u * 0.12), Part::Head("Updates")));
    y += u * 0.12;
    v.push((rect(x, y, w, u * 0.12), Part::Toggle(TOGGLES.len() - 1)));
    y += u * 0.12;
    let side = u * 0.32;
    v.push((rect(x, y, w - side, u * 0.14), Part::Version));
    v.push((rect(x + w - side, y + u * 0.01, side, u * 0.12), Part::Check));
    (v, y + u * 0.14 + end)
}

fn full_button(q: Rect, u: f32) -> Rect {
    rect(q.x, q.y + u * 0.01, q.w, u * 0.1)
}

/// Which of the three designs a finger is on.
fn third(q: Rect, x: f32) -> usize {
    (((x - q.x) / q.w * 3.0).max(0.0) as usize).min(2)
}

impl Player {
    fn value(&self, i: usize) -> f32 {
        match i {
            0 => self.cfg.size,
            1 => self.cfg.thickness,
            2 => self.cfg.glow,
            STAY => self.cfg.over_stay,
            HOURS => (self.music.minutes / 60) as f32,
            MINUTES => (self.music.minutes % 60) as f32,
            _ => self.cfg.offset,
        }
    }
    fn set_value(&mut self, i: usize, v: f32) {
        match i {
            0 => self.cfg.size = v,
            1 => self.cfg.thickness = v,
            2 => self.cfg.glow = v,
            STAY => self.cfg.over_stay = v,
            HOURS | MINUTES => {
                let (m, v) = (self.music.minutes, v as u32);
                self.music.stop_after(if i == HOURS { v * 60 + m % 60 } else { m / 60 * 60 + v });
                self.cfg.sleep_minutes = self.music.minutes;
            }
            _ => self.cfg.offset = v,
        }
    }
    fn switch(&mut self, i: usize) -> &mut bool {
        match i {
            0 => &mut self.cfg.show_glow,
            1 => &mut self.cfg.icons,
            2 => &mut self.cfg.match_album,
            3 => &mut self.cfg.pulse,
            SPOTIFY => &mut self.cfg.spotify_here,
            OVER => &mut self.cfg.over_apps,
            6 => &mut self.cfg.over_lyrics,
            _ => &mut self.cfg.check_updates,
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
        let steps = if i >= STAY { 1.0 } else { 20.0 };
        let v = ((v * steps).round() / steps).clamp(low, high);
        // The sleep timer starts anew only when its length changes.
        if v != self.value(i) {
            self.set_value(i, v);
        }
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
            ((self.value(i) - low) / (high - low)).clamp(0.0, 1.0)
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
        if self.look.flat {
            return self.p.circle(q.x + q.w / 2.0, q.y + q.h / 2.0, q.h * (0.38 + 0.06 * lifted), self.look.text, 1.0);
        }
        // A little shade keeps the edge visible on bright covers.
        let (mid, b) = (q.x + q.w / 2.0, q.h * 0.04);
        self.p.fill(rect(q.x - b, q.y - b, q.w + 2.0 * b, q.h + 2.0 * b), q.h / 2.0 + b, Rgb::BLACK, 0.35);
        self.p.fill(q, q.h / 2.0, before.mix(after, 0.5).mix(self.look.text, 0.45), 0.5 - 0.25 * lifted);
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
        s.touched = Some(Instant::now());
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
            // Beside the songs they are always open.
            self.shell.settings = false;
            return Tap::Nothing;
        }
        let at = y - area.y + self.shell.sheet.scroll;
        let Some((q, part)) = parts(&r).0.into_iter().find(|(q, _)| q.has(x, at)) else { return Tap::Nothing };
        match part {
            Part::Head(_) | Part::Version => return Tap::Nothing,
            Part::Stop => {
                self.music.next_stop();
                return Tap::Nothing;
            }
            Part::Check => {
                update::check(&self.update);
                return Tap::Nothing;
            }
            Part::News => {
                let asked = *self.update.lock().unwrap() == State::Installing;
                if asked {
                    // Android's question was left without an answer.
                    _ = crate::package::open(&update::file());
                } else {
                    update::install(&self.update);
                }
                return Tap::Nothing;
            }
            Part::Full => {
                self.set_night(true);
                return Tap::Full;
            }
            Part::Look => self.cfg.design = Design::ALL[third(q, x)],
            Part::Style(i) => self.cfg.style = Style::ALL[i],
            Part::Toggle(i) => {
                let s = self.switch(i);
                *s = !*s;
                if i == SPOTIFY {
                    self.cfg.save();
                    return self.spotify_switched();
                }
                if i == OVER && self.cfg.over_apps {
                    self.cfg.save();
                    return Tap::Over;
                }
            }
            Part::Slider(i) => self.slide(i, x),
            Part::Edge(i) => {
                self.cfg.edge = Edge::ALL[i];
                // Choosing one is asking to see it.
                self.cfg.show_glow = true;
            }
            Part::Preset(i) => {
                let c = PRESETS[i].1.map(String::from);
                [self.cfg.lyric_color, self.cfg.accent_color, self.cfg.glow_a, self.cfg.glow_b] = c;
                self.cfg.match_album = false;
            }
        }
        self.cfg.save();
        Tap::Nothing
    }

    /// What a finger is on, for the ripple.
    pub(super) fn aim_sheet(&mut self, x: f32, y: f32) -> Option<Aim> {
        let (r, look) = (self.room(), self.look);
        let (u, area) = (r.u, list(&r));
        let up = area.y - self.shell.sheet.scroll;
        if !area.has(x, y) {
            return None;
        }
        let (mut q, part) = parts(&r).0.into_iter().find(|(q, _)| q.has(x, y - up))?;
        q.y += up;
        let (r, radius, c) = match part {
            Part::Full | Part::News => (full_button(q, u), u * 0.05, look.on_main),
            Part::Look => {
                let h = thirds(q, u)[third(q, x)];
                (h, h.h / 2.0, look.text)
            }
            Part::Style(_) => (q, u * 0.028, look.text),
            Part::Edge(_) => (q, u * 0.028, look.text),
            Part::Toggle(_) | Part::Preset(_) | Part::Stop => (q, u * 0.036, look.text),
            Part::Check => (full_button(q, u), u * 0.05, look.text),
            Part::Head(_) | Part::Version | Part::Slider(_) => return None,
        };
        Some(Aim { r, radius, c })
    }

    // ---- drawing ----

    /// Draws the bar, or as much of the sheet as has come up. Returns whether it moves.
    pub(super) fn settings(&mut self, r: &Room, w: f32, h: f32, dt: f32) -> bool {
        if let Some(c) = r.column {
            // They come in from the right with the songs, and the seam is a thin line.
            let away = c.w * (1.0 - smooth(self.shell.reveal()));
            self.p.fill(rect(c.x + away, 0.0, c.w, h), 0.0, self.look.raised.mix(self.look.bg, if self.look.you { 0.0 } else { 0.5 }), 1.0);
            self.p.fill(rect(c.x + away, 0.0, 1.5, h), 0.0, self.look.line, 1.0);
            self.label("Settings", c.x + away + r.u * 0.05, self.shell.edges.0 + r.u * 0.075, r.u * 0.042, 700, Align::Left, self.look.text, 1.0);
            self.sheet_parts(r, (away, 0.0), dt);
            return away > 0.0 || self.music.playing || self.shell.sheet.used();
        }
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
        let tint = if self.look.you { self.look.raised } else { self.look.raised.mix(self.look.bg, k) };
        self.pane(rect(side, y + u * 0.004, w - 2.0 * side, high), corner, tint, 0.45 + 0.3 * k, 1.0);
        if self.look.you {
            self.p.fill(rect(w / 2.0 - u * 0.039, y + u * 0.02, u * 0.078, u * 0.0097), u * 0.005, self.look.muted, 0.6 * k);
        }
        let mid = y + u * 0.065;
        self.label("Settings", pad, mid, u * 0.042, 700, Align::Left, self.look.text, 1.0);
        // An arrow that turns over as the sheet opens.
        let (x, d, t) = (w - pad - u * 0.025, u * 0.02, u * 0.012 * (1.0 - 2.0 * k));
        self.p.line((x - d, mid + t), (x, mid - t), u * 0.007, self.look.text, 0.9);
        self.p.line((x, mid - t), (x + d, mid + t), u * 0.007, self.look.text, 0.9);
        if k <= 0.0 {
            self.shell.sheet.knobs = None;
            return false;
        }
        self.sheet_parts(r, (0.0, shift), dt);
        // The demos keep singing.
        true
    }

    /// Everything in the list, moved by `away` while it comes in.
    fn sheet_parts(&mut self, r: &Room, away: (f32, f32), dt: f32) {
        let shift = away.1;
        self.knobs(dt);
        let v = self.shell.sheet.speed;
        if v != 0.0 {
            self.sheet_scroll(v * dt);
            let v = self.shell.sheet.speed * (-2.6 * dt).exp();
            self.shell.sheet.speed = if v.abs() < 24.0 { 0.0 } else { v };
        }
        let mut area = list(r);
        area.x += away.0;
        area.y += shift;
        area.h += (-shift).max(0.0);
        // The screen may have been turned since.
        self.sheet_scroll(0.0);
        let up = self.shell.sheet.scroll;
        self.p.clip(area);
        for (mut q, part) in parts(r).0 {
            q.x += away.0;
            q.y += area.y - up;
            if q.y < area.y + area.h && q.y + q.h > area.y {
                self.part(q, part, r.u);
            }
        }
        self.p.unclip();
    }

    fn part(&mut self, q: Rect, part: Part, u: f32) {
        let mid = q.y + q.h / 2.0;
        let accent = self.look.accent;
        let size = u * 0.038;
        match part {
            Part::Full => {
                let b = full_button(q, u);
                let (radius, fill, front) = if self.look.you { (self.corner(b), self.look.main, self.look.on_main) } else { (u * 0.025, accent, Rgb(0.08, 0.05, 0.05)) };
                self.p.fill(b, radius, fill, 1.0);
                self.label("Full-screen player", q.x + q.w / 2.0, mid, size, 600, Align::Center, front, 1.0);
            }
            Part::News => {
                let s = match &*self.update.lock().unwrap() {
                    State::Available(r) => format!("Update to Nightline {}", r.version),
                    State::Downloading(k) => format!("Downloading… {:.0}%", k * 100.0),
                    _ => "Install the update".into(),
                };
                self.button(full_button(q, u), &s, true);
            }
            Part::Version => {
                let s = match &*self.update.lock().unwrap() {
                    State::Unknown => String::new(),
                    State::Checking => "Checking…".into(),
                    State::Current => "Up to date".into(),
                    State::Failed(why) => why.clone(),
                    _ => "A new version is ready, see the top".into(),
                };
                let s = self.cut(&s, u * 0.032, 400, q.w - u * 0.02);
                self.label(&format!("Version {}", update::VERSION), q.x, mid - u * 0.024, size, 500, Align::Left, self.look.text, 1.0);
                self.label(&s, q.x, mid + u * 0.028, u * 0.032, 400, Align::Left, self.look.muted, 1.0);
            }
            Part::Stop => {
                let on = self.music.stop.is_some();
                self.label("Sleep timer", q.x, mid - u * 0.024, size, 500, Align::Left, self.look.text, 1.0);
                self.label("For music that Nightline plays", q.x, mid + u * 0.028, u * 0.032, 400, Align::Left, self.look.muted, 1.0);
                self.label(&self.music.stop_name(), q.x + q.w, mid, size, 600, Align::Right, if on { accent } else { self.look.muted }, 1.0);
            }
            Part::Check => self.button(full_button(q, u), "Check now", false),
            Part::Look => self.designs(q, u),
            Part::Head(s) => self.label(s, q.x, mid + u * 0.015, u * 0.036, 600, Align::Left, self.look.muted, 1.0),
            Part::Style(i) => self.card(q, Style::ALL[i], u),
            Part::Toggle(i) => {
                let at = self.shell.sheet.knobs.as_ref().map_or(0.0, |k| k.0[i].x);
                self.label(TOGGLES[i], q.x, mid, size, 500, Align::Left, self.look.text, 1.0);
                if self.look.you {
                    return self.switch_you(q.x + q.w, mid, u, at, q);
                }
                let (sw, sh, edge) = (u * 0.122, u * 0.062, u * 0.006);
                let track = rect(q.x + q.w - sw, mid - sh / 2.0, sw, sh);
                self.p.fill(track, sh / 2.0, self.look.line.mix(accent, at.clamp(0.0, 1.0)), 1.0);
                // It is longest halfway, like the drop on the tabs.
                let long = u * (0.066 + 0.024 * (1.0 - (2.0 * at - 1.0).abs()).max(0.0));
                let x = track.x + edge + (sw - 2.0 * edge - long) * at.clamp(-0.04, 1.04);
                let drop = rect(x, track.y + edge, long, sh - 2.0 * edge);
                self.p.fill(drop, drop.h / 2.0, self.look.text, if self.look.flat { 1.0 } else { 0.42 });
                if !self.look.flat {
                    self.p.bead(drop, 1.0);
                }
            }
            Part::Slider(i) => {
                let (name, low, high) = SLIDERS[i];
                let v = self.value(i);
                let text = match i {
                    3 => format!("{v:+.2} s"),
                    STAY => format!("{v:.0} s"),
                    HOURS => format!("{v:.0} h"),
                    MINUTES => format!("{v:.0} min"),
                    _ => format!("{:.0}%", v * 100.0),
                };
                let (top, y) = (q.y + q.h * 0.32, q.y + q.h * 0.72);
                self.label(name, q.x, top, size, 500, Align::Left, self.look.text, 1.0);
                self.label(&text, q.x + q.w, top, size * 0.9, 500, Align::Right, self.look.muted, 1.0);
                let s = &self.shell.sheet;
                let moved = s.knobs.as_ref().map_or(Spring::at((v - low) / (high - low)), |k| k.1[i]);
                let (k, lift) = (moved.x.clamp(0.0, 1.0), s.grip[i].x);
                if self.look.you {
                    return self.slider_you(q, y, u, k, lift.clamp(0.0, 1.0));
                }
                let t = u * 0.012;
                if self.look.flat {
                    let half = u * (0.02 + 0.006 * lift.clamp(0.0, 1.0));
                    let x = q.x + half + (q.w - 2.0 * half) * k;
                    self.p.fill(rect(q.x, y - t / 2.0, q.w, t), t / 2.0, self.look.line, 1.0);
                    self.p.fill(rect(q.x, y - t / 2.0, x - q.x, t), t / 2.0, accent, 1.0);
                    return self.p.circle(x, y, half, self.look.text, 1.0);
                }
                // Speed stretches it.
                let fast = (moved.v.abs() * 0.08).min(0.35);
                let (kw, kh) = (u * (0.066 + 0.02 * lift) * (1.0 + fast), u * (0.044 + 0.016 * lift) * (1.0 - fast * 0.4));
                let x = q.x + kw / 2.0 + (q.w - kw) * k;
                self.p.fill(rect(q.x, y - t / 2.0, q.w, t), t / 2.0, self.look.line, 1.0);
                self.p.fill(rect(q.x, y - t / 2.0, x - q.x, t), t / 2.0, accent, 1.0);
                self.knob(rect(x - kw / 2.0, y - kh / 2.0, kw, kh), lift.clamp(0.0, 1.0), accent, self.look.line, q.x + q.w);
            }
            Part::Edge(i) => {
                let (k, on) = (self.look, self.cfg.edge == Edge::ALL[i]);
                // A small screen with its light at work. A larger box behind makes the border.
                let (radius, b) = (u * 0.028, if on { u * 0.007 } else { u * 0.003 });
                self.p.fill(rect(q.x - b, q.y - b, q.w + 2.0 * b, q.h + 2.0 * b), radius + b, if on { k.accent } else { k.line }, 1.0);
                let core = u * (0.004 + 0.008 * self.cfg.thickness);
                let deep = core + u * (0.025 + 0.045 * self.cfg.glow);
                // Quicker than the real one, to show the movement at a glance.
                let t = self.shell.sheet.time() * 2.0;
                self.small_light(q, radius, Edge::ALL[i], t, core, deep, u / 270.0);
                self.label(Edge::ALL[i].name(), q.x + q.w / 2.0, mid, u * 0.034, 600, Align::Center, if on { k.accent } else { k.text }, 1.0);
            }
            Part::Preset(i) => {
                let (name, c) = PRESETS[i];
                let on = self.preset_chosen(i);
                let (x, y, rad) = (q.x + q.w / 2.0, q.y + q.h * 0.36, u * 0.042);
                self.p.circle(x, y, rad, Rgb::hex(c[0]).unwrap_or(accent), 1.0);
                self.p.circle(x, y, rad * 0.45, Rgb::hex(c[2]).unwrap_or(accent), 1.0);
                if on {
                    self.p.ring(x, y, rad * 1.25, u * 0.006, self.look.text, 1.0);
                }
                self.label(name, x, q.y + q.h * 0.82, u * 0.029, 500, Align::Center, if on { self.look.text } else { self.look.muted }, 1.0);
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
        self.p.fill(rect(q.x - b, q.y - b, q.w + 2.0 * b, q.h + 2.0 * b), radius + b, if on { self.look.accent } else { self.look.line }, 1.0);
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
        self.label(style.name(), q.x + u * 0.025, q.y + q.h - u * 0.036, u * 0.031, 600, Align::Left, if on { self.look.accent } else { self.look.text }, 1.0);
    }

    /// Light running around the edges of the screen, as on the PC.
    pub(super) fn edge_light(&mut self) {
        let (w, h) = self.size;
        let (t, level) = self.light;
        let unit = w.min(h) / 1080.0;
        let core = (1.0 + self.cfg.thickness * 9.0) * unit;
        let deep = core + (20.0 + self.cfg.glow * 130.0) * unit;
        let edge = self.cfg.edge;
        let around = 2.0 * (w + h);
        let pal = self.palette;
        let at = |d: f32| {
            let (mix, on) = edge_light(edge, d / around, t, level);
            (pal.glow_a.mix(pal.glow_b, mix), on)
        };
        // Colours are given from the left or the top; the way around is clockwise.
        let edges = [
            (rect(0.0, 0.0, w, deep), 0.0, w, false),
            (rect(w - deep, 0.0, deep, h), w, h, false),
            (rect(0.0, h - deep, w, deep), w + h, w, true),
            (rect(0.0, 0.0, deep, h), 2.0 * w + h, h, true),
        ];
        for (i, (r, from, long, back)) in edges.into_iter().enumerate() {
            let colours: Vec<_> = (0..=EDGE_STEPS)
                .map(|n| {
                    let k = n as f32 / EDGE_STEPS as f32;
                    at(from + long * if back { 1.0 - k } else { k })
                })
                .collect();
            self.p.glow(i as i32, r, core / deep, &colours);
        }
    }

    /// The same light in a small box, worked out here in pixels of size `cell`. Six of these with
    /// `glow` are too much for some graphics drivers.
    #[allow(clippy::too_many_arguments)]
    fn small_light(&mut self, q: Rect, radius: f32, edge: Edge, t: f32, core: f32, deep: f32, cell: f32) {
        let (nx, ny) = (((q.w / cell) as usize).max(2), ((q.h / cell) as usize).max(2));
        let (dx, dy) = (q.w / nx as f32, q.h / ny as f32);
        let pal = self.palette;
        let at = |d: f32| {
            let (mix, on) = edge_light(edge, d / (2.0 * (q.w + q.h)), t, 0.5);
            (pal.glow_a.mix(pal.glow_b, mix), on)
        };
        let fall = |d: f32| {
            let k = ((d - core) / (deep - core)).clamp(0.0, 1.0);
            if d <= core { 1.0 } else { 0.62 * (-5.0 * k).exp() * (1.0 - k) }
        };
        let (xs, ys): (Vec<f32>, Vec<f32>) = ((0..nx).map(|n| (n as f32 + 0.5) * dx).collect(), (0..ny).map(|n| (n as f32 + 0.5) * dy).collect());
        let top: Vec<_> = xs.iter().map(|x| at(*x)).collect();
        let right: Vec<_> = ys.iter().map(|y| at(q.w + y)).collect();
        let low: Vec<_> = xs.iter().map(|x| at(2.0 * q.w + q.h - x)).collect();
        let left: Vec<_> = ys.iter().map(|y| at(2.0 * (q.w + q.h) - y)).collect();
        let mut all = Vec::with_capacity(nx * ny);
        for (j, y) in ys.iter().enumerate() {
            for (i, x) in xs.iter().enumerate() {
                let sides = [(top[i], *y), (right[j], q.w - x), (low[i], q.h - y), (left[j], *x)];
                all.push(sides.into_iter().fold(Rgb::BLACK, |c, ((light, on), d)| c.mix(light, on * fall(d))));
            }
        }
        self.p.pixels(q, radius, nx, &all);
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
    fn long_code_lyrics_stay_on_the_screen() {
        let long = "every single word of this very long line has to stay where people can read it on any screen at all";
        let hindi = "दिल को सुकूँ आए कहीं जो तू मिल जाए तो ये सारी दुनिया है क्या है क्या दिल को सुकूँ आए कहीं";
        let arabic = "كل كلمة في هذا السطر الطويل جدا يجب أن تبقى على الشاشة حتى يقرأها الناس في كل مكان";
        let lrc = format!("[00:00.00]{long}\n[00:05.00]{hindi}\n[00:10.00]{arabic}\n[00:15.00]{long}\n[00:20.00]end");
        let song = crate::lyrics::Song::from_lrc(&lrc).unwrap();
        for (w, h) in SCREENS.into_iter().chain([(1920.0, 1080.0), (2400.0, 1080.0)]) {
            for size in [0.5, 1.0, 1.8] {
                let mut p = player();
                let v = styles::View { cx: w / 2.0, cy: h / 2.0, w: w * 0.96, h, size: w.min(h) * 0.115 * size, alpha: 1.0, icons: true, shadow: false };
                for t in [2.0, 4.9, 9.9, 14.9, 19.9] {
                    p.p.begin();
                    styles::draw(crate::config::Style::Code, &mut p.p, &song, t, v, p.palette);
                    let (out, mut i, mut seen) = (p.p.out.clone(), 0, 0);
                    let f = |n: usize| f32::from_bits(out[n] as u32);
                    while i < out.len() {
                        let (left, right) = match out[i] {
                            2 => (f(i + 1), f(i + 1) + f(i + 3)),
                            4 => {
                                let text = p.p.texts[out[i + 1] as usize].clone();
                                (f(i + 4), f(i + 4) + p.p.text_width(&text, "Consolas", f(i + 6), 400))
                            }
                            n => panic!("unexpected drawing {n}"),
                        };
                        assert!(left >= -0.5 && right <= w + 0.5, "{left}..{right} on {w}x{h}, size {size}, {t} s");
                        i += 7;
                        seen += 1;
                    }
                    assert!(seen > 3);
                }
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
        let (x, y) = find(&mut p, Part::Stop);
        for want in ["30 min", "End of song", "Off"] {
            p.tap(x, y);
            assert_eq!(p.music.stop_name(), want);
        }
        p.cfg.show_glow = false;
        let (x, y) = find(&mut p, Part::Edge(4));
        p.tap(x, y);
        assert!(p.cfg.edge == Edge::ALL[4] && p.cfg.show_glow);
        let (x, y) = find(&mut p, Part::Full);
        assert_eq!(p.tap(x, y), Tap::Full);
        p.tap(w / 2.0, 5.0);
        assert!(!p.shell.settings);
    }

    #[test]
    fn the_sleep_timer_takes_any_time_up_to_a_day() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            let shown = |p: &Player| parts(&p.room()).0.iter().filter(|(_, x)| [Part::Slider(HOURS), Part::Slider(MINUTES)].contains(x)).count();
            assert_eq!(shown(&p), 0);
            let (x, y) = find(&mut p, Part::Stop);
            p.tap(x, y);
            assert_eq!(shown(&p), 2);
            let (all, _) = parts(&p.room());
            for (i, (a, _)) in all.iter().enumerate() {
                assert!(all[i + 1..].iter().all(|(b, _)| a.x + a.w <= b.x + 0.5 || b.x + b.w <= a.x + 0.5 || a.y + a.h <= b.y + 0.5 || b.y + b.h <= a.y + 0.5));
            }
            let mut set = |part: usize, to: f32| {
                let (_, y) = find(&mut p, Part::Slider(part));
                let q = parts(&p.room()).0.into_iter().find(|(_, x)| *x == Part::Slider(part)).unwrap().0;
                let x = q.x + q.w * to / SLIDERS[part].2;
                // Dragged there from the middle.
                p.press_sheet(q.x + q.w / 2.0, y);
                p.drag_sheet(q.x + q.w / 2.0 + 9.0, y);
                p.drag_sheet(x, y);
                p.shell.sheet.hold = None;
                (p.music.stop_name(), p.cfg.sleep_minutes)
            };
            assert_eq!(set(HOURS, 7.0), ("7 h 30 min".into(), 450));
            for m in 0..60 {
                assert_eq!(set(MINUTES, m as f32).1, 420 + m);
            }
            assert_eq!(set(HOURS, 0.0), ("59 min".into(), 59));
            assert_eq!(set(MINUTES, 0.0), ("1 min".into(), 1));
            assert_eq!(set(HOURS, 24.0), ("24 h".into(), 1440));
            let (x, y) = find(&mut p, Part::Stop);
            p.tap(x, y);
            assert_eq!((shown(&p), p.music.stop_name().as_str()), (0, "End of song"));
        }
    }

    #[test]
    fn a_newer_version_is_offered_at_the_top() {
        for (w, h) in SCREENS {
            let mut p = open(w, h);
            assert!(parts(&p.room()).0.iter().all(|(_, x)| *x != Part::News));
            for (state, says) in [(State::Downloading(0.42), "Downloading… 42%"), (State::Installing, "Install the update")] {
                *p.update.lock().unwrap() = state;
                p.sheet_scroll(-1e6);
                p.shell.drawer = crate::drop::Spring::at(1.0);
                p.frame(w, h, 0.0, false);
                assert!(p.p.texts.iter().any(|t| t == says));
            }
            // Touching it asks Android again.
            let (x, y) = find(&mut p, Part::News);
            p.tap(x, y);
            assert!(crate::package::take().unwrap().ends_with("nightrust-update.apk"));
            p.update_refused("No room".into());
            p.sheet_scroll(1e6);
            p.frame(w, h, 0.0, false);
            assert!(p.p.texts.iter().any(|t| t == "No room"));
            assert!(parts(&p.room()).0.iter().all(|(_, x)| *x != Part::News));
        }
    }

    #[test]
    fn the_light_moves_with_the_words() {
        let mut p = player();
        p.song = Some(Song::from_lrc("[00:01.00]one two three\n[00:05.00]four").unwrap());
        p.follow_words(0.95, true);
        assert!((p.light.1 - 0.5).abs() < 0.01);
        p.follow_words(1.05, true);
        assert!(p.light.1 > 0.9);
        let mut p = player();
        p.song = Some(Song::from_lrc("[00:01.00]one two three\n[00:05.00]four").unwrap());
        p.cfg.pulse = false;
        p.follow_words(0.95, true);
        p.follow_words(1.05, true);
        assert!((p.light.1 - 0.5).abs() < 0.01);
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
    fn showing_over_other_apps_asks_android_only_when_switched_on() {
        let (w, h) = SCREENS[0];
        let mut p = open(w, h);
        assert!(!p.cfg.over_apps && p.cfg.over_lyrics);
        let (x, y) = find(&mut p, Part::Toggle(OVER));
        assert_eq!(p.tap(x, y), Tap::Over);
        assert!(p.cfg.over_apps);
        assert_eq!(p.tap(x, y), Tap::Nothing);
        assert!(!p.cfg.over_apps);
        let (x, y) = find(&mut p, Part::Toggle(OVER + 1));
        p.tap(x, y);
        assert!(!p.cfg.over_lyrics);
    }

    #[test]
    fn the_picture_over_other_apps_follows_its_switches() {
        let (w, h) = SCREENS[0];
        let mut p = open(w, h);
        p.song = Some(Song::demo());
        let mut drawn = |apps: bool, words: bool, glow: bool, playing: bool| {
            (p.cfg.over_apps, p.cfg.over_lyrics, p.cfg.show_glow) = (apps, words, glow);
            let moving = p.over(h, w, 4.5, playing, false);
            assert_eq!(p.size, (w, h), "touches on the app would miss");
            (moving, p.p.out.len())
        };
        let (moving, all) = drawn(true, true, true, true);
        assert!(moving);
        let (words, glow) = (drawn(true, true, false, true).1, drawn(true, false, true, true).1);
        assert!(words > 0 && glow > 0 && all > words && all > glow);
        assert_eq!(drawn(false, true, true, true), (false, 0));
        // Paused music stays until Android has faded the picture out.
        assert_eq!(drawn(true, true, true, false).1, all);
    }

    #[test]
    fn the_time_after_pausing_is_set_in_whole_seconds() {
        let (w, h) = SCREENS[0];
        let mut p = open(w, h);
        assert_eq!(p.cfg.over_stay, 5.0);
        let (x, y) = find(&mut p, Part::Slider(STAY));
        p.press(x, y);
        assert!(p.drag(w * 0.4, y));
        p.release(0.0, 0.0);
        let s = p.cfg.over_stay;
        assert!(s > 5.0 && s < 20.0 && s.fract() == 0.0, "{s}");
        p.press(x, y);
        p.drag(0.0, y);
        p.release(0.0, 0.0);
        assert_eq!(p.cfg.over_stay, 0.0);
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
