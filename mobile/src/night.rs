//! The full-screen player: a black screen with the time on the left and the lyrics on the right.
use super::material::Aim;
use super::{Command, Player, Tap, UI};
use crate::config::Rgb;
use crate::painter::{Align, Icon, Rect, rect};
use crate::styles::{self, View, smooth};
use std::time::Instant;

/// Seconds the buttons stay after a touch.
const STAY: f32 = 4.0;

pub(super) struct Night {
    pub(super) on: bool,
    touched: Option<Instant>,
    time: String,
    date: String,
}
impl Night {
    pub(super) fn new() -> Night {
        Night { on: false, touched: None, time: String::new(), date: String::new() }
    }
    fn buttons(&self) -> f32 {
        let Some(t) = self.touched else { return 0.0 };
        smooth((STAY - t.elapsed().as_secs_f32()) / 0.4).clamp(0.0, 1.0)
    }
}

pub(super) struct Places {
    clock: Rect,
    lyrics: Rect,
    /// Previous, play, next, close.
    buttons: [Rect; 4],
}
pub(super) fn places(w: f32, h: f32, edges: (f32, f32)) -> Places {
    let wide = w > h;
    // On a screen that stays upright the time goes above the lyrics.
    let clock = if wide { rect(w * 0.05, h * 0.1, w * 0.36, h * 0.8) } else { rect(w * 0.08, edges.0 + h * 0.05, w * 0.84, h * 0.36) };
    let top = clock.y + clock.h + h * 0.02;
    let lyrics = if wide { rect(w * 0.44, h * 0.06, w * 0.52, h * 0.88) } else { rect(w * 0.04, top, w * 0.92, h * 0.98 - edges.1 - top) };
    let r = (clock.w * 0.09).min(clock.h * 0.1);
    let y = clock.y + clock.h - r;
    let at = |i: f32| rect(clock.x + clock.w / 2.0 + i * r * 2.6 - r, y - r, 2.0 * r, 2.0 * r);
    Places { clock, lyrics, buttons: [at(-1.5), at(-0.5), at(0.5), at(1.5)] }
}

impl Player {
    pub fn set_night(&mut self, on: bool) {
        self.night.on = on;
        self.night.touched = on.then(Instant::now);
        self.forget_touch();
    }
    /// The time of day, as this phone writes it.
    pub fn set_clock(&mut self, time: String, date: String) {
        (self.night.time, self.night.date) = (time, date);
    }

    pub(super) fn draw_night(&mut self, t: f32, playing: bool) -> bool {
        let (w, h) = self.size;
        let l = places(w, h, self.shell.edges);
        self.p.fill(rect(0.0, 0.0, w, h), 0.0, Rgb::BLACK, 1.0);
        let c = l.clock;
        let cx = c.x + c.w / 2.0;
        let time = self.night.time.clone();
        let wide = self.p.text_width(&time, UI, 1.0, 700).max(0.5);
        let size = (c.w * 0.9 / wide).min(c.h * 0.42);
        let mid = c.y + c.h * 0.36;
        let small = c.h * 0.06;
        let date = self.night.date.clone();
        self.label(&date, cx, mid - size * 0.5 - small, small, 600, Align::Center, self.look.clock, 0.8);
        self.label(&time, cx, mid, size, 700, Align::Center, self.look.clock, 1.0);
        let a = self.night.buttons();
        let y = mid + size * 0.5 + small * 1.1;
        for (s, y, size, c1) in [(self.track.title.clone(), y, small, self.look.text), (self.track.artist.clone(), y + small * 1.4, small * 0.8, self.look.muted)] {
            let s = self.cut(&s, size, 600, c.w);
            self.label(&s, cx, y, size, 600, Align::Center, c1, 0.9);
        }

        if let Some(song) = &self.song {
            let q = l.lyrics;
            let v = View {
                cx: q.x + q.w / 2.0,
                cy: q.y + q.h / 2.0,
                w: q.w * 0.96,
                h: q.h,
                size: (q.w * 0.1).min(q.h * 0.14) * self.cfg.size,
                alpha: 1.0,
                icons: self.cfg.icons,
                shadow: false,
            };
            self.p.clip(q);
            styles::draw(self.cfg.style, &mut self.p, song, t + self.cfg.offset, v, self.palette);
            self.p.unclip();
        } else if let Some(s) = self.no_lyrics() {
            let q = l.lyrics;
            self.label(s, q.x + q.w / 2.0, q.y + q.h / 2.0, small, 500, Align::Center, self.look.muted, 1.0);
        }
        if self.cfg.show_glow {
            self.edge_light();
        }
        if a > 0.0 {
            self.behind();
            let icons = [Icon::Previous, if playing { Icon::Pause } else { Icon::Play }, Icon::Next];
            for (i, b) in l.buttons.into_iter().enumerate() {
                let (x, y, r) = (b.x + b.w / 2.0, b.y + b.h / 2.0, b.w / 2.0);
                if i == 1 && self.look.you {
                    self.play_button(b, playing, a);
                    continue;
                }
                let round = self.corner(b);
                self.pane(b, round, self.look.high, 0.55, a);
                match icons.get(i) {
                    Some(icon) => self.p.icon(*icon, x, y, r * 0.42, self.look.text, a),
                    None => {
                        let d = r * 0.3;
                        self.p.line((x - d, y - d), (x + d, y + d), r * 0.1, self.look.text, a);
                        self.p.line((x - d, y + d), (x + d, y - d), r * 0.1, self.look.text, a);
                    }
                }
            }
        }
        playing || a > 0.0 || self.cfg.show_glow
    }

