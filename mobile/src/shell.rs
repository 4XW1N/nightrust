//! The start screen: two halves, one for each music service. The one that is touched grows over the
//! whole screen and gets a header and a settings bar.
use super::material::Aim;
use super::sheet::Sheet;
use super::{Access, Player, Tap, UI};
use crate::config::{Rgb, Service};
use crate::drop::Spring;
use crate::look::MOON;
use crate::music::Kind;
use crate::painter::{Align, Icon, LINE_H, Rect, rect};
use crate::reveal::{self, HANDOVER, TIME as INTRO};
use crate::styles::smooth;
use std::time::Instant;

/// Seconds for a half to fill the screen and for its page to appear.
const GROW: f32 = 0.42;
const REVEAL: f32 = 0.25;
/// Upward or downward speed, in screen widths a second, that opens or closes the settings.
const FLICK: f32 = 0.5;
/// How much of the way a slow pull has to go for the same.
const PULLED: f32 = 0.2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    YouTubeMusic,
    Spotify,
}
impl Side {
    fn name(self) -> &'static str {
        if self == Side::Spotify { "Spotify" } else { "YouTube Music" }
    }
    fn hint(self) -> &'static str {
        if self == Side::Spotify { "Plays here or in the Spotify app" } else { "Plays right here" }
    }
    pub(super) fn of(s: Service) -> Side {
        if s == Service::Spotify { Side::Spotify } else { Side::YouTubeMusic }
    }
    pub(super) fn service(self) -> Service {
        if self == Side::Spotify { Service::Spotify } else { Service::YouTubeMusic }
    }
    /// Asks Android to open this service's hidden page.
    pub(super) fn start(self) -> Tap {
        if self == Side::Spotify { Tap::StartSpotify } else { Tap::OpenYouTubeMusic }
    }
    fn other(self) -> Side {
        if self == Side::Spotify { Side::YouTubeMusic } else { Side::Spotify }
    }
    fn icon(self) -> Icon {
        if self == Side::Spotify { Icon::Spotify } else { Icon::YouTubeMusic }
    }
}

pub struct Shell {
    /// The side that fills the screen, or is on its way there.
    pub side: Option<Side>,
    /// The side drawn on top, which stays so while it shrinks.
    top: Side,
    grow: f32,
    reveal: f32,
    /// How far the settings are open; springs a little past both ends.
    pub(super) drawer: Spring,
    /// A finger on the settings bar: where it was put, how far they were open, whether it moved.
    pull: Option<(f32, f32, bool)>,
    pub settings: bool,
    pub(super) sheet: Sheet,
    last: Instant,
    /// Seconds into the logo reveal, and whether this run of the app has had its one.
    intro: f32,
    introduced: bool,
    /// On Spotify's side: its own app is used instead of the library here.
    pub app: bool,
    /// Room Android's bars take at the top and bottom.
    pub edges: (f32, f32),
    /// Width of the settings when they always stand at the right, as on an iPad; 0 on a phone.
    pub column: f32,
    /// On iOS the app can neither update itself nor see what other apps play.
    pub ios: bool,
}
impl Shell {
    pub fn new() -> Shell {
        Shell { side: None, top: Side::YouTubeMusic, grow: 0.0, reveal: 0.0, drawer: Spring::default(), pull: None, settings: false, sheet: Sheet::new(), last: Instant::now(), intro: INTRO, introduced: false, app: false, edges: (0.0, 0.0), column: 0.0, ios: cfg!(target_os = "ios") }
    }
    /// Plays the logo reveal, the first time only: the app can be left and opened again while it runs.
    fn introduce(&mut self) {
        if !std::mem::replace(&mut self.introduced, true) && self.side.is_none() {
            (self.intro, self.last) = (0.0, Instant::now());
        }
    }
    /// How far a part of the opening is that begins at `from` and takes `time` seconds.
    fn part(&self, from: f32, time: f32) -> f32 {
        if self.intro >= INTRO { 1.0 } else { ((self.intro - from) / time).clamp(0.0, 1.0) }
    }
    pub fn open(&mut self, s: Side) {
        self.intro = INTRO;
        (self.side, self.top) = (Some(s), s);
    }
    /// Open without the movement, for coming back from the player.
    pub fn stay(&mut self, s: Side) {
        self.open(s);
        (self.grow, self.reveal) = (1.0, 1.0);
    }
    pub fn close(&mut self) {
        (self.side, self.settings, self.reveal, self.pull) = (None, false, 0.0, None);
    }
    pub(super) fn reveal(&self) -> f32 {
        self.reveal
    }
    pub(super) fn grown(&self) -> bool {
        self.grow >= 1.0
    }
    /// Whether anything still moves.
    fn step(&mut self, dt: f32) -> bool {
        let go = |x: &mut f32, to: f32, time: f32| {
            *x = if *x < to { (*x + dt / time).min(to) } else { (*x - dt / time).max(to) };
            *x != to
        };
        let open = self.side.is_some() as u8 as f32;
        let a = go(&mut self.grow, open, GROW);
        let b = go(&mut self.reveal, if a { 0.0 } else { open }, REVEAL);
        let held = self.pull.is_some_and(|p| p.2);
        let c = !held && self.drawer.step(self.settings as u8 as f32, 260.0, 26.0, 0.0005, dt);
        self.intro = (self.intro + dt).min(INTRO);
        a || b || c || self.intro < INTRO
    }
}

