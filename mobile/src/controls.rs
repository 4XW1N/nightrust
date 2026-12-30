//! Shuffle and repeat, the song bar under a finger, and double taps on the lyrics that move the song.
use super::{Access, Layout, Player, Tap, UI};
use crate::config::{Repeat, Rgb, Style};
use crate::painter::{Align, LINE_H, Rect, rect};
use std::time::{Duration, Instant};

/// Seconds a double tap or an outer button moves the song by.
const STEP: f32 = 10.0;
/// How long a touch on the side of the lyrics waits for a second one.
const TWICE: Duration = Duration::from_millis(300);
/// How long "+10 s" stays, and how long one more touch adds to it.
const HINT: f32 = 0.8;
/// Spotify's app reports its new place only after a moment.
const LATE: Duration = Duration::from_millis(1200);

#[derive(Default)]
pub(super) struct Seeking {
    /// Where the song was in the last frame.
    at: f32,
    /// A finger is on the bar.
    held: bool,
    /// The place chosen on the bar, and when the finger left it.
    chosen: Option<(f32, Option<Instant>)>,
    /// How far the knob has lifted off, 0..1.
    pub(super) lift: f32,
    /// A touch on this side of the lyrics, -1 or 1.
    first: Option<(Instant, f32)>,
    /// Seconds moved by double taps so far.
    hint: Option<(Instant, f32)>,
}

/// What the outer two buttons show.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Shuffle,
    Repeat(bool),
    /// 10 seconds back (-1) or forwards (1).
    Jump(f32),
}

impl Player {
    /// The place shown on the bar.
    pub(super) fn bar_time(&self) -> f32 {
        self.seeking.chosen.map_or(self.seeking.at, |c| c.0)
    }
    /// Another song plays, so the finger has nothing to move any more.
    pub(super) fn forget_seeking(&mut self) {
        self.seeking = Seeking { lift: self.seeking.lift, ..Seeking::default() };
    }
    /// The bar is thin, so touches near it count.
    pub(super) fn on_bar(&self, l: &Layout, x: f32, y: f32) -> bool {
        let (b, u) = (l.bar, l.u);
        self.track.duration > 1.0 && (y - b.y).abs() < u * 0.05 && x > b.x - u * 0.04 && x < b.x + b.w + u * 0.04
    }
    pub(super) fn bar_place(&self, l: &Layout, x: f32) -> f32 {
        ((x - l.bar.x) / l.bar.w).clamp(0.0, 1.0) * self.track.duration
    }

    pub(super) fn go(&mut self, to: f32) -> Tap {
        self.seeking.chosen = Some((to, Some(Instant::now())));
        self.transport(Tap::Seek(to))
    }
    /// Moves the song by this many seconds, never past its end.
    fn jump(&mut self, by: f32) -> Tap {
        let now = self.bar_time();
        let end = (self.track.duration - 1.0).max(now);
        self.go((now + by).clamp(0.0, end))
    }

    // ---- fingers ----

    /// Says whether the finger is on the song bar.
    pub(super) fn press_song(&mut self, x: f32, y: f32) -> bool {
        let l = super::layout(self.size.0, self.size.1);
        self.seeking.held = !self.starting() && !self.night.on && self.on_bar(&l, x, y);
        self.seeking.held
    }
    pub(super) fn drag_song(&mut self, x: f32) -> bool {
        if self.seeking.held {
            let l = super::layout(self.size.0, self.size.1);
            self.seeking.chosen = Some((self.bar_place(&l, x), None));
        }
        self.seeking.held
    }
    /// A finger that never moved has chosen nothing here; that is a tap.
    pub(super) fn release_song(&mut self, taken: bool) -> Option<Tap> {
        if !std::mem::take(&mut self.seeking.held) {
            return None;
        }
        let Some((to, None)) = self.seeking.chosen else { return None };
        if taken {
            self.seeking.chosen = None;
            return Some(Tap::Nothing);
        }
        Some(self.go(to))
    }

