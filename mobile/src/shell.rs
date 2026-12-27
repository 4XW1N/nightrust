//! The start screen: two halves, one for each music service. The one that is touched grows over the
//! whole screen and gets a header and a settings bar.
use super::sheet::Sheet;
use super::{Access, Player, Tap, UI};
use crate::config::{Rgb, Service};
use crate::music::Kind;
use crate::painter::{Align, Icon, LINE_H, Rect, rect};
use crate::styles::smooth;
use std::time::Instant;

const MOON: Rgb = Rgb(0.96, 0.55, 0.60);
// The colours of the PC version's panel.
pub(super) const BG: Rgb = Rgb(0.055, 0.051, 0.051);
const RAISED: Rgb = Rgb(0.086, 0.080, 0.079);
pub(super) const LINE: Rgb = Rgb(0.17, 0.16, 0.155);
pub(super) const TEXT: Rgb = Rgb(0.90, 0.88, 0.85);
pub(super) const MUTED: Rgb = Rgb(0.60, 0.575, 0.545);
/// Seconds for a half to fill the screen, for its page to appear and for the settings to open.
const GROW: f32 = 0.42;
const REVEAL: f32 = 0.25;
const DRAWER: f32 = 0.28;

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
    fn colour(self) -> Rgb {
        if self == Side::Spotify { RAISED } else { BG }
    }
}