/// Where things go once a side is open.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) u: f32,
    pub(super) header: Rect,
    /// The settings bar when closed.
    pub(super) bar: Rect,
    pub(super) page: Rect,
    /// The settings start with a newer version.
    pub(super) news: bool,
    /// The sleep timer runs, and its length can be set.
    pub(super) timer: bool,
    pub(super) ios: bool,
    /// The settings that always stand beside the songs.
    pub(super) column: Option<Rect>,
}
fn room(w: f32, h: f32, edges: (f32, f32)) -> Room {
    let u = super::layout(w, h).u;
    let (top, low) = (edges.0 + u * 0.15, edges.1 + u * 0.13);
    Room { u, header: rect(0.0, 0.0, w, top), bar: rect(0.0, h - low, w, low), page: rect(0.0, top, w, h - low - top), news: false, timer: false, ios: false, column: None }
}
/// The songs keep the measures of a phone, and the settings stand beside them.
fn wide_room(w: f32, h: f32, edges: (f32, f32), column: f32) -> Room {
    let (u, left) = (column, w - column);
    let (top, low) = (edges.0 + u * 0.15, edges.1);
    Room {
        u,
        header: rect(0.0, 0.0, left, top),
        bar: rect(0.0, h - low, left, low),
        page: rect(0.0, top, left, h - low - top),
        news: false,
        timer: false,
        ios: false,
        column: Some(rect(left, 0.0, column, h)),
    }
}
impl Room {
    /// The part of the page below the tabs.
    fn below_tabs(mut self) -> Room {
        let top = self.u * 0.24;
        self.page = rect(0.0, self.page.y + top, self.page.w, self.page.h - top);
        self
    }
    /// Two buttons on Spotify's page, below `lines` of text, and where the text starts.
    fn page(&self, lines: f32) -> (f32, f32, Rect, Rect) {
        let k = self.u.min(self.page.h / 0.85);
        let line = k * 0.062;
        let all = lines * line + k * 0.45;
        let y = self.page.y + (self.page.h - all).max(0.0) / 2.0;
        let x = self.page.w / 2.0 - k * 0.36;
        let b = y + lines * line + k * 0.05;
        (y, line, rect(x, b, k * 0.72, k * 0.13), rect(x, b + k * 0.16, k * 0.72, k * 0.13))
    }
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}
fn blend(a: Rgb, b: Rgb, k: f32) -> Rgb {
    Rgb(mix(a.0, b.0, k), mix(a.1, b.1, k), mix(a.2, b.2, k))
}

/// Fast first, then gently to a stop.
fn glide(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}
/// Goes a little too far and comes back.
fn pop(x: f32) -> f32 {
    let y = x - 1.0;
    1.0 + 2.4 * y * y * y + 1.4 * y * y
}

impl Player {
    /// The app was launched. The switch for movement in the settings counts here too.
    pub fn introduce(&mut self) {
        if self.cfg.animations {
            self.shell.introduce();
        }
    }

    fn lines(&self) -> f32 {
        if self.access == Access::Denied { 4.0 } else { 2.0 }
    }

    pub(super) fn room(&self) -> Room {
        use crate::update::State::*;
        let news = matches!(*self.update.lock().unwrap(), Available(_) | Downloading(_) | Installing);
        let ((w, h), s) = (self.size, &self.shell);
        // Beside a second app there may be too little room for both.
        let r = if s.column > 0.0 && w >= s.column * 1.9 { wide_room(w, h, s.edges, s.column) } else { room(w, h, s.edges) };
        Room { news: news && !s.ios, timer: self.music.stop_time().is_some(), ios: s.ios, ..r }
    }

