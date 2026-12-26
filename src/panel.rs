//! The settings window: live style previews on the left, controls on the right.
//! Immediate mode: every frame draws all controls and reports what was changed.
use crate::config::{Config, FONTS, PRESETS, SOURCES, Palette, Rgb, Style};
use crate::lyrics::{Song, Status};
use crate::painter::{Align, Painter, rect};
use crate::styles::{self, View};

pub const W: f32 = 960.0;
pub const H: f32 = 690.0;
const UI: &str = "Segoe UI Variable Text";
const BG: Rgb = Rgb(0.047, 0.043, 0.043);
const CARD: Rgb = Rgb(0.0, 0.0, 0.0);
const LINE: Rgb = Rgb(0.17, 0.16, 0.155);
const TEXT: Rgb = Rgb(0.90, 0.88, 0.85);
const MUTED: Rgb = Rgb(0.60, 0.575, 0.545);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Night,
    Player,
    Music,
    NextDisplay,
    /// Something in the config changed; `done` once the mouse is released.
    Changed,
    Autostart(bool),
}

#[derive(Default)]
pub struct Input {
    pub x: f32,
    pub y: f32,
    pub down: bool,
    /// Pressed since the last frame.
    pub press: bool,
}

pub struct Info<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub status: Status,
    pub song: &'a Song,
    pub t: f32,
    pub displays: usize,
    pub autostart: bool,
}

#[derive(Default)]
pub struct Panel {
    pub input: Input,
    drag: Option<&'static str>,
}

struct Ui<'a> {
    p: &'a mut Painter,
    k: f32,
    pal: Palette,
    input: &'a Input,
    drag: &'a mut Option<&'static str>,
}

