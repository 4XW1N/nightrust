//! The settings column on the right of the window: music service, live style previews and controls.
//! It scrolls when the window is too short to show it all.
//! Immediate mode: every frame draws all controls and reports what was changed.
use crate::config::{Config, FONTS, PRESETS, Palette, Rgb, SERVICES, Style};
use crate::lyrics::{Song, Status};
use crate::painter::{Align, Painter, rect};
use crate::styles::{self, View};
use crate::update;

pub const W: f32 = 372.0;
pub const UI: &str = "Segoe UI Variable Text";
pub const BG: Rgb = Rgb(0.047, 0.043, 0.043);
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
    drag: Option<&'static str>,
    scroll: f32,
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
        self.p.text(s, UI, x * k, y * k, size * k, weight, align, c, 1.0);
    }
    pub fn fill(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb) {
        let k = self.k;
        self.p.fill(rect(x * k, y * k, w * k, h * k), r * k, c, 1.0);
    }
    pub fn stroke(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Rgb) {
        let k = self.k;
        self.p.stroke(rect(x * k, y * k, w * k, h * k), r * k, width * k, c, 1.0);
    }
    pub fn toggle(&mut self, x: f32, y: f32, w: f32, label: &str, on: &mut bool) -> bool {
        let hit = self.clicked(x, y, w, 26.0);
        if hit {
            *on = !*on;
        }
        self.text(label, x, y + 4.0, 13.5, 400, Align::Left, TEXT);
        let tx = x + w - 34.0;
        self.fill(tx, y + 4.0, 34.0, 18.0, 9.0, if *on { self.pal.accent } else { LINE });
        let knob = if *on { tx + 25.0 } else { tx + 9.0 };
        let k = self.k;
        self.p.circle(knob * k, (y + 13.0) * k, 6.5 * k, if *on { Rgb::WHITE } else { MUTED }, 1.0);
        hit
    }
    #[allow(clippy::too_many_arguments)]
    pub fn slider(&mut self, x: f32, y: f32, w: f32, label: &'static str, shown: &str, v: &mut f32, lo: f32, hi: f32) -> bool {
        if self.clicked(x - 6.0, y + 16.0, w + 12.0, 22.0) {
            *self.drag = Some(label);
        }
        let mut changed = false;
        if *self.drag == Some(label) {
            let to = lo + ((self.input.x - x) / w).clamp(0.0, 1.0) * (hi - lo);
            changed = to != *v;
            *v = to;
        }
        self.text(label, x, y, 13.0, 400, Align::Left, TEXT);
        self.text(shown, x + w, y, 13.0, 400, Align::Right, MUTED);
        let u = ((*v - lo) / (hi - lo)).clamp(0.0, 1.0);
        self.fill(x, y + 25.5, w, 3.0, 1.5, LINE);
        self.fill(x, y + 25.5, (w * u).max(3.0), 3.0, 1.5, self.pal.lyric);
        let k = self.k;
        let r = if *self.drag == Some(label) { 7.5 } else { 6.5 };
        self.p.circle((x + w * u) * k, (y + 27.0) * k, r * k, TEXT, 1.0);
        changed
    }
    pub fn button(&mut self, x: f32, y: f32, w: f32, label: &str, primary: bool) -> bool {
        let hover = self.over(x, y, w, 34.0);
        let (bg, fg) = if primary {
            (self.pal.lyric.mix(Rgb::WHITE, if hover { 0.25 } else { 0.0 }), Rgb(0.08, 0.05, 0.05))
        } else {
            (LINE.mix(Rgb::WHITE, if hover { 0.08 } else { 0.0 }), TEXT)
        };
        self.fill(x, y, w, 34.0, 7.0, bg);
        self.text(label, x + w / 2.0, y + 8.0, 13.5, 600, Align::Center, fg);
        self.clicked(x, y, w, 34.0)
    }
}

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
        let mut ui = Ui { p, k, pal, input: &self.input, drag: &mut self.drag };
        let mut changed = false;
        let (x, w) = (20.0, 332.0);
        let mut y = 18.0 - self.scroll;

        // ---- a new version ----
        let news = match &info.update {
            update::State::Available(r) => Some(format!("nightrust {} is ready", r.version)),
            update::State::Downloading(k) => Some(format!("Downloading the update… {:.0}%", k * 100.0)),
            update::State::Installing => Some("Installing, nightrust will reopen…".into()),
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
        ui.text("Music player", x, y, 13.0, 400, Align::Left, TEXT);
        y += 24.0;
        for (n, (name, service)) in SERVICES.into_iter().enumerate() {
            let fx = x + n as f32 * 170.0;
            let on = cfg.service == service;
            ui.fill(fx, y, 162.0, 34.0, 7.0, if on || ui.over(fx, y, 162.0, 34.0) { LINE } else { BG });
            ui.stroke(fx, y, 162.0, 34.0, 7.0, if on { 1.5 } else { 1.0 }, if on { pal.lyric } else { LINE });
            ui.text(name, fx + 81.0, y + 8.0, 13.5, 600, Align::Center, if on { TEXT } else { MUTED });
            if ui.clicked(fx, y, 162.0, 34.0) && !on {
                cfg.service = service;
                changed = true;
                out.push(Action::Service);
            }
        }
        y += 48.0;

        // ---- now playing ----
        let playing = !info.title.is_empty();
        ui.p.clip(rect(x * k, y * k, w * k, 62.0 * k));
        ui.text(if playing { info.title } else { "Nothing playing" }, x, y, 16.0, 600, Align::Left, TEXT);
        ui.text(
            if playing { info.artist } else { "Previews use built-in lines" },
            x, y + 22.0, 13.0, 400, Align::Left, MUTED,
        );
        let status = match info.status {
            Status::Idle => "Play a song on the left to see its lyrics",
            Status::Searching => "Looking for lyrics…",
            Status::Found { loose: true, .. } => "Lyrics from another version, may drift",
            Status::Found { word_sync: true, .. } => "Lyrics found, timed word by word",
            Status::Found { word_sync: false, .. } => "Lyrics found, word timing estimated",
            Status::Missing => "No synced lyrics for this one",
            Status::Offline => "Can't reach LRCLIB, retrying",
        };
        ui.text(status, x, y + 42.0, 12.5, 400, Align::Left, if playing { pal.lyric } else { MUTED });
        ui.p.unclip();
        y += 74.0;
        if ui.button(x, y, 162.0, "Night screen", true) {
            out.push(Action::Night);
        }
        if ui.button(x + 170.0, y, 162.0, "Full-screen player", false) {
            out.push(Action::Player);
        }
        y += 52.0;

        // ---- styles ----
        ui.text("Lyrics style", x, y, 13.0, 400, Align::Left, TEXT);
        y += 24.0;
        let (cw, ch, gap) = (162.0, 92.0, 8.0);
        for (n, style) in Style::ALL.into_iter().enumerate() {
            let (x, y) = (x + (n % 2) as f32 * (cw + gap), y + (n / 2) as f32 * (ch + gap));
            if y > h || y + ch < 0.0 {
                continue;
            }
            let on = cfg.style == style;
            ui.fill(x, y, cw, ch, 8.0, CARD);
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
            ui.text(style.name(), x + 10.0, y + ch - 22.0, 12.0, 600, Align::Left, if on { TEXT } else { MUTED });
            let edge = if on { pal.lyric } else if ui.over(x, y, cw, ch) { MUTED } else { LINE };
            ui.stroke(x, y, cw, ch, 8.0, if on { 2.0 } else { 1.0 }, edge);
            if ui.clicked(x, y, cw, ch) {
                cfg.style = style;
                changed = true;
            }
        }
        y += Style::ALL.len().div_ceil(2) as f32 * (ch + gap) + 10.0;

        // ---- controls ----
        for (label, v) in [
            ("Lyrics on desktop", &mut cfg.show_lyrics),
            ("Edge glow", &mut cfg.show_glow),
            ("Glow follows loudness", &mut cfg.pulse),
            ("Icons in lyrics", &mut cfg.icons),
            ("Keep display awake while playing", &mut cfg.keep_awake),
            ("Follow music outside nightrust", &mut cfg.follow_others),
        ] {
            changed |= ui.toggle(x, y, w, label, v);
            y += 27.0;
        }
        if ui.toggle(x, y, w, "Block ads in the player", &mut cfg.block_ads) {
            out.push(Action::BlockAds);
            changed = true;
        }
        y += 27.0;
        changed |= ui.toggle(x, y, w, "Full-screen player when idle", &mut cfg.auto_player);
        y += 31.0;
        if cfg.auto_player {
            let shown = format!("{} min", cfg.idle_minutes);
            let mut minutes = cfg.idle_minutes as f32;
            ui.slider(x, y, w, "Idle time before it opens", &shown, &mut minutes, 1.0, 60.0);
            let minutes = minutes.round() as u32;
            changed |= minutes != cfg.idle_minutes;
            cfg.idle_minutes = minutes;
            y += 46.0;
        }
        let mut auto = info.autostart;
        if ui.toggle(x, y, w, "Start with Windows", &mut auto) {
            out.push(Action::Autostart(auto));
        }
        y += 38.0;

        // Two columns of sliders.
        let half = 154.0;
        let right = x + w - half;
        let pct = |v: f32| format!("{:.0}%", v * 100.0);
        let s = pct(cfg.size);
        changed |= ui.slider(x, y, half, "Text size", &s, &mut cfg.size, 0.5, 1.8);
        let s = pct(1.0 - cfg.position);
        changed |= ui.slider(right, y, half, "Height", &s, &mut cfg.position, 0.9, 0.1);
        y += 46.0;
        let s = pct(cfg.thickness);
        changed |= ui.slider(x, y, half, "Edge thickness", &s, &mut cfg.thickness, 0.0, 1.0);
        let s = pct(cfg.glow);
        changed |= ui.slider(right, y, half, "Glow spread", &s, &mut cfg.glow, 0.0, 1.0);
        y += 46.0;
        let s = format!("{:+.1} s", cfg.offset);
        if ui.slider(x, y, w, "Lyrics timing", &s, &mut cfg.offset, -2.0, 2.0) {
            cfg.offset = (cfg.offset * 10.0).round() / 10.0;
            changed = true;
        }
        y += 48.0;

        ui.text("Colour", x, y, 13.0, 400, Align::Left, TEXT);
        y += 22.0;
        for (n, (name, c)) in PRESETS.iter().enumerate() {
            let sx = x + n as f32 * 57.0;
            let get = |i: usize| Rgb::hex(c[i]).unwrap();
            let on = !cfg.match_album && cfg.lyric_color == c[0] && cfg.glow_a == c[2];
            ui.fill(sx, y, 23.0, 26.0, 6.0, get(0));
            ui.fill(sx + 17.0, y, 27.0, 26.0, 6.0, get(1));
            ui.fill(sx + 12.0, y, 10.0, 26.0, 0.0, get(0));
            if on {
                ui.stroke(sx - 3.0, y - 3.0, 50.0, 32.0, 8.0, 1.5, TEXT);
            }
            if ui.clicked(sx, y, 44.0, 26.0) {
                [&mut cfg.lyric_color, &mut cfg.accent_color, &mut cfg.glow_a, &mut cfg.glow_b]
                    .into_iter()
                    .zip(c)
                    .for_each(|(to, from)| *to = from.to_string());
                cfg.match_album = false;
                changed = true;
            }
            if ui.over(sx, y, 44.0, 26.0) {
                ui.text(name, x + w, y - 22.0, 12.5, 400, Align::Right, MUTED);
            }
        }
        y += 36.0;
        changed |= ui.toggle(x, y, w, "Match the album cover", &mut cfg.match_album);
        y += 36.0;

        ui.text("Font", x, y, 13.0, 400, Align::Left, TEXT);
        y += 22.0;
        for (n, (name, family)) in FONTS.iter().enumerate() {
            let (fx, fy) = (x + (n % 3) as f32 * 112.0, y + (n / 3) as f32 * 32.0);
            let on = cfg.font == *family;
            ui.fill(fx, fy, 108.0, 27.0, 6.0, if on || ui.over(fx, fy, 108.0, 27.0) { LINE } else { BG });
            ui.stroke(fx, fy, 108.0, 27.0, 6.0, 1.0, if on { pal.lyric } else { LINE });
            ui.p.text(name, family, (fx + 54.0) * k, (fy + 5.0) * k, 12.5 * k, 600, Align::Center, if on { TEXT } else { MUTED }, 1.0);
            if ui.clicked(fx, fy, 108.0, 27.0) {
                cfg.font = family.to_string();
                changed = true;
            }
        }
        y += 70.0;

        if info.displays > 1 {
            let label = format!("Display {} of {}, click to switch", cfg.display.min(info.displays - 1) + 1, info.displays);
            if ui.clicked(x, y, w, 20.0) {
                out.push(Action::NextDisplay);
            }
            ui.text(&label, x, y, 12.5, 400, Align::Left, MUTED);
            y += 28.0;
        }
        for (n, (keys, what)) in [
            ("Ctrl+Alt+L", "Lyrics on desktop"),
            ("Ctrl+Alt+N", "Night screen"),
            ("Ctrl+Alt+P", "Full-screen player"),
            ("Ctrl+Alt+S", "Next style"),
        ].into_iter().enumerate() {
            let line = y + n as f32 * 19.0;
            ui.text(what, x, line, 12.0, 400, Align::Left, MUTED);
            ui.text(keys, x + w, line, 12.0, 400, Align::Right, MUTED);
        }
        y += 4.0 * 19.0 + 14.0;

        // ---- version ----
        changed |= ui.toggle(x, y, w, "Look for updates every day", &mut cfg.check_updates);
        y += 34.0;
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
            let top = self.scroll / hidden * (h - bar);
            let near = scrolling || ui.over(W - 14.0, 0.0, 14.0, h);
            ui.fill(W - 9.0, top + 3.0, 5.0, bar - 6.0, 2.5, if near { MUTED } else { LINE });
        }
        self.full = y + self.scroll;
        if changed {
            out.push(Action::Changed);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Service;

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