    /// A finger comes down. Returns whether it is on the settings bar, or on the top of the open sheet.
    pub(super) fn press_bar(&mut self, x: f32, y: f32) -> bool {
        self.shell.pull = None;
        let (r, s) = (self.room(), &self.shell);
        if !self.starting() || s.side.is_none() || !s.grown() {
            return false;
        }
        if r.column.is_some() {
            return false;
        }
        let on = if s.settings { y >= r.header.h && y < super::sheet::list(&r).y } else { r.bar.has(x, y) };
        if on {
            self.shell.pull = Some((y, s.drawer.x.clamp(0.0, 1.0), false));
        }
        on
    }
    /// The sheet follows the finger.
    pub(super) fn drag_bar(&mut self, y: f32) -> bool {
        let r = self.room();
        let Some((from, open, moved)) = &mut self.shell.pull else { return false };
        *moved = true;
        let k = *open + (*from - y) / (r.bar.y - r.header.h).max(1.0);
        self.shell.drawer = Spring::at(k.clamp(0.0, 1.0));
        true
    }
    pub(super) fn release_bar(&mut self, vy: f32, taken: bool) {
        let r = self.room();
        if !self.shell.pull.take().is_some_and(|p| p.2) || taken {
            return;
        }
        let fast = r.u * FLICK;
        self.shell.settings = if vy.abs() > fast { vy < 0.0 } else { self.shell.drawer.x > if self.shell.settings { 1.0 - PULLED } else { PULLED } };
        // It goes on at the speed of the finger.
        self.shell.drawer.v = (-vy / (r.bar.y - r.header.h).max(1.0)).clamp(-6.0, 6.0);
    }

    /// Heights taken by the header and the closed settings bar.
    pub fn hole(&self) -> [f32; 2] {
        let r = self.room();
        [r.header.h, r.bar.h]
    }

    /// Width taken by the settings at the right.
    pub fn beside(&self) -> f32 {
        self.room().column.map_or(0.0, |c| c.w)
    }
    /// Whether a touch lands on the settings that always stand at the right.
    pub(super) fn on_column(&self, x: f32, y: f32) -> bool {
        self.starting() && self.shell.side.is_some() && self.shell.grown() && self.room().column.is_some_and(|c| c.has(x, y))
    }

