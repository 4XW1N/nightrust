//! The logo reveal of a launch: a white disc closes in, a second circle cuts it into the moon, the moon makes
//! room for "Nightline". Then its colour spreads over it while "line" gives way to "Rust". Both apps draw it from here; how it gives way to the interface is up to them.
use crate::config::Rgb;
use crate::look::MOON;
use crate::painter::{LINE_H, Painter};
use std::time::Instant;

/// Seconds the reveal takes, and from when on the logo stands still and gives way to the interface.
pub const TIME: f32 = 3.05;
pub const HANDOVER: f32 = 2.55;
pub const NAME: &str = "NightRust";
/// What the name says first, and how many letters of it stay.
const FIRST: &str = "Nightline";
const STAYS: usize = 5;
/// Where the name starts, in font sizes: the moon is one wide.
pub const GAP: f32 = 1.3;
/// What the moon is cut with, in moon radii: how far right, how far up, how large.
const BITE: (f32, f32, f32) = (0.41, 0.38, 0.84);

/// A slow start of the app must not swallow the reveal, so no picture moves it on by more than this.
const STEP: f32 = 0.05;

fn part(t: f32, from: f32, time: f32) -> f32 {
    ((t - from) / time).clamp(0.0, 1.0)
}
fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}
fn out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}
fn both(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

/// How far the interface has taken over.
pub fn handover(t: f32) -> f32 {
    both(part(t, HANDOVER, TIME - HANDOVER))
}

/// The moon in font sizes, from the left end of the finished logo. `far` is the disc's first radius.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Moon {
    x: f32,
    r: f32,
    /// The circle that cuts it, in moon radii.
    bite: (f32, f32),
}
fn moon(t: f32, whole: f32, far: f32) -> Moon {
    let aside = both(part(t, 0.85, 0.5));
    let r = mix(far, mix(0.95, 0.5, aside), out(part(t, 0.0, 0.6)));
    let cut = out(part(t, 0.45, 0.45));
    // It turns as it is cut, a little too far, and settles.
    let turn = -0.8 * (1.0 - cut) + 0.14 * (part(t, 0.7, 0.55) * std::f32::consts::PI).sin();
    let (x, y) = (mix(2.6, BITE.0, cut), -mix(1.5, BITE.1, cut));
    let (sin, cos) = turn.sin_cos();
    Moon { x: mix(whole / 2.0, 0.5, aside), r, bite: (x * cos - y * sin, x * sin + y * cos) }
}

/// Where the name starts: it comes out from behind the edge of the moon, never across it.
fn name(m: Moon) -> f32 {
    m.x + m.r + GAP - 1.0
}

/// How visible letter `i` is, and how far right of its place it stands, in font sizes.
fn letter(t: f32, i: usize) -> (f32, f32) {
    let k = both(part(t, 0.9 + i as f32 * 0.03, 0.36));
    (k, i as f32 * 0.22 * (1.0 - out(part(t, 0.85, 0.65))))
}

/// How far the colour has taken over the white moon, once everything else has come to rest.
fn taken(t: f32) -> f32 {
    both(part(t, 1.5, 0.85))
}

/// The disc of colour on the moon, in moon radii: how far right, how far down, how large. It grows from the
/// side away from the bite and always touches the moon's edge from inside, so it never leaves it.
fn colour(k: f32) -> (f32, f32, f32) {
    let far = BITE.0.hypot(BITE.1);
    (-BITE.0 / far * (1.0 - k), BITE.1 / far * (1.0 - k), k)
}

/// How much the logo's width has gone from the first name's to the last one's.
fn swapped(t: f32) -> f32 {
    both(part(t, 1.55, 0.6))
}
/// How far letter `i` after the ones that stay has left, how far the new one has come, and how far that one
/// has cooled from the moon's colour to the text's.
fn change(t: f32, i: usize) -> (f32, f32, f32) {
    let i = i as f32;
    (both(part(t, 1.55 + i * 0.05, 0.3)), out(part(t, 1.7 + i * 0.06, 0.4)), both(part(t, 2.05 + i * 0.05, 0.3)))
}

/// The logo on black, centred at (x, y), with a name of `size` pixels. `far` is the disc's first radius in pixels.
pub fn logo(p: &mut Painter, x: f32, y: f32, size: f32, far: f32, t: f32, text: Rgb) {
    let (first, run) = (p.run(FIRST), p.run(NAME));
    let whole = GAP + mix(first.w, run.w, swapped(t));
    let left = x - whole * size / 2.0;
    let m = moon(t, whole, far / size);
    let (mx, r) = (left + m.x * size, m.r * size);
    let k = taken(t);
    // The last thin rim turns by itself, so no white edge is left around the colour.
    p.circle(mx, y, r, Rgb::WHITE.mix(MOON, both(part(k, 0.75, 0.25))), 1.0);
    if k > 0.0 {
        let c = colour(k);
        p.circle(mx + c.0 * r, y + c.1 * r, c.2 * r, MOON, 1.0);
    }
    if t > 0.45 {
        p.circle(mx + m.bite.0 * r, y + m.bite.1 * r, BITE.2 * r, Rgb::BLACK, 1.0);
    }
    let (at, top) = (name(m), y - size * LINE_H / 2.0);
    for (i, g) in first.glyphs.iter().enumerate() {
        let (k, away) = letter(t, i);
        let gone = if i < STAYS { 0.0 } else { change(t, i - STAYS).0 };
        let seen = k * (1.0 - gone);
        p.glyph(&g.text, false, left + (at + g.x + away) * size, top + gone * size * 0.35, size, 1.0, 1.0 - seen, text, seen);
    }
    for (i, g) in run.glyphs.iter().skip(STAYS).enumerate() {
        let (_, come, cool) = change(t, i);
        p.glyph(&g.text, false, left + (at + g.x) * size, top - (1.0 - come) * size * 0.35, size, 1.0, 1.0 - come, MOON.mix(text, cool), come);
    }
}

