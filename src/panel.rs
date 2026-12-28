//! The settings column on the right of the window: music service, live style previews and controls.
//! It scrolls when the window is too short to show it all.
//! Immediate mode: every frame draws all controls and reports what was changed.
use crate::config::{Config, FONTS, PRESETS, Palette, Rgb, SERVICES, Service, Style};
use crate::lyrics::{Song, Status};
use crate::motion::{Feel, Motion, ease_out, key};
use crate::painter::{Align, Painter, rect};
use crate::styles::{self, View};
use crate::update;

pub const W: f32 = 372.0;
pub const UI: &str = "Segoe UI Variable Text";
pub const BG: Rgb = Rgb(0.055, 0.051, 0.051);
/// A step above the background, for bars and quiet surfaces.
pub const RAISED: Rgb = Rgb(0.086, 0.080, 0.079);
/// Text on light buttons.
pub const INK: Rgb = Rgb(0.08, 0.05, 0.05);
pub const CARD: Rgb = Rgb(0.0, 0.0, 0.0);
pub const LINE: Rgb = Rgb(0.17, 0.16, 0.155);
pub const TEXT: Rgb = Rgb(0.90, 0.88, 0.85);
pub const MUTED: Rgb = Rgb(0.60, 0.575, 0.545);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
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
}

#[derive(Default)]
pub struct Input {
    pub x: f32,
    pub y: f32,
    pub down: bool,
    /// Pressed since the last frame.
    pub press: bool,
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
    /// Height of everything, measured by the previous frame.
    full: f32,
}