    /// Whether a touch here belongs to the page below.
    pub fn through(&self, x: f32, y: f32) -> bool {
        let s = &self.shell;
        self.signing && self.starting() && s.side.is_some() && s.grow >= 1.0 && !s.settings
            && self.room().page.has(x, y)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn label(&mut self, s: &str, x: f32, mid: f32, size: f32, weight: i32, align: Align, c: Rgb, a: f32) {
        self.p.text(s, UI, x, mid - size * LINE_H / 2.0, size, weight, align, c, a);
    }

    /// The moon and the name, with their left end at `x`.
    fn brand(&mut self, x: f32, y: f32, size: f32) {
        self.p.icon(Icon::Moon, x + size * 0.5, y, size * 0.5, self.look.moon, 1.0);
        self.label("NightRust", x + size * 1.3, y, size, 600, Align::Left, self.look.text, 1.0);
    }

    /// The logo reveal. It ends where the name rests between the halves, as glass closes around it.
    fn reveal(&mut self, w: f32, h: f32, big: f32, pill: f32) {
        let t = self.shell.intro;
        if t < HANDOVER {
            return reveal::logo(&mut self.p, w / 2.0, h / 2.0, big, w.min(h) * 0.62, t, Rgb::WHITE);
        }
        let k = reveal::handover(t);
        let whole = (self.p.text_width("NightRust", UI, 1.0, 600) + reveal::GAP) * big;
        let ground = if self.look.you { self.look.card } else { Rgb::BLACK };
        self.pane(rect((w - whole) / 2.0 - big * 0.8, (h - pill) / 2.0, whole + 1.6 * big, pill), pill / 2.0, ground, 0.45, k);
        let rest = self.look;
        (self.look.moon, self.look.text) = (blend(MOON, rest.moon, k), blend(Rgb::WHITE, rest.text, k));
        self.brand((w - whole) / 2.0, h / 2.0, big);
        self.look = rest;
    }

    pub(super) fn draw_shell(&mut self, w: f32, h: f32) -> bool {
        let dt = self.shell.last.elapsed().as_secs_f32().min(0.05);
        self.shell.last = Instant::now();
        let mut moving = self.shell.step(dt);
        let r = self.room();
        let (g, u, top) = (smooth(self.shell.grow), r.u, self.shell.top);
        // The halves fill the whole screen, with or without settings beside the songs.
        let v = super::layout(w, h).u;
        let reveal = if self.signing { self.shell.reveal } else { 0.0 };
        let half = h / 2.0;
        let big = v * 0.085;
        let name = self.p.text_width("NightRust", UI, 1.0, 600) + 1.3;
        let pill = big * 2.1;
        let other = top.other();
        if g < 1.0 {
            self.side(other, 0.0, w, h, v, pill);
            let seam = w * glide(self.shell.part(HANDOVER, 0.5));
            self.p.fill(rect((w - seam) / 2.0, half - 1.0, seam, 2.0), 0.0, self.look.line, 1.0);
        }
        // Once open, the page shows through the middle.
        let c = blend(self.half(top), self.look.bg, g);
        if reveal > 0.0 {
            self.p.fill(r.header, 0.0, c, 1.0);
            self.p.fill(r.bar, 0.0, c, 1.0);
            if reveal < 1.0 {
                self.p.fill(r.page, 0.0, c, 1.0 - reveal);
            }
        } else {
            let y = if top == Side::Spotify { half * (1.0 - g) } else { 0.0 };
            self.p.fill(rect(0.0, y, w, mix(half, h, g)), 0.0, c, 1.0);
        }
        self.side(top, g, w, h, v, pill);
        // The songs run under everything that follows.
        let inside = g >= 1.0 && !self.signing && self.shell.side.is_some();
        if inside {
            moving |= self.draw_browse(&r, self.shell.reveal);
        } else {
            self.behind();
        }
        // The corner shows the other service, because a touch there switches to it.
        if g > 0.0 {
            let small = u * 0.038;
            self.p.icon(other.icon(), r.page.w - u * 0.05 - small, self.shell.edges.0 + u * 0.075, small, Rgb::WHITE, g);
        }

        // The name travels from the middle to the header.
        let size = mix(big, u * 0.052, g);
        let x = mix(w / 2.0 - name * big / 2.0, u * 0.05, g);
        let y = mix(half, self.shell.edges.0 + u * 0.075, g);
        if self.shell.intro < INTRO {
            self.reveal(w, h, big, pill);
            return true;
        }
        if g < 1.0 {
            let pad = big * 0.8;
            let ground = if self.look.you { self.look.card } else { Rgb::BLACK };
            self.pane(rect(x - pad, y - pill / 2.0, name * size + 2.0 * pad, pill), pill / 2.0, ground, 0.45, 1.0 - g);
        }
        self.brand(x, y, size);

        if g >= 1.0 {
            if inside && self.outside() {
                self.spotify(&r.below_tabs());
            }
            self.song_menu(&r);
            moving |= self.settings(&r, w, h, dt);
        }
        // As on the PC, the light shows while something plays and while it is being set up.
        let setting = self.shell.drawer.x > 0.0 || r.column.is_some() && self.shell.sheet.used();
        if self.cfg.show_glow && !self.signing && (self.music.playing || setting) {
            self.edge_light();
            moving = true;
        }
        moving
    }

    /// The ground of a service's half.
    fn half(&self, s: Side) -> Rgb {
        if s == Side::Spotify { self.look.raised } else { self.look.bg }
    }
    /// A half with its logo and name; `g` is how far it has grown.
    fn side(&mut self, s: Side, g: f32, w: f32, h: f32, u: f32, pill: f32) {
        let half = h / 2.0;
        let (y0, y1) = if s == Side::YouTubeMusic { (self.shell.edges.0, half - pill / 2.0) } else { (half + pill / 2.0, h - self.shell.edges.1) };
        // After the logo reveal the halves come in from the top and the bottom.
        let come = glide(self.shell.part(HANDOVER, 0.5));
        if g == 0.0 {
            self.p.fill(rect(0.0, if s == Side::YouTubeMusic { 0.0 } else { half }, w, half), 0.0, blend(Rgb::BLACK, self.half(s), come), 1.0);
        }
        let k = (u * 0.12).min((y1 - y0) * 0.2);
        let away = u * 0.3 * (1.0 - come);
        let mid = (y0 + y1) / 2.0 + if s == Side::YouTubeMusic { -away } else { away };
        let a = (1.0 - g * 2.5) * come;
        if a > 0.0 {
            self.p.icon(s.icon(), w / 2.0, mid - k * 0.75, k * (1.0 + g), Rgb::WHITE, a);
            self.label(s.name(), w / 2.0, mid + k * 0.95, k * 0.56, 600, Align::Center, self.look.text, a);
            let hint = match s {
                _ if self.shell.ios => Side::YouTubeMusic.hint(),
                Side::Spotify if !self.cfg.spotify_here => "Plays in the Spotify app",
                _ => s.hint(),
            };
            self.label(hint, w / 2.0, mid + k * 1.6, k * 0.32, 400, Align::Center, self.look.text, a * 0.75);
        }
    }

    fn spotify(&mut self, r: &Room) {
        let (y, line, first, second) = r.page(self.lines());
        let (text, buttons): (&[&str], _) = if self.access == Access::Denied {
            (
                &[
                    "To show lyrics, Nightline needs to see which",
                    "song is playing. Android calls this",
                    "“notification access”. Nothing is sent anywhere",
                    "except the song’s name, to find its lyrics.",
                ],
                ("Allow access", "It’s greyed out"),
            )
        } else {
            (&["Pick a song in Spotify, then come back.", "Its lyrics fill this screen."], ("Open Spotify", "Open player"))
        };
        for (i, s) in text.iter().enumerate() {
            self.label(s, r.page.w / 2.0, y + line * (i as f32 + 0.5), line * 0.66, 400, Align::Center, self.look.text, 1.0);
        }
        self.button(first, buttons.0, true);
        self.button(second, buttons.1, false);
        if self.access == Access::Denied {
            for (i, s) in ["Greyed out? In App info, tap ⋮ at the top,", "then “Allow restricted settings”."].iter().enumerate() {
                let y = second.y + second.h + line * (0.7 + i as f32 * 0.9);
                self.label(s, r.page.w / 2.0, y, line * 0.58, 400, Align::Center, self.look.muted, 1.0);
            }
        }
    }

    /// Starts what a side plays with. Spotify's own app needs nothing here, so what plays goes on.
    fn enter(&mut self, side: Side) -> Tap {
        self.signing = false;
        self.shell.app = side == Side::Spotify && !self.cfg.spotify_here && !self.shell.ios && self.music.service != Service::Spotify;
        if self.shell.app {
            return Tap::Nothing;
        }
        self.take_over(side);
        side.start()
    }
    /// The switch for our own Spotify screens was used.
    pub(super) fn spotify_switched(&mut self) -> Tap {
        let here = self.cfg.spotify_here;
        if here && self.shell.side == Some(Side::Spotify) {
            return self.enter(Side::Spotify);
        }
        if !here && self.music.service == Service::Spotify {
            self.shell.app = self.shell.side == Some(Side::Spotify);
            self.take_over(Side::YouTubeMusic);
            return Tap::OpenYouTubeMusic;
        }
        Tap::Nothing
    }

    pub(super) fn tap_shell(&mut self, x: f32, y: f32) -> Tap {
        let h = self.size.1;
        let r = self.room();
        if self.shell.side.is_none() {
            // A touch during the logo reveal only ends it.
            if std::mem::replace(&mut self.shell.intro, INTRO) < INTRO {
                return Tap::Nothing;
            }
            let side = if y < h / 2.0 { Side::YouTubeMusic } else { Side::Spotify };
            self.shell.open(side);
            return self.enter(side);
        }
        if self.shell.grow < 1.0 {
            return Tap::Nothing;
        }
        if self.shell.settings || self.on_column(x, y) {
            return self.tap_sheet(x, y);
        }
        if self.browse.menu.is_some() {
            self.tap_menu(&r, x, y);
            return Tap::Nothing;
        }
        if r.column.is_none() && r.bar.has(x, y) {
            self.shell.settings = true;
            return Tap::Nothing;
        }
        if r.header.has(x, y) {
            // The name leads back to the two halves.
            if x < r.page.w / 2.0 {
                self.signing = false;
                self.shell.close();
            } else if x > r.page.w - r.u * 0.2 {
                let to = self.shell.top.other();
                self.shell.stay(to);
                return self.enter(to);
            }
            return Tap::Nothing;
        }
        if self.signing { Tap::Nothing } else { self.tap_browse(&r, x, y) }
    }

    /// What a finger is on, for the ripple.
    pub(super) fn aim_shell(&mut self, x: f32, y: f32) -> Option<Aim> {
        let ((w, h), r, k) = (self.size, self.room(), self.look);
        let u = r.u;
        let aim = |r: Rect, radius: f32| Some(Aim { r, radius, c: k.text });
        if self.shell.side.is_none() {
            let y0 = if y < h / 2.0 { 0.0 } else { h / 2.0 };
            return aim(rect(0.0, y0, w, h / 2.0), 0.0).filter(|_| self.shell.intro >= INTRO);
        }
        if !self.shell.grown() {
            return None;
        }
        if self.shell.settings || self.on_column(x, y) {
            return self.aim_sheet(x, y);
        }
        if self.browse.menu.is_some() {
            return self.aim_menu(&r, x, y);
        }
        if r.column.is_none() && r.bar.has(x, y) {
            return aim(rect(u * 0.03, r.bar.y + u * 0.004, w - u * 0.06, u * 0.122), u * 0.06);
        }
        if r.header.has(x, y) {
            let w = r.page.w;
            let (mid, d) = (self.shell.edges.0 + u * 0.075, u * 0.055);
            let name = (self.p.text_width("NightRust", UI, 1.0, 600) + 1.3) * u * 0.052;
            return match () {
                _ if x < w / 2.0 => aim(rect(u * 0.02, mid - d, name + u * 0.06, 2.0 * d), d),
                _ if x > w - u * 0.2 => aim(rect(w - u * 0.088 - d, mid - d, 2.0 * d, 2.0 * d), d),
                _ => None,
            };
        }
        if self.signing {
            return None;
        }
        if let Some(a) = self.aim_browse(&r, x, y) {
            return Some(a);
        }
        if !self.outside() {
            return None;
        }
        let (_, _, first, second) = r.below_tabs().page(self.lines());
        [(first, k.on_main), (second, k.on_pick)].into_iter().find(|q| q.0.has(x, y)).map(|(r, c)| Aim { r, radius: r.h / 2.0, c })
    }

    /// Spotify's page about its own app.
    pub(super) fn tap_app(&mut self, r: &Room, x: f32, y: f32) -> Tap {
        let (_, _, first, second) = r.below_tabs().page(self.lines());
        let denied = self.access == Access::Denied;
        match () {
            _ if first.has(x, y) => if denied { Tap::Allow } else { Tap::OpenSpotify },
            _ if second.has(x, y) => if denied { Tap::AppInfo } else { Tap::ShowPlayer },
            _ => Tap::Nothing,
        }
    }

    /// Android's back button.
    pub fn back(&mut self) -> Tap {
        if self.night.on && !self.starting() {
            self.set_night(false);
            return Tap::Unfull;
        }
        if !self.starting() {
            return Tap::Browse;
        }
        if std::mem::take(&mut self.shell.settings) {
            return Tap::Nothing;
        }
        if self.browse.menu.take().is_some() {
            return Tap::Nothing;
        }
        if self.shell.side.is_none() {
            return Tap::Leave;
        }
        if self.signing {
            // The sign-in may have a step to go back to first.
            return Tap::PageBack;
        }
        if !self.outside() && (self.music.pages.len() > 1 || self.music.page().kind != Kind::Home) {
            self.browse.rest();
            self.music.back();
        } else {
            self.shell.close();
        }
        Tap::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SCREENS, player};
    use super::*;

    fn mid(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
    fn settle(p: &mut Player) {
        for _ in 0..60 {
            p.shell.step(0.05);
        }
    }

    #[test]
    fn everything_fits() {
        for (w, h) in SCREENS {
            for edges in [(0.0, 0.0), (h * 0.04, h * 0.05)] {
                let r = room(w, h, edges);
                for lines in [2.0, 4.0] {
                    let r = r.below_tabs();
                    let (y, line, first, second) = r.page(lines);
                    assert!(y >= r.page.y && first.y >= y + lines * line && second.y > first.y + first.h);
                    assert!(second.y + second.h + line * 2.0 <= r.bar.y, "page meets the settings on {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn a_half_opens_and_the_name_leads_back() {
        for (w, h) in SCREENS {
            let mut p = player();
            p.size = (w, h);
            p.access = Access::Nothing;
            assert!(!p.through(w / 2.0, h * 0.5));
            assert_eq!(p.tap(w / 2.0, h * 0.2), Tap::OpenYouTubeMusic);
            assert!(!p.through(w / 2.0, h * 0.5), "touched the page before it was there");
            settle(&mut p);
            assert!(!p.through(w / 2.0, h * 0.5), "only a sign-in page takes touches");
            p.signing = true;
            assert!(p.through(w / 2.0, h * 0.5) && !p.through(w / 2.0, h - 2.0) && !p.through(w / 2.0, 2.0));
            assert_eq!(p.back(), Tap::PageBack);
            p.tap(w * 0.1, p.hole()[0] / 2.0);
            assert!(p.shell.side.is_none() && !p.signing);
            settle(&mut p);
            assert_eq!(p.back(), Tap::Leave);
        }
    }

    #[test]
    fn the_logo_reveal_plays_once_and_a_touch_ends_it() {
        for (w, h) in SCREENS {
            let fresh = || {
                let mut p = player();
                (p.access, p.size) = (Access::Nothing, (w, h));
                p
            };
            for at in [0.0, 1.0, 2.0, 2.9] {
                let mut p = fresh();
                p.introduce();
                p.shell.intro = at;
                assert!(p.aim_shell(w / 2.0, h * 0.2).is_none());
                assert_eq!(p.tap(w / 2.0, h * 0.2), Tap::Nothing);
                assert!(p.shell.side.is_none() && p.shell.intro == INTRO);
                assert_eq!(p.tap(w / 2.0, h * 0.2), Tap::OpenYouTubeMusic);
            }

            let mut p = fresh();
            p.introduce();
            let mut n = 0;
            while p.shell.step(0.02) {
                p.frame(w, h, 0.0, false);
                n += 1;
                assert!(n < 160);
            }
            assert!(n > 20 && !p.shell.step(0.02));
            p.introduce();
            assert_eq!(p.shell.intro, INTRO, "played again without a new launch");

            let mut p = fresh();
            p.shell.open(Side::Spotify);
            p.introduce();
            assert_eq!(p.shell.intro, INTRO, "no reveal over an open side");

            let mut p = fresh();
            p.cfg.animations = false;
            p.introduce();
            assert_eq!(p.shell.intro, INTRO, "movement is switched off");
        }
    }

    #[test]
    fn spotify_explains_itself_until_allowed() {
        for (w, h) in SCREENS {
            let mut p = player();
            p.size = (w, h);
            p.set_access(Access::Denied);
            assert_eq!(p.tap(w / 2.0, h * 0.8), Tap::StartSpotify);
            settle(&mut p);
            p.shell.app = true;
            let ((x1, y1), (x2, y2)) = { let q = room(w, h, (0.0, 0.0)).below_tabs().page(4.0); (mid(q.2), mid(q.3)) };
            assert_eq!((p.tap(x1, y1), p.tap(x2, y2)), (Tap::Allow, Tap::AppInfo));
            p.set_access(Access::Nothing);
            let ((x1, y1), (x2, y2)) = { let q = room(w, h, (0.0, 0.0)).below_tabs().page(2.0); (mid(q.2), mid(q.3)) };
            assert_eq!((p.tap(x1, y1), p.tap(x2, y2)), (Tap::OpenSpotify, Tap::ShowPlayer));
            assert_eq!((p.back(), p.back()), (Tap::Nothing, Tap::Leave));
        }
    }

    #[test]
    fn the_settings_bar_opens_and_closes() {
        let (w, h) = SCREENS[0];
        let mut p = player();
        p.size = (w, h);
        p.access = Access::Nothing;
        p.shell.stay(Side::YouTubeMusic);
        p.signing = true;
        p.tap(w / 2.0, h - 10.0);
        assert!(p.shell.settings && !p.through(w / 2.0, h * 0.5));
        assert_eq!(p.back(), Tap::Nothing);
        assert!(!p.shell.settings);
        p.tap(w / 2.0, h - 10.0);
        // A touch above the sheet closes it.
        p.tap(w / 2.0, p.hole()[0] / 2.0);
        assert!(!p.shell.settings);
    }

    #[test]
    fn the_settings_follow_a_finger() {
        for (w, h) in SCREENS {
            let mut p = player();
            p.size = (w, h);
            p.access = Access::Nothing;
            p.shell.stay(Side::YouTubeMusic);
            let u = p.room().u;
            let bar = h - 10.0;
            assert!(!p.press(w / 2.0, bar) && p.drag(w / 2.0, bar - u * 0.1));
            assert!(p.shell.drawer.x > 0.0 && p.shell.drawer.x < 1.0);
            // Let go early it falls back, flicked it opens.
            p.release(0.0, 0.0);
            assert!(!p.shell.settings);
            settle(&mut p);
            assert_eq!(p.shell.drawer.x, 0.0);
            // A pull of a third of the way is enough without any speed.
            p.press(w / 2.0, bar);
            p.drag(w / 2.0, bar - (p.room().bar.y - p.room().header.h) * 0.35);
            p.release(0.0, 0.0);
            assert!(p.shell.settings);
            p.shell.settings = false;
            settle(&mut p);
            p.press(w / 2.0, bar);
            p.drag(w / 2.0, bar - u * 0.1);
            p.release(0.0, -3.0 * u);
            assert!(p.shell.settings);
            settle(&mut p);
            assert_eq!(p.shell.drawer.x, 1.0);
            let top = p.hole()[0] + u * 0.05;
            p.press(w / 2.0, top);
            p.drag(w / 2.0, h);
            p.release(f32::NAN, f32::NAN);
            assert!(p.shell.settings, "a touch taken away closes nothing");
            p.press(w / 2.0, top);
            p.drag(w / 2.0, h);
            p.release(0.0, 0.0);
            assert!(!p.shell.settings);
        }
    }

    /// iPads in pixels, upright and on their side, and one beside another app.
    const PADS: [(f32, f32); 5] = [(2360.0, 1640.0), (1640.0, 2360.0), (2732.0, 2048.0), (2048.0, 2732.0), (1488.0, 2266.0)];
    fn pad(w: f32, h: f32) -> Player {
        let mut p = player();
        (p.size, p.access) = ((w, h), Access::Nothing);
        (p.shell.column, p.shell.ios, p.shell.edges) = (680.0, true, (48.0, 40.0));
        p.shell.stay(Side::YouTubeMusic);
        p
    }

    #[test]
    fn on_an_ipad_the_settings_stand_beside_the_songs() {
        use super::super::sheet::{list, parts};
        for (w, h) in PADS {
            let mut p = pad(w, h);
            p.frame(w, h, 0.0, false);
            let r = p.room();
            let c = r.column.expect("no column");
            assert!(r.page.x + r.page.w <= c.x && c.x + c.w <= w && r.page.w >= r.u * 0.99, "{w}x{h}");
            assert_eq!(p.beside(), 680.0);
            for (q, part) in parts(&r).0 {
                assert!(q.x >= c.x && q.x + q.w <= w, "{part:?} leaves the column on {w}x{h}");
            }
            let l = p.parts(&r);
            assert!(l.field.x + l.field.w <= c.x);
            // A switch works at once, and nothing closes the column.
            let (x, y) = (c.x + c.w / 2.0, list(&r).y);
            let q = parts(&r).0.into_iter().find(|q| q.1 == super::super::sheet::Part::Style(1)).unwrap().0;
            assert_eq!(p.tap(x, y + r.u * 0.06), Tap::Full);
            p.set_night(false);
            p.tap(q.x + q.w / 2.0, y + q.y + q.h / 2.0);
            assert!(p.cfg.style == crate::config::Style::ALL[1]);
            assert_eq!(p.tap(x, r.header.h / 2.0), Tap::Nothing);
            assert!(p.shell.side.is_some() && !p.shell.settings);
            // It scrolls under a finger, and the songs do not.
            let page = p.music.page().scroll;
            p.press(x, h * 0.8);
            assert!(p.drag(x, h * 0.8 - 300.0));
            p.release(0.0, 0.0);
            assert_eq!(p.music.page().scroll, page);
            // The header's ends belong to the songs' side.
            assert_eq!(p.tap(r.page.w - r.u * 0.088, r.header.h - r.u * 0.075), Tap::StartSpotify);
            p.tap(r.u * 0.1, r.header.h - r.u * 0.075);
            assert!(p.shell.side.is_none());
        }
        // Beside another app there is only room for the phone's layout.
        let mut p = pad(1000.0, 2000.0);
        assert!(p.room().column.is_none() && p.beside() == 0.0);
        p.tap(500.0, 1995.0);
        assert!(p.shell.settings);
    }

    #[test]
    fn a_sign_in_page_stays_clear_of_the_column() {
        let mut p = pad(2360.0, 1640.0);
        p.signing = true;
        assert!(p.through(500.0, 800.0) && !p.through(2000.0, 800.0));
    }

    #[test]
    fn ios_offers_only_what_it_can_do() {
        use super::super::sheet::{Part, parts};
        for (w, h) in SCREENS {
            let mut p = player();
            (p.size, p.access, p.shell.ios) = ((w, h), Access::Nothing, true);
            p.cfg.spotify_here = false;
            assert_eq!(p.tap(w / 2.0, h * 0.8), Tap::StartSpotify);
            assert!(!p.outside());
            let all: Vec<Part> = parts(&p.room()).0.into_iter().map(|q| q.1).collect();
            for no in [Part::News, Part::Version, Part::Check, Part::Toggle(4), Part::Toggle(5)] {
                assert!(!all.contains(&no), "{no:?} is shown");
            }
        }
    }

    #[test]
    fn the_logo_in_the_corner_switches_players() {
        for (w, h) in SCREENS {
            let mut p = player();
            p.size = (w, h);
            p.access = Access::Nothing;
            p.shell.stay(Side::YouTubeMusic);
            let u = p.room().u;
            let (x, y) = (w - u * 0.088, p.hole()[0] / 2.0);
            assert_eq!(p.tap(x, y), Tap::StartSpotify);
            assert!(p.shell.side == Some(Side::Spotify) && p.music.service == Service::Spotify);
            assert_eq!(p.tap(x, y), Tap::OpenYouTubeMusic);
            assert!(p.shell.side == Some(Side::YouTubeMusic) && p.music.service == Service::YouTubeMusic);
        }
    }

    #[test]
    fn spotify_screens_can_be_turned_off() {
        let (w, h) = SCREENS[0];
        let mut p = player();
        p.size = (w, h);
        p.access = Access::Nothing;
        p.cfg.spotify_here = false;
        // YouTube Music is left alone and only Spotify's app is offered.
        assert_eq!(p.tap(w / 2.0, h * 0.8), Tap::Nothing);
        settle(&mut p);
        assert!(p.outside() && p.music.service == Service::YouTubeMusic);
        // Turned on while looking at it, the library starts.
        p.cfg.spotify_here = true;
        assert_eq!(p.spotify_switched(), Tap::StartSpotify);
        assert!(!p.outside() && p.music.service == Service::Spotify);
        // Turned off, its page is closed.
        p.cfg.spotify_here = false;
        assert_eq!(p.spotify_switched(), Tap::OpenYouTubeMusic);
        assert!(p.outside() && p.music.service == Service::YouTubeMusic);
    }

    #[test]
    fn leaving_the_player_returns_to_its_service() {
        let mut p = player();
        p.set_access(Access::Spotify);
        assert_eq!(p.back(), Tap::Browse);
        p.set_access(Access::Nothing);
        assert_eq!(p.shell.side, Some(Side::Spotify));
        assert!(p.outside());
        p.set_access(Access::Own);
        p.set_access(Access::Nothing);
        assert!(p.shell.side == Some(Side::YouTubeMusic) && !p.outside());
    }
}