/// Where a reveal is. It plays once: at a launch that shows the interface, with movement allowed.
pub struct Reveal {
    t: f32,
    last: Instant,
}
impl Reveal {
    pub fn new() -> Reveal {
        Reveal { t: 0.0, last: Instant::now() }
    }
    /// The time in it now, or None once it is over.
    pub fn step(&mut self) -> Option<f32> {
        let was = std::mem::replace(&mut self.last, Instant::now());
        self.on((self.last - was).as_secs_f32())
    }
    fn on(&mut self, dt: f32) -> Option<f32> {
        self.t += dt.min(STEP);
        Some(self.t).filter(|t| *t < TIME)
    }
}

/// Whether this launch plays it. `forced` is for trying it out where Windows keeps movement off.
pub fn wanted(hidden: bool, app: bool, system: bool, forced: bool) -> bool {
    !hidden && (forced || app && system)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: f32 = 6.0;

    #[test]
    fn the_disc_closes_in_and_becomes_the_moon() {
        let first = moon(0.0, WHOLE, 9.0);
        assert_eq!((first.x, first.r), (WHOLE / 2.0, 9.0));
        // The bite starts clear of the disc, so nothing jumps when it is first drawn.
        let b = moon(0.45, WHOLE, 9.0).bite;
        assert!(b.0.hypot(b.1) > 1.0 + BITE.2);
        let mut r = f32::MAX;
        for i in 0..=220 {
            let m = moon(i as f32 / 100.0, WHOLE, 9.0);
            assert!(m.r <= r + 1e-4 && m.r >= 0.4999, "{i}: {m:?}");
            r = m.r;
        }
    }

    #[test]
    fn nothing_jumps() {
        for i in 0..440 {
            let (a, b) = (moon(i as f32 / 200.0, WHOLE, 9.0), moon((i + 1) as f32 / 200.0, WHOLE, 9.0));
            let far = (a.x - b.x).abs().max((a.r - b.r).abs()).max((a.bite.0 - b.bite.0).abs()).max((a.bite.1 - b.bite.1).abs());
            assert!(far < 0.25, "{i}: {a:?} {b:?}");
        }
    }

    #[test]
    fn the_logo_stands_still_before_it_gives_way() {
        for t in [1.5, HANDOVER, TIME] {
            let m = moon(t, WHOLE, 9.0);
            assert!((name(m) - GAP).abs() < 1e-3);
            assert!((m.x - 0.5).abs() < 1e-3 && (m.r - 0.5).abs() < 1e-3, "{t}");
            assert!((m.bite.0 - BITE.0).abs() < 1e-3 && (m.bite.1 + BITE.1).abs() < 1e-3, "{t}");
            for i in 0..NAME.len() {
                let (k, away) = letter(t, i);
                assert!(k > 0.999 && away < 1e-3, "{t} {i}");
            }
        }
        assert_eq!((letter(0.85, 0).0, handover(HANDOVER), handover(TIME)), (0.0, 0.0, 1.0));
    }

    #[test]
    fn the_colour_takes_over_a_finished_white_moon() {
        // White until the name stands, all colour before the interface comes.
        assert!((0..=150).all(|i| taken(i as f32 / 100.0) == 0.0));
        assert_eq!(taken(HANDOVER), 1.0);
        let mut last = 0.0;
        for i in 0..=100 {
            let k = i as f32 / 100.0;
            let c = colour(k);
            assert!(c.0.hypot(c.1) + c.2 <= 1.0001, "{k}: leaves the moon");
            assert!(c.2 >= last);
            last = c.2;
        }
        assert_eq!(colour(1.0), (0.0, 0.0, 1.0));
    }

    #[test]
    fn line_gives_way_to_rust() {
        assert_eq!(FIRST[..STAYS], NAME[..STAYS]);
        for i in 0..FIRST.len() - STAYS {
            // Nothing changes before the first name can be read, and all is done when the interface comes.
            assert_eq!(change(1.5, i), (0.0, 0.0, 0.0));
            assert_eq!(change(HANDOVER, i), (1.0, 1.0, 1.0));
        }
        assert_eq!((swapped(1.5), swapped(HANDOVER)), (0.0, 1.0));
    }

    #[test]
    fn the_letters_come_one_after_another() {
        for t in [1.0, 1.1, 1.2] {
            for i in 1..NAME.len() {
                assert!(letter(t, i).0 <= letter(t, i - 1).0);
            }
        }
    }

    #[test]
    fn it_ends_and_a_slow_start_does_not_swallow_it() {
        let mut r = Reveal::new();
        assert!(r.on(5.0).is_some_and(|t| t <= STEP));
        let mut n = 0;
        while r.on(1.0 / 60.0).is_some() {
            n += 1;
        }
        assert!((176..=184).contains(&n), "{n}");
        assert!(r.on(0.0).is_none());
    }

    #[test]
    fn it_plays_only_at_a_launch_that_may_move() {
        assert!(wanted(false, true, true, false));
        assert!(!wanted(true, true, true, false), "started hidden");
        assert!(!wanted(false, false, true, false), "movement off in the app");
        assert!(!wanted(false, true, false, false), "movement off in the system");
        assert!(wanted(false, true, false, true) && !wanted(true, true, true, true));
    }
}