    /// What a finger is on, for the ripple.
    pub(super) fn aim_night(&mut self, x: f32, y: f32) -> Option<Aim> {
        if self.night.buttons() <= 0.0 {
            return None;
        }
        let buttons = places(self.size.0, self.size.1, self.shell.edges).buttons;
        let i = buttons.iter().position(|b| b.has(x, y))?;
        let r = buttons[i];
        Some(Aim { r, radius: r.h / 2.0, c: if i == 1 { self.look.on_main } else { self.look.text } })
    }

    pub(super) fn tap_night(&mut self, x: f32, y: f32) -> Tap {
        let shown = self.night.buttons() > 0.0;
        self.night.touched = Some(Instant::now());
        if !shown {
            return Tap::Nothing;
        }
        match places(self.size.0, self.size.1, self.shell.edges).buttons.iter().position(|b| b.has(x, y)) {
            Some(0) => self.transport(Tap::Previous),
            Some(1) => self.transport(Tap::Toggle),
            Some(2) => self.transport(Tap::Next),
            Some(_) => {
                self.set_night(false);
                Tap::Unfull
            }
            None => {
                self.night.touched = None;
                Tap::Nothing
            }
        }
    }

    /// The built-in player obeys at once; anything else is for Android to pass on.
    pub(super) fn transport(&mut self, tap: Tap) -> Tap {
        if self.access != super::Access::Own {
            return tap;
        }
        match tap {
            Tap::Previous => self.music.command(Command::Previous),
            Tap::Toggle => self.music.command(Command::Toggle),
            Tap::Next => self.music.command(Command::Next),
            Tap::Seek(to) => self.music.command(Command::Seek(to)),
            other => return other,
        }
        Tap::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{SCREENS, player};
    use super::*;
    use crate::lyrics::Song;

    #[test]
    fn the_clock_is_left_of_the_lyrics() {
        for (w, h) in SCREENS {
            let l = places(w, h, (h * 0.04, h * 0.05));
            if w > h {
                assert!(l.clock.x + l.clock.w <= l.lyrics.x);
            } else {
                assert!(l.clock.y + l.clock.h <= l.lyrics.y);
            }
            assert!(l.lyrics.x + l.lyrics.w <= w && l.lyrics.y + l.lyrics.h <= h);
            assert!(l.buttons.windows(2).all(|p| p[0].x + p[0].w <= p[1].x));
            assert!(l.buttons.iter().all(|b| b.y >= l.clock.y && b.y + b.h <= l.clock.y + l.clock.h + 0.5));
        }
    }

    #[test]
    fn it_draws_and_its_buttons_work() {
        for (w, h) in SCREENS {
            let mut p = player();
            p.song = Some(Song::demo());
            p.set_clock("22:41".into(), "Sun Dec 27".into());
            p.set_night(true);
            assert!(p.frame(w, h, 4.5, true) && p.p.out.len() > 200);
            let mid = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
            let b = places(w, h, (0.0, 0.0)).buttons.map(mid);
            assert_eq!(p.tap(b[1].0, b[1].1), Tap::Toggle);
            p.night.touched = None;
            assert_eq!(p.tap(b[1].0, b[1].1), Tap::Nothing, "the first touch only shows the buttons");
            assert_eq!(p.tap(b[3].0, b[3].1), Tap::Unfull);
            assert!(!p.night.on);
            p.set_night(true);
            assert_eq!((p.back(), p.back()), (Tap::Unfull, Tap::Browse));
        }
    }
}