    pub(super) fn next_style(&mut self) {
        let all = Style::ALL;
        let i = all.iter().position(|s| *s == self.cfg.style).unwrap_or(0);
        self.cfg.style = all[(i + 1) % all.len()];
        self.cfg.save();
    }
    /// One touch changes the style; two on the left or right move the song.
    pub(super) fn tap_lyrics(&mut self, q: Rect, x: f32) -> Tap {
        let side = (((x - q.x) / q.w * 3.0).floor() - 1.0).clamp(-1.0, 1.0);
        if side == 0.0 || self.track.duration <= 1.0 {
            self.seeking.first = None;
            self.next_style();
            return Tap::Nothing;
        }
        let so_far = self.seeking.hint.filter(|h| h.1 * side > 0.0 && h.0.elapsed().as_secs_f32() < HINT).map(|h| h.1);
        let second = self.seeking.first.take().is_some_and(|f| f.1 == side && f.0.elapsed() < TWICE);
        if so_far.is_none() && !second {
            self.seeking.first = Some((Instant::now(), side));
            return Tap::Nothing;
        }
        self.seeking.hint = Some((Instant::now(), so_far.unwrap_or(0.0) + side * STEP));
        self.jump(side * STEP)
    }
    /// The buttons outside previous and next. Spotify's app can't be told to shuffle or repeat, so
    /// there they move the song.
    pub(super) fn tap_outer(&mut self, right: bool) -> Tap {
        if self.access != Access::Own {
            return if self.track.duration > 1.0 { self.jump(if right { STEP } else { -STEP }) } else { Tap::Nothing };
        }
        if right {
            self.music.next_repeat();
        } else {
            self.music.set_shuffle(!self.music.shuffle);
        }
        self.keep_modes();
        Tap::Nothing
    }
    pub(super) fn keep_modes(&mut self) {
        let now = (self.music.shuffle, self.music.repeat);
        if now != (self.cfg.shuffle, self.cfg.repeat) {
            (self.cfg.shuffle, self.cfg.repeat) = now;
            self.cfg.save();
        }
    }

    // ---- drawing ----

    /// Once a frame. Returns whether something here still changes.
    pub(super) fn step_seeking(&mut self, t: f32) -> bool {
        let s = &mut self.seeking;
        s.at = t;
        if let Some((to, Some(since))) = s.chosen {
            if since.elapsed() > LATE || (t - to).abs() < 1.0 {
                s.chosen = None;
            }
        }
        let to = matches!(s.chosen, Some((_, None))) as u8 as f32;
        s.lift += (to - s.lift) * 0.3;
        if (to - s.lift).abs() < 0.01 {
            s.lift = to;
        }
        s.hint = s.hint.filter(|h| h.0.elapsed().as_secs_f32() < HINT);
        let moving = s.chosen.is_some() || s.lift != to || s.hint.is_some() || s.first.is_some();
        if s.first.is_some_and(|f| f.0.elapsed() >= TWICE) {
            s.first = None;
            self.next_style();
        }
        moving
    }

    /// "+10 s" on the side that was touched.
    pub(super) fn hint(&mut self, l: &Layout) {
        let Some((since, by)) = self.seeking.hint else { return };
        let a = ((HINT - since.elapsed().as_secs_f32()) / 0.25).clamp(0.0, 1.0);
        let (q, u) = (l.lyrics, l.u);
        let (w, h, s) = (u * 0.2, u * 0.095, u * 0.042);
        let x = q.x + q.w * if by > 0.0 { 0.84 } else { 0.16 };
        let r = rect(x - w / 2.0, q.y + q.h / 2.0 - h / 2.0, w, h);
        let (ground, front) = if self.look.you { (self.look.pick, self.look.on_pick) } else { (self.look.bg, self.look.text) };
        self.p.fill(r, h / 2.0, ground, 0.85 * a);
        self.p.text(&format!("{by:+.0} s"), UI, x, r.y + h / 2.0 - s * LINE_H / 2.0, s, 600, Align::Center, front, a);
    }