/// Shared by the settings and the music library.
pub struct Ui<'a> {
    pub p: &'a mut Painter,
    pub k: f32,
    pub pal: Palette,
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
    pub fn glass(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, tint: f32) {
        let k = self.k;
        if self.p.in_view(y * k, (y + h) * k) {
            self.p.pane(rect(x * k, y * k, w * k, h * k), r * k, RAISED, tint, self.a);
        }
    }
    pub fn bead(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let k = self.k;
        if self.p.in_view(y * k, (y + h) * k) {
            self.p.bead(rect(x * k, y * k, w * k, h * k), self.a);
        }
    }
    /// The glass knob of a slider around `x`, `y`; `grown` (0..1) while pointed at or held.
    pub fn knob(&mut self, x: f32, y: f32, grown: f32, c: Rgb) {
        let (w, h) = (20.0 + 6.0 * grown, 13.0 + 4.0 * grown);
        self.fill(x - w / 2.0, y - h / 2.0, w, h, h / 2.0, RAISED.mix(c, 0.35));
        // The filled part of the bar, seen through the glass.
        self.fill(x - w / 2.0 + 3.0, y - 2.5, w / 2.0, 5.0, 2.5, c);
        self.bead(x - w / 2.0, y - h / 2.0, w, h);
    }
    /// The marker of a row of choices: a light pill that lifts into a drop of glass and stretches on
    /// its way to another one. Returns how much of it lies under each of `places` (left, width).
    pub fn drop(&mut self, id: &str, places: &[(f32, f32)], on: usize, y: f32, h: f32) -> Vec<f32> {
        let (left, wide) = places[on];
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
        let solid = 1.0 - 0.88 * lift.min(1.0);
        self.faded(solid, |ui| ui.fill(l, top, r - l, tall, tall / 2.0, TEXT));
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
        self.text(label, x, y + 7.0, 13.5, 400, Align::Left, TEXT);
        let tx = x + w - 36.0;
        self.fill(tx, y + 6.0, 36.0, 20.0, 10.0, LINE.mix(Rgb::WHITE, hover * 0.08).mix(self.pal.accent, lit));
        let left = tx + 3.0 + u * 16.0 - wide * lit;
        self.fill(left, y + 9.0, 14.0 + wide, 14.0, 7.0, MUTED.mix(self.pal.accent.mix(Rgb::WHITE, 0.45), lit));
        self.bead(left, y + 9.0, 14.0 + wide, 14.0);
        hit
    }
    #[allow(clippy::too_many_arguments)]
    pub fn slider(&mut self, x: f32, y: f32, w: f32, label: &'static str, shown: &str, v: &mut f32, lo: f32, hi: f32) -> bool {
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
        self.text(label, x, y, 13.0, 400, Align::Left, TEXT);
        self.text(shown, x + w, y, 13.0, 400, Align::Right, MUTED);
        let u = ((*v - lo) / (hi - lo)).clamp(0.0, 1.0);
        self.fill(x, y + 26.0, w, 4.0, 2.0, LINE);
        self.fill(x, y + 26.0, (w * u).max(4.0), 4.0, 2.0, self.pal.lyric);
        let near = held || (self.drag.is_none() && self.over(x - 6.0, y + 16.0, w + 12.0, 24.0));
        let size = if held { 1.0 } else if near { 0.5 } else { 0.0 };
        let grown = self.mo.to(key(("knob", label)), size, Feel::Snappy);
        self.knob(x + w * u, y + 28.0, grown, self.pal.lyric);
        changed
    }
    pub fn button(&mut self, x: f32, y: f32, w: f32, label: &str, primary: bool) -> bool {
        let id = key(("button", label));
        let over = self.over(x, y, w, 34.0);
        let hover = self.hover(id, over);
        let s = self.press(id, over, 0.05);
        let (bg, fg) = if primary {
            (self.pal.lyric.mix(Rgb::WHITE, hover * 0.25), INK)
        } else {
            (LINE, TEXT)
        };
        self.grow(x, y, w, 34.0, s);
        if primary {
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
        self.text(s, X, y, 13.0, 600, Align::Left, TEXT);
    }
    /// Keycaps, ending at `right`.
    fn keys(&mut self, keys: &str, mut right: f32, y: f32) {
        for name in keys.split('+').rev() {
            let w = (self.p.text_width(name, UI, 11.0 * self.k, 600) / self.k + 12.0).max(22.0);
            right -= w;
            self.fill(right, y, w, 20.0, 5.0, RAISED);
            self.stroke(right, y, w, 20.0, 5.0, 1.0, LINE);
            self.text(name, right + w / 2.0, y + 2.5, 11.0, 600, Align::Center, MUTED);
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
        p.fill(rect(0.0, 0.0, W * k, h * k), 0.0, BG, 1.0);
        let scrolling = self.drag == Some("scroll");
        self.motion.begin();
        let scroll = self.motion.to(key("scroll"), self.scroll, Feel::Glide);
        lamp(p, &mut self.motion, &mut self.lamp, &self.input, W, h, k);
        let mut ui = Ui { p, k, pal, input: &self.input, drag: &mut self.drag, mo: &mut self.motion, a: 1.0 };
        let mut changed = false;
        let (x, w) = (X, 332.0);
        let mut y = 20.0 - scroll;

        // ---- a new version ----
        let news = match &info.update {
            update::State::Available(r) => Some(format!("NightRust {} is ready", r.version)),
            update::State::Downloading(k) => Some(format!("Downloading the update… {:.0}%", k * 100.0)),
            update::State::Installing => Some("Installing, NightRust will reopen…".into()),
            _ => None,
        };
        if let Some(news) = news {
            ui.text(&news, x, y + 8.0, 13.5, 600, Align::Left, pal.lyric);
            if matches!(info.update, update::State::Available(_)) && ui.button(x + w - 96.0, y, 96.0, "Update", true) {
                out.push(Action::InstallUpdate);
            }
            y += 48.0;
        }

        // ---- music service ----
        ui.heading("Music player", y);
        y += 24.0;
        ui.glass(x, y, w, 36.0, 18.0, 0.5);
        let chosen = SERVICES.iter().position(|s| s.1 == cfg.service).unwrap_or(0);
        let each = (w - 4.0) / SERVICES.len() as f32;
        let places: Vec<_> = (0..SERVICES.len()).map(|n| (x + 2.0 + n as f32 * each, each)).collect();
        // Scrolling moves the row up and down only, so the drop follows sideways changes alone.
        let under = ui.drop("service", &places, chosen, y + 2.0, 32.0);
        for (n, (name, service)) in SERVICES.into_iter().enumerate() {
            let fx = x + 2.0 + n as f32 * each;
            let over = ui.over(fx, y, each, 36.0);
            let lit = ui.hover(key(("service", n)), over || n == chosen);
            ui.text(name, fx + each / 2.0, y + 9.0, 13.5, 600, Align::Center, MUTED.mix(TEXT, lit).mix(INK, under[n]));
            if ui.clicked(fx, y, each, 36.0) && n != chosen {
                cfg.service = service;
                changed = true;
                out.push(Action::Service);
            }
        }
        y += 56.0;

        // ---- now playing ----
        let playing = !info.title.is_empty();
        let new = ease_out(ui.mo.age(key(("now", info.title, info.artist))) / 0.28);
        let sy = y + 6.0 * (1.0 - new);
        ui.faded(new, |ui| {
            ui.short(if playing { info.title } else { "Nothing playing" }, x, sy, w, 17.0, 600, TEXT);
            ui.short(if playing { info.artist } else { "Previews use built-in lines" }, x, sy + 24.0, w, 13.0, 400, MUTED);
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
        ui.faded(new, |ui| ui.short(status, x, y + 44.0, w, 12.5, 400, if playing { pal.lyric } else { MUTED }));
        y += 76.0;
        if ui.button(x, y, 162.0, "Night screen", true) {
            out.push(Action::Night);
        }
        if ui.button(x + 170.0, y, 162.0, "Full-screen player", false) {
            out.push(Action::Player);
        }
        y += 58.0;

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
            ui.fill(x, y, cw, ch, 10.0, CARD);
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
                &[(0.0, CARD, 0.0), (1.0, CARD, 1.0)],
            );
            ui.text(style.name(), x + 12.0, y + ch - 24.0, 12.0, 600, Align::Left, MUTED.mix(TEXT, lit.max(hover)));
            ui.stroke(x, y, cw, ch, 10.0, 1.0 + lit, LINE.mix(MUTED, hover).mix(pal.lyric, lit));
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
            ("Glow follows loudness", &mut cfg.pulse),
            ("Icons in lyrics", &mut cfg.icons),
            ("Keep display awake while playing", &mut cfg.keep_awake),
            ("Follow music outside NightRust", &mut cfg.follow_others),
        ] {
            changed |= ui.toggle(x, y, w, label, v);
            y += TOGGLE;
        }
        if cfg.service == Service::Spotify {
            if ui.toggle(x, y, w, "NightRust interface for Spotify (beta)", &mut cfg.spotify_built_in) {
                out.push(Action::Service);
                changed = true;
            }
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
            ui.faded(lit.clamp(0.0, 1.0), |ui| ui.stroke(sx - out, y - out, 44.0 + out * 2.0, 26.0 + out * 2.0, 6.0 + out, 1.5, TEXT));
            if ui.clicked(sx, y, 44.0, 26.0) {
                [&mut cfg.lyric_color, &mut cfg.accent_color, &mut cfg.glow_a, &mut cfg.glow_b]
                    .into_iter()
                    .zip(c)
                    .for_each(|(to, from)| *to = from.to_string());
                cfg.match_album = false;
                changed = true;
            }
            if ui.over(sx, y, 44.0, 26.0) {
                ui.text(name, x + w, y - 28.0, 12.5, 400, Align::Right, MUTED);
            }
        }
        y += 36.0;
        changed |= ui.toggle(x, y, w, "Match the album cover", &mut cfg.match_album);
        y += TOGGLE + 16.0;

        ui.heading("Font", y);
        y += 24.0;
        for (n, (name, family)) in FONTS.iter().enumerate() {
            let (fx, fy) = (x + (n % 3) as f32 * 112.0, y + (n / 3) as f32 * 36.0);
            let on = cfg.font == *family;
            let id = key(("font", n));
            let over = ui.over(fx, fy, 108.0, 32.0);
            let hover = ui.hover(id, over);
            let lit = ui.mo.to(key((id, "on")), on as u8 as f32, Feel::Fade);
            let s = ui.press(id, over, 0.05);
            ui.grow(fx, fy, 108.0, 32.0, s);
            ui.fill(fx, fy, 108.0, 32.0, 8.0, BG.mix(LINE, lit.max(hover * 0.6)));
            ui.stroke(fx, fy, 108.0, 32.0, 8.0, 1.0, LINE.mix(pal.lyric, lit));
            ui.p.text(name, family, (fx + 54.0) * k, (fy + 7.5) * k, 12.5 * k, 600, Align::Center, MUTED.mix(TEXT, lit), 1.0);
            ui.p.reset();
            if ui.clicked(fx, fy, 108.0, 32.0) {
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
            ui.text(&label, x, y, 12.5, 400, Align::Left, MUTED);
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
            ui.text(what, x, line + 1.5, 12.5, 400, Align::Left, MUTED);
            ui.keys(keys, x + w, line);
        }
        y += 4.0 * 28.0 + 12.0;

        // ---- version ----
        changed |= ui.toggle(x, y, w, "Look for updates every day", &mut cfg.check_updates);
        y += 40.0;
        let state = match &info.update {
            update::State::Checking => "Checking…",
            update::State::Current => "Up to date",
            update::State::Failed(why) => why,
            _ => "",
        };
        ui.text(&format!("Version {}", update::VERSION), x, y, 12.5, 400, Align::Left, TEXT);
        ui.text(state, x, y + 18.0, 12.0, 400, Align::Left, MUTED);
        if ui.button(x + w - 96.0, y, 96.0, "Check now", false) {
            out.push(Action::CheckUpdate);
        }
        y += 52.0;
        if hidden > 0.0 {
            let top = scroll / hidden * (h - bar);
            let near = scrolling || ui.over(W - 14.0, 0.0, 14.0, h);
            let lit = ui.hover(key("scrollbar"), near);
            ui.fill(W - 9.0, top + 3.0, 5.0, bar - 6.0, 2.5, LINE.mix(MUTED, lit));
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
    fn idle_time_can_be_changed() {
        let mut p = crate::painter::Painter::new().unwrap();
        let target = p.offscreen(W as u32, 1600).unwrap();
        let song = Song::demo();
        let mut press = |x: f32, y: f32, auto_player: bool| {
            let info =
                Info { title: "", artist: "", status: Status::Idle, song: &song, t: 6.0, displays: 1, autostart: false, update: update::State::Unknown };
            let mut cfg = Config { auto_player, ..Config::default() };
            let mut ui = Panel::default();
            (ui.input.x, ui.input.y, ui.input.press, ui.input.down) = (x, y, true, true);
            p.begin(&target);
            let pal = cfg.palette();
            let out = ui.draw(&mut p, 1.0, 1600.0, &mut cfg, pal, &info);
            p.end().unwrap();
            (cfg.idle_minutes, out.iter().any(|a| matches!(a, Action::Changed)))
        };
        // Find the slider, then press both of its ends.
        let y = (600..1100).step_by(10).map(|y| y as f32).find(|&y| press(352.0, y, true).0 != 5).unwrap();
        assert_eq!(press(352.0, y, true), (60, true));
        assert_eq!(press(20.0, y, true), (1, true));
        assert_eq!(press(352.0, y, false).0, 5);
    }
}