impl Ui<'_> {
    fn over(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let i = self.input;
        i.x >= x && i.x < x + w && i.y >= y && i.y < y + h
    }
    fn clicked(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        self.input.press && self.over(x, y, w, h)
    }
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, s: &str, x: f32, y: f32, size: f32, weight: i32, align: Align, c: Rgb) {
        let k = self.k;
        self.p.text(s, UI, x * k, y * k, size * k, weight, align, c, 1.0);
    }
    fn fill(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb) {
        let k = self.k;
        self.p.fill(rect(x * k, y * k, w * k, h * k), r * k, c, 1.0);
    }
    fn stroke(&self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Rgb) {
        let k = self.k;
        self.p.stroke(rect(x * k, y * k, w * k, h * k), r * k, width * k, c, 1.0);
    }
    fn toggle(&mut self, x: f32, y: f32, w: f32, label: &str, on: &mut bool) -> bool {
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
    fn slider(&mut self, x: f32, y: f32, w: f32, label: &'static str, shown: &str, v: &mut f32, lo: f32, hi: f32) -> bool {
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
    fn button(&mut self, x: f32, y: f32, w: f32, label: &str, primary: bool) -> bool {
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
    /// `k` is device pixels per logical pixel.
    pub fn draw(&mut self, p: &mut Painter, k: f32, cfg: &mut Config, pal: Palette, info: &Info) -> Vec<Action> {
        let mut out = Vec::new();
        if !self.input.down {
            self.drag = None;
        }
        p.fill(rect(0.0, 0.0, W * k, H * k), 0.0, BG, 1.0);
        let mut ui = Ui { p, k, pal, input: &self.input, drag: &mut self.drag };
        let mut changed = false;

        // ---- styles ----
        let (cw, ch, gap) = (288.0, 142.0, 12.0);
        for (n, style) in Style::ALL.into_iter().enumerate() {
            let (x, y) = (20.0 + (n % 2) as f32 * (cw + gap), 20.0 + (n / 2) as f32 * (ch + gap + 1.0));
            let on = cfg.style == style;
            ui.fill(x, y, cw, ch, 8.0, CARD);
            ui.p.clip(rect(x * k, y * k, cw * k, ch * k));
            let view = View {
                cx: (x + cw / 2.0) * k,
                cy: (y + ch / 2.0 - 10.0) * k,
                w: cw * k,
                h: ch * k,
                size: 25.0 * k,
                alpha: 1.0,
                icons: cfg.icons,
                shadow: false,
            };
            styles::draw(style, ui.p, info.song, info.t, view, pal);
            ui.p.unclip();
            ui.p.fill_gradient(
                rect((x + 2.0) * k, (y + ch - 42.0) * k, (cw - 4.0) * k, 38.0 * k),
                (0.0, (y + ch - 42.0) * k),
                (0.0, (y + ch - 20.0) * k),
                &[(0.0, CARD, 0.0), (1.0, CARD, 1.0)],
            );
            ui.text(style.name(), x + 12.0, y + ch - 25.0, 12.5, 600, Align::Left, if on { TEXT } else { MUTED });
            let edge = if on { pal.lyric } else if ui.over(x, y, cw, ch) { MUTED } else { LINE };
            ui.stroke(x, y, cw, ch, 8.0, if on { 2.0 } else { 1.0 }, edge);
            if ui.clicked(x, y, cw, ch) {
                cfg.style = style;
                changed = true;
            }
        }

        // ---- now playing, in the last cell ----
        let (x, y) = (20.0 + cw + gap + 12.0, 20.0 + 3.0 * (ch + gap + 1.0));
        let playing = !info.title.is_empty();
        let clip = rect(x * k, y * k, (cw - 24.0) * k, ch * k);
        ui.p.clip(clip);
        ui.text(if playing { info.title } else { "Nothing playing" }, x, y + 8.0, 17.0, 600, Align::Left, TEXT);
        ui.text(
            if playing { info.artist } else { "Previews use built-in lines" },
            x, y + 32.0, 13.0, 400, Align::Left, MUTED,
        );
        let status = match info.status {
            Status::Idle => "Play a song in Spotify or YouTube Music",
            Status::Searching => "Looking for lyrics…",
            Status::Found { loose: true, .. } => "Lyrics from another version, may drift",
            Status::Found { word_sync: true, .. } => "Lyrics found, timed word by word",
            Status::Found { word_sync: false, .. } => "Lyrics found, word timing estimated",
            Status::Missing => "No synced lyrics for this one",
            Status::Offline => "Can't reach LRCLIB, retrying",
        };
        ui.text(status, x, y + 58.0, 12.5, 400, Align::Left, if playing { pal.lyric } else { MUTED });
        ui.text("Ctrl+Alt+L  lyrics     Ctrl+Alt+N  night", x, y + 92.0, 12.0, 400, Align::Left, MUTED);
        ui.text("Ctrl+Alt+P  player    Ctrl+Alt+S  next style", x, y + 110.0, 12.0, 400, Align::Left, MUTED);
        ui.p.unclip();

        // ---- controls ----
        let (x, w) = (640.0, 296.0);
        let mut y = 20.0;
        if ui.button(x, y, 96.0, "Night screen", true) {
            out.push(Action::Night);
        }
        if ui.button(x + 104.0, y, 84.0, "Player", false) {
            out.push(Action::Player);
        }
        if ui.button(x + 196.0, y, 100.0, "Music app", false) {
            out.push(Action::Music);
        }
        y += 48.0;
        for (label, v) in [
            ("Lyrics on desktop", &mut cfg.show_lyrics),
            ("Edge glow", &mut cfg.show_glow),
            ("Glow follows loudness", &mut cfg.pulse),
            ("Icons in lyrics", &mut cfg.icons),
            ("Keep display awake while playing", &mut cfg.keep_awake),
        ] {
            changed |= ui.toggle(x, y, w, label, v);
            y += 27.0;
        }
        let idle = format!("Night screen after {} min idle", cfg.idle_minutes);
        changed |= ui.toggle(x, y, w, &idle, &mut cfg.auto_night);
        y += 27.0;
        let mut auto = info.autostart;
        if ui.toggle(x, y, w, "Start with Windows", &mut auto) {
            out.push(Action::Autostart(auto));
        }
        y += 38.0;

        // Two columns of sliders.
        let half = 138.0;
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
            let sx = x + n as f32 * 50.0;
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
            let (fx, fy) = (x + (n % 3) as f32 * 100.0, y + (n / 3) as f32 * 32.0);
            let on = cfg.font == *family;
            ui.fill(fx, fy, 96.0, 27.0, 6.0, if on || ui.over(fx, fy, 96.0, 27.0) { LINE } else { BG });
            ui.stroke(fx, fy, 96.0, 27.0, 6.0, 1.0, if on { pal.lyric } else { LINE });
            ui.p.text(name, family, (fx + 48.0) * k, (fy + 5.0) * k, 12.5 * k, 600, Align::Center, if on { TEXT } else { MUTED }, 1.0);
            if ui.clicked(fx, fy, 96.0, 27.0) {
                cfg.font = family.to_string();
                changed = true;
            }
        }
        y += 70.0;

        ui.text("Listen to", x, y, 13.0, 400, Align::Left, TEXT);
        y += 22.0;
        for (n, (name, source)) in SOURCES.iter().enumerate() {
            let fx = x + n as f32 * 100.0;
            let on = cfg.source == *source;
            ui.fill(fx, y, 96.0, 27.0, 6.0, if on || ui.over(fx, y, 96.0, 27.0) { LINE } else { BG });
            ui.stroke(fx, y, 96.0, 27.0, 6.0, 1.0, if on { pal.lyric } else { LINE });
            ui.text(name, fx + 48.0, y + 5.0, 12.5, 600, Align::Center, if on { TEXT } else { MUTED });
            if ui.clicked(fx, y, 96.0, 27.0) {
                cfg.source = *source;
                changed = true;
            }
        }
        if info.displays > 1 {
            let label = format!("Display {} of {}, click to switch", cfg.display.min(info.displays - 1) + 1, info.displays);
            if ui.clicked(x, H - 26.0, w, 20.0) {
                out.push(Action::NextDisplay);
            }
            ui.text(&label, x, H - 26.0, 12.5, 400, Align::Left, MUTED);
        }
        if changed {
            out.push(Action::Changed);
        }
        out
    }
}