    fn outer(&self, l: &Layout) -> [(Rect, Sign, bool); 2] {
        if self.access != Access::Own {
            return [(l.shuffle, Sign::Jump(-1.0), false), (l.repeat, Sign::Jump(1.0), false)];
        }
        let (on, m) = (self.music.shuffle, self.music.repeat);
        [(l.shuffle, Sign::Shuffle, on), (l.repeat, Sign::Repeat(m == Repeat::One), m != Repeat::Off)]
    }
    /// The colour on these buttons, for the ripple.
    pub(super) fn outer_inks(&self, l: &Layout) -> [(Rect, Rgb); 2] {
        self.outer(l).map(|(r, _, on)| (r, if on { self.look.on_main } else { self.look.text }))
    }
    pub(super) fn outer_buttons(&mut self, l: &Layout) {
        let k = self.look;
        for (r, sign, on) in self.outer(l) {
            let (x, y, half) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0);
            let ink = match (k.you, on) {
                (true, true) => k.on_main,
                (false, true) => k.accent,
                _ => k.text,
            };
            if k.you {
                let round = self.corner(r);
                self.p.fill(r, round, if on { k.main } else { k.high }, 1.0);
            }
            self.sign(sign, x, y, half * if k.you { 0.42 } else { 0.5 }, ink);
            if on {
                self.p.circle(x, y + half * 0.78, half * 0.065, ink, 1.0);
            }
        }
    }
    /// Drawn from lines, so every phone shows the same.
    fn sign(&mut self, sign: Sign, x: f32, y: f32, s: f32, c: Rgb) {
        let wide = s * 0.17;
        let mut path = |v: &[(f32, f32)]| {
            for p in v.windows(2) {
                self.p.line((x + p[0].0 * s, y + p[0].1 * s), (x + p[1].0 * s, y + p[1].1 * s), wide, c, 1.0);
            }
        };
        match sign {
            Sign::Shuffle => {
                for d in [1.0, -1.0] {
                    path(&[(-1.0, -0.55 * d), (-0.55, -0.55 * d), (0.35, 0.55 * d), (0.95, 0.55 * d)]);
                    path(&[(0.65, 0.25 * d), (0.95, 0.55 * d), (0.65, 0.85 * d)]);
                }
            }
            Sign::Repeat(one) => {
                for d in [1.0, -1.0] {
                    path(&[(-0.95 * d, -0.05 * d), (-0.95 * d, -0.3 * d), (-0.65 * d, -0.6 * d), (0.9 * d, -0.6 * d)]);
                    path(&[(0.6 * d, -0.9 * d), (0.9 * d, -0.6 * d), (0.6 * d, -0.3 * d)]);
                }
                if one {
                    let size = s * 0.85;
                    self.p.text("1", UI, x, y - size * LINE_H / 2.0, size, 700, Align::Center, c, 1.0);
                }
            }
            Sign::Jump(d) => {
                let round: Vec<(f32, f32)> = (0..=16)
                    .map(|i| {
                        let a = (50.0 + 310.0 * i as f32 / 16.0).to_radians();
                        (a.sin() * d, -a.cos())
                    })
                    .collect();
                path(&round);
                path(&[(-0.18 * d, -1.32), (0.14 * d, -1.0), (-0.18 * d, -0.68)]);
                let size = s * 0.82;
                self.p.text("10", UI, x, y - size * LINE_H / 2.0, size, 700, Align::Center, c, 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout;
    use super::super::tests::{SCREENS, player};
    use super::*;
    use crate::music::Item;

    fn mid(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
    fn own(w: f32, h: f32) -> Player {
        let mut p = player();
        p.size = (w, h);
        p.access = Access::Own;
        let song = |i: u32| Item { id: format!("s{i}"), title: format!("Song {i}"), duration: 200.0, ..Item::default() };
        p.music.play_list(&(0..6).map(song).collect::<Vec<_>>(), 0);
        p
    }

    #[test]
    fn a_finger_drags_the_song_bar() {
        for (w, h) in SCREENS {
            let mut p = player();
            p.frame(w, h, 20.0, true);
            let b = layout(w, h).bar;
            assert!(!p.press(b.x + b.w * 0.1, b.y));
            assert!(p.drag(b.x + b.w * 0.5, b.y - 300.0));
            // The bar follows the finger while the song goes on.
            assert!(p.frame(w, h, 21.0, true));
            assert!((p.bar_time() - 100.0).abs() < 0.5 && p.seeking.lift > 0.0);
            assert!(matches!(p.release(0.0, 0.0), Tap::Seek(t) if (t - 100.0).abs() < 0.5));
            // It waits there until the app has moved.
            p.frame(w, h, 21.1, true);
            assert!((p.bar_time() - 100.0).abs() < 0.5);
            p.frame(w, h, 100.2, true);
            assert_eq!(p.bar_time(), 100.2);
            // Android can take the finger away, which changes nothing.
            p.press(b.x + b.w * 0.1, b.y);
            p.drag(b.x + b.w * 0.9, b.y);
            assert_eq!(p.release(f32::NAN, f32::NAN), Tap::Nothing);
            assert_eq!(p.bar_time(), 100.2);
            // A song that ends under the finger takes the bar with it.
            p.press(b.x + b.w * 0.1, b.y);
            p.drag(b.x + b.w * 0.9, b.y);
            p.set_track(crate::lyrics::Track { title: "!".into(), artist: "!".into(), duration: 90.0, ..Default::default() }, None);
            assert!(!p.drag(b.x + b.w * 0.8, b.y));
            assert_eq!(p.release(0.0, 0.0), Tap::Nothing);
        }
    }

    #[test]
    fn two_touches_on_a_side_move_the_song() {
        for (w, h) in SCREENS {
            let mut p = player();
            p.frame(w, h, 50.0, true);
            let q = layout(w, h).lyrics;
            let (left, right, y) = (q.x + q.w * 0.1, q.x + q.w * 0.9, q.y + q.h * 0.6);
            let style = p.cfg.style;
            assert_eq!(p.tap(right, y), Tap::Nothing);
            assert_eq!(p.tap(right, y), Tap::Seek(60.0));
            // One more adds to it, even before the app has moved.
            assert_eq!(p.tap(right, y), Tap::Seek(70.0));
            p.frame(w, h, 70.0, true);
            assert!(p.p.texts.iter().any(|t| t == "+20 s"));
            assert_eq!(p.tap(left, y), Tap::Nothing);
            assert_eq!(p.tap(left, y), Tap::Seek(60.0));
            assert!(p.cfg.style == style);
            // A single one changes the style, a moment later.
            (p.seeking.hint, p.seeking.chosen) = (None, None);
            p.tap(left, y);
            assert!(p.frame(w, h, 60.0, false) && p.cfg.style == style);
            p.seeking.first.as_mut().unwrap().0 -= TWICE;
            p.frame(w, h, 60.0, false);
            assert!(p.cfg.style != style && p.seeking.first.is_none());
            // In the middle it does at once.
            let style = p.cfg.style;
            p.tap(q.x + q.w / 2.0, y);
            assert!(p.cfg.style != style);
        }
    }

    #[test]
    fn the_outer_buttons_shuffle_and_repeat_our_own_songs() {
        for (w, h) in SCREENS {
            let mut p = own(w, h);
            let l = layout(w, h);
            let ((sx, sy), (rx, ry)) = (mid(l.shuffle), mid(l.repeat));
            assert_eq!(p.tap(sx, sy), Tap::Nothing);
            assert!(p.music.shuffle && p.cfg.shuffle);
            for want in [Repeat::All, Repeat::One, Repeat::Off] {
                p.tap(rx, ry);
                assert!(p.music.repeat == want && p.cfg.repeat == want);
                // The painter remembers texts between pictures, so start with none.
                p.p = crate::painter::Painter::new(Box::new(|_, _| vec![0.5]));
                p.frame(w, h, 0.0, false);
                assert_eq!(p.p.texts.iter().any(|t| t == "1"), want == Repeat::One);
            }
            p.tap(sx, sy);
            assert!(!p.music.shuffle);
            assert_eq!(p.music.queue.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["s0", "s1", "s2", "s3", "s4", "s5"]);
        }
    }

    #[test]
    fn with_the_spotify_app_they_move_the_song() {
        let (w, h) = SCREENS[0];
        let mut p = player();
        p.frame(w, h, 5.0, true);
        let l = layout(w, h);
        let ((bx, by), (fx, fy)) = (mid(l.shuffle), mid(l.repeat));
        assert_eq!(p.tap(fx, fy), Tap::Seek(15.0));
        assert_eq!(p.tap(fx, fy), Tap::Seek(25.0));
        p.frame(w, h, 25.0, true);
        p.frame(w, h, 4.0, true);
        assert_eq!(p.tap(bx, by), Tap::Seek(0.0));
        p.frame(w, h, 0.0, true);
        p.frame(w, h, 198.0, true);
        assert_eq!(p.tap(fx, fy), Tap::Seek(199.0));
        assert!(!p.music.shuffle && p.music.repeat == Repeat::Off);
    }
}