pub struct Shell {
    /// The side that fills the screen, or is on its way there.
    pub side: Option<Side>,
    /// The side drawn on top, which stays so while it shrinks.
    top: Side,
    grow: f32,
    reveal: f32,
    pub(super) drawer: f32,
    pub settings: bool,
    pub(super) sheet: Sheet,
    last: Instant,
    /// On Spotify's side: its own app is used instead of the library here.
    pub app: bool,
    /// Room Android's bars take at the top and bottom.
    pub edges: (f32, f32),
}
impl Shell {
    pub fn new() -> Shell {
        Shell { side: None, top: Side::YouTubeMusic, grow: 0.0, reveal: 0.0, drawer: 0.0, settings: false, sheet: Sheet::new(), last: Instant::now(), app: false, edges: (0.0, 0.0) }
    }
    pub fn open(&mut self, s: Side) {
        (self.side, self.top) = (Some(s), s);
    }
    /// Open without the movement, for coming back from the player.
    pub fn stay(&mut self, s: Side) {
        self.open(s);
        (self.grow, self.reveal) = (1.0, 1.0);
    }
    pub fn close(&mut self) {
        (self.side, self.settings, self.reveal) = (None, false, 0.0);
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
        let c = go(&mut self.drawer, self.settings as u8 as f32, DRAWER);
        a || b || c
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
}
fn room(w: f32, h: f32, edges: (f32, f32)) -> Room {
    let u = super::layout(w, h).u;
    let (top, low) = (edges.0 + u * 0.15, edges.1 + u * 0.13);
    Room { u, header: rect(0.0, 0.0, w, top), bar: rect(0.0, h - low, w, low), page: rect(0.0, top, w, h - low - top) }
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

impl Player {
    fn lines(&self) -> f32 {
        if self.access == Access::Denied { 4.0 } else { 2.0 }
    }

    pub(super) fn room(&self) -> Room {
        room(self.size.0, self.size.1, self.shell.edges)
    }

    /// Heights taken by the header and the closed settings bar.
    pub fn hole(&self) -> [f32; 2] {
        let r = room(self.size.0, self.size.1, self.shell.edges);
        [r.header.h, r.bar.h]
    }

    /// Whether a touch here belongs to the page below.
    pub fn through(&self, x: f32, y: f32) -> bool {
        let s = &self.shell;
        self.signing && self.starting() && s.side.is_some() && s.grow >= 1.0 && !s.settings
            && room(self.size.0, self.size.1, s.edges).page.has(x, y)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn label(&mut self, s: &str, x: f32, mid: f32, size: f32, weight: i32, align: Align, c: Rgb, a: f32) {
        self.p.text(s, UI, x, mid - size * LINE_H / 2.0, size, weight, align, c, a);
    }

    /// The moon and the name, with their left end at `x`.
    fn brand(&mut self, x: f32, y: f32, size: f32) {
        self.p.icon(Icon::Moon, x + size * 0.5, y, size * 0.5, MOON, 1.0);
        self.label("NightRust", x + size * 1.3, y, size, 700, Align::Left, Rgb::WHITE, 1.0);
    }

    pub(super) fn draw_shell(&mut self, w: f32, h: f32) -> bool {
        let dt = self.shell.last.elapsed().as_secs_f32().min(0.05);
        self.shell.last = Instant::now();
        let mut moving = self.shell.step(dt);
        let r = room(w, h, self.shell.edges);
        let (g, u, top) = (smooth(self.shell.grow), r.u, self.shell.top);
        let reveal = if self.signing { self.shell.reveal } else { 0.0 };
        let half = h / 2.0;
        let big = u * 0.085;
        let name = self.p.text_width("NightRust", UI, 1.0, 700) + 1.3;
        let pill = big * 2.1;
        let other = top.other();
        if g < 1.0 {
            self.side(other, 0.0, w, h, &r, pill);
            self.p.fill(rect(0.0, half - 1.0, w, 2.0), 0.0, LINE, 1.0);
        }
        // Once open, the page shows through the middle.
        let c = blend(top.colour(), BG, g);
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
        self.side(top, g, w, h, &r, pill);
        // The corner shows the other service, because a touch there switches to it.
        if g > 0.0 {
            let small = u * 0.038;
            self.p.icon(other.icon(), w - u * 0.05 - small, self.shell.edges.0 + u * 0.075, small, Rgb::WHITE, g);
        }

        // The name travels from the middle to the header.
        let size = mix(big, u * 0.052, g);
        let x = mix(w / 2.0 - name * big / 2.0, u * 0.05, g);
        let y = mix(half, self.shell.edges.0 + u * 0.075, g);
        if g < 1.0 {
            let pad = big * 0.8;
            self.p.fill(rect(x - pad, y - pill / 2.0, name * size + 2.0 * pad, pill), pill / 2.0, Rgb::BLACK, 1.0 - g);
        }
        self.brand(x, y, size);

        if g >= 1.0 {
            if !self.signing && self.shell.side.is_some() {
                moving |= self.draw_browse(&r, self.shell.reveal);
                if self.outside() {
                    self.spotify(&r.below_tabs());
                }
            }
            moving |= self.settings(&r, w, h, dt);
        }
        // As on the PC, the light shows while something plays and while it is being set up.
        if self.cfg.show_glow && !self.signing && (self.music.playing || self.shell.drawer > 0.0) {
            self.edge_light();
            moving = true;
        }
        moving
    }

    /// A half with its logo and name; `g` is how far it has grown.
    fn side(&mut self, s: Side, g: f32, w: f32, h: f32, r: &Room, pill: f32) {
        let (half, u) = (h / 2.0, r.u);
        let (y0, y1) = if s == Side::YouTubeMusic { (self.shell.edges.0, half - pill / 2.0) } else { (half + pill / 2.0, h - self.shell.edges.1) };
        if g == 0.0 {
            self.p.fill(rect(0.0, if s == Side::YouTubeMusic { 0.0 } else { half }, w, half), 0.0, s.colour(), 1.0);
        }
        let k = (u * 0.12).min((y1 - y0) * 0.2);
        let mid = (y0 + y1) / 2.0;
        let a = 1.0 - g * 2.5;
        if a > 0.0 {
            self.p.icon(s.icon(), w / 2.0, mid - k * 0.75, k * (1.0 + g), Rgb::WHITE, a);
            self.label(s.name(), w / 2.0, mid + k * 0.95, k * 0.56, 700, Align::Center, Rgb::WHITE, a);
            self.label(s.hint(), w / 2.0, mid + k * 1.6, k * 0.32, 400, Align::Center, Rgb::WHITE, a * 0.8);
        }
    }

    fn spotify(&mut self, r: &Room) {
        let (y, line, first, second) = r.page(self.lines());
        let (text, buttons): (&[&str], _) = if self.access == Access::Denied {
            (
                &[
                    "To show lyrics, NightRust needs to see which",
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
            self.label(s, r.page.w / 2.0, y + line * (i as f32 + 0.5), line * 0.66, 400, Align::Center, Rgb::WHITE, 0.85);
        }
        self.button(first, buttons.0, true);
        self.button(second, buttons.1, false);
        if self.access == Access::Denied {
            for (i, s) in ["Greyed out? In App info, tap ⋮ at the top,", "then “Allow restricted settings”."].iter().enumerate() {
                let y = second.y + second.h + line * (0.7 + i as f32 * 0.9);
                self.label(s, r.page.w / 2.0, y, line * 0.58, 400, Align::Center, Rgb::WHITE, 0.65);
            }
        }
    }

    pub(super) fn tap_shell(&mut self, x: f32, y: f32) -> Tap {
        let (w, h) = self.size;
        let r = room(w, h, self.shell.edges);
        if self.shell.side.is_none() {
            let side = if y < h / 2.0 { Side::YouTubeMusic } else { Side::Spotify };
            self.shell.open(side);
            (self.shell.app, self.signing) = (false, false);
            self.take_over(side);
            return side.start();
        }
        if self.shell.grow < 1.0 {
            return Tap::Nothing;
        }
        if self.shell.settings {
            return self.tap_sheet(x, y);
        }
        if r.bar.has(x, y) {
            self.shell.settings = true;
            return Tap::Nothing;
        }
        if r.header.has(x, y) {
            // The name leads back to the two halves.
            if x < w / 2.0 {
                self.signing = false;
                self.shell.close();
            } else if x > w - r.u * 0.2 {
                let to = self.shell.top.other();
                self.shell.stay(to);
                (self.shell.app, self.signing) = (false, false);
                self.take_over(to);
                return to.start();
            }
            return Tap::Nothing;
        }
        if self.signing { Tap::Nothing } else { self.tap_browse(&r, x, y) }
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
