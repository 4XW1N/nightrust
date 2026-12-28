//! The colours of each design, shared by the PC and the phone, so every screen is drawn by the same code.
use crate::config::{Design, Edge, Palette, Rgb};

pub const BG: Rgb = Rgb(0.055, 0.051, 0.051);
/// A step above the background, for bars and quiet surfaces.
pub const RAISED: Rgb = Rgb(0.086, 0.080, 0.079);
/// Text on light buttons.
pub const INK: Rgb = Rgb(0.08, 0.05, 0.05);
pub const CARD: Rgb = Rgb(0.0, 0.0, 0.0);
pub const LINE: Rgb = Rgb(0.17, 0.16, 0.155);
pub const TEXT: Rgb = Rgb(0.90, 0.88, 0.85);
pub const MUTED: Rgb = Rgb(0.60, 0.575, 0.545);
/// The moon of the logo.
pub const MOON: Rgb = Rgb(0.96, 0.55, 0.60);

/// Steps of light along each side of the screen, enough for the narrowest one.
pub const EDGE_STEPS: usize = 48;

/// The light at `u` (0..1, clockwise around the screen) after `t` seconds: where its colour lies between
/// the two of the glow, and how bright it is. `level` is the loudness, 0..1.
pub fn edge_light(edge: Edge, u: f32, t: f32, level: f32) -> (f32, f32) {
    use std::f32::consts::TAU;
    let sine = |x: f32| 0.5 + 0.5 * (x * TAU).sin();
    // A soft stretch of light that goes around `speed` times a second.
    let run = |speed: f32, phase: f32, width: f32| {
        let x = (u - t * speed + phase).rem_euclid(1.0) - 0.5;
        (-(x / width).powi(4)).exp()
    };
    let slow = sine(u * 2.0 - t * 0.07);
    let (mix, on) = match edge {
        Edge::Chase => (slow, run(0.055, 0.0, 0.24).max(run(0.085, 0.45, 0.15) * 0.8)),
        Edge::Breathe => (sine(u - t * 0.05), 0.12 + 0.88 * sine(t * 0.2).powf(1.5)),
        Edge::Comet => {
            let comet = |phase: f32| {
                let behind = (t * 0.12 + phase - u).rem_euclid(1.0);
                (-behind * 9.0).exp().max((-((1.0 - behind) / 0.012).powi(2)).exp())
            };
            let (a, b) = (comet(0.0), comet(0.5));
            (b / (a + b), a.max(b))
        }
        Edge::Waves => (sine(u * 2.0 + t * 0.05), 0.06 + 0.94 * sine(u * 6.0 - t * 0.3).powi(2)),
        Edge::Sparkle => {
            const POINTS: f32 = 44.0;
            let (n, x) = ((u * POINTS).floor().rem_euclid(POINTS), (u * POINTS).rem_euclid(1.0));
            let odd = |k: f32| ((n * 12.9898 + k * 78.233).sin() * 43758.547).rem_euclid(1.0);
            let twinkle = sine(t * (0.18 + 0.3 * odd(1.0)) + odd(2.0)).powi(4);
            (odd(3.0), 0.08 + 0.92 * twinkle * (x * TAU / 2.0).sin().powi(2))
        }
        Edge::Cross => {
            let (a, b) = (run(0.07, 0.0, 0.13), run(-0.07, 0.0, 0.13));
            ((b + 0.001) / (a + b + 0.002), (a + b) * 0.7)
        }
    };
    (mix.clamp(0.0, 1.0), (on * (0.35 + level)).clamp(0.0, 1.0))
}

/// Moves the edge light with the music: brighter and quicker on every beat.
#[derive(Default)]
pub struct Pulse {
    time: f32,
    kick: f32,
    /// Eased loudness, away from the usual half.
    swing: f32,
}
impl Pulse {
    /// `loud` is the loudness, 0..1, if it is known, and `beat` the strength of a beat that came since the
    /// last call. Gives the time and level for `edge_light`.
    pub fn step(&mut self, dt: f32, loud: Option<f32>, beat: f32) -> (f32, f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.kick = (self.kick * (-dt * 5.0).exp()).max(beat.clamp(0.0, 1.0));
        let goal = loud.map_or(0.0, |l| l.clamp(0.0, 1.0) * 0.5 - 0.35);
        self.swing += (goal - self.swing) * (dt * 10.0).min(1.0);
        self.time += dt * (1.0 + 2.5 * self.kick);
        (self.time, (0.5 + self.swing + 0.5 * self.kick).clamp(0.0, 1.0))
    }
}

#[allow(dead_code)] // Each app uses most of them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    /// Material 3 Expressive.
    pub you: bool,
    /// Legacy: neither glass nor colours from the cover.
    pub flat: bool,
    pub bg: Rgb,
    pub raised: Rgb,
    pub high: Rgb,
    pub card: Rgb,
    pub line: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    /// Small marks and words in the colour of the cover.
    pub accent: Rgb,
    /// The most important button, and what is written on it.
    pub main: Rgb,
    pub on_main: Rgb,
    /// What is chosen, and what is written on it.
    pub pick: Rgb,
    pub on_pick: Rgb,
    pub moon: Rgb,
    pub clock: Rgb,
}
impl Look {
    pub fn of(design: Design, p: Palette) -> Look {
        match design {
            Design::Glass => Look::glass(p),
            Design::Expressive => Look::material(p),
            Design::Legacy => Look { flat: true, pick: LINE, on_pick: TEXT, ..Look::glass(p) },
        }
    }
    pub fn glass(p: Palette) -> Look {
        Look {
            you: false,
            flat: false,
            bg: BG,
            raised: RAISED,
            high: Rgb(0.2, 0.19, 0.185),
            card: CARD,
            line: LINE,
            text: TEXT,
            muted: MUTED,
            accent: p.lyric,
            main: TEXT,
            on_main: INK,
            pick: TEXT,
            on_pick: INK,
            moon: MOON,
            clock: Rgb(0.60, 0.575, 0.535),
        }
    }
    /// Material's dark scheme: each role has a fixed lightness, so text stays readable on any cover.
    pub fn material(p: Palette) -> Look {
        let (_, a, b) = lab(p.accent);
        let strong = a.hypot(b);
        let hue = b.atan2(a);
        // A grey cover gives a grey scheme.
        let k = (strong / 24.0).min(1.0);
        let main = strong.min(50.0);
        let t = |chroma: f32, light: f32| tone(hue, chroma, light);
        Look {
            you: true,
            flat: false,
            bg: t(8.0 * k, 6.0),
            raised: t(11.0 * k, 12.0),
            high: t(13.0 * k, 22.0),
            card: t(12.0 * k, 17.0),
            line: t(12.0 * k, 30.0),
            text: t(5.0 * k, 91.0),
            muted: t(10.0 * k, 78.0),
            accent: t(main, 80.0),
            main: t(main, 80.0),
            on_main: t(main, 20.0),
            pick: t(main.min(28.0), 30.0),
            on_pick: t(main.min(18.0), 90.0),
            moon: t(main, 80.0),
            clock: t(main.min(26.0), 76.0),
        }
    }
    pub fn mix(self, o: Look, k: f32) -> Look {
        Look {
            you: o.you,
            flat: o.flat,
            bg: self.bg.mix(o.bg, k),
            raised: self.raised.mix(o.raised, k),
            high: self.high.mix(o.high, k),
            card: self.card.mix(o.card, k),
            line: self.line.mix(o.line, k),
            text: self.text.mix(o.text, k),
            muted: self.muted.mix(o.muted, k),
            accent: self.accent.mix(o.accent, k),
            main: self.main.mix(o.main, k),
            on_main: self.on_main.mix(o.on_main, k),
            pick: self.pick.mix(o.pick, k),
            on_pick: self.on_pick.mix(o.on_pick, k),
            moon: self.moon.mix(o.moon, k),
            clock: self.clock.mix(o.clock, k),
        }
    }
}

const WHITE_POINT: [f32; 3] = [0.95047, 1.0, 1.08883];

/// Lightness 0..100 and the two colour axes of CIE Lab.
pub fn lab(c: Rgb) -> (f32, f32, f32) {
    let l = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let (r, g, b) = (l(c.0), l(c.1), l(c.2));
    let f = |v: f32| if v > 0.008856 { v.cbrt() } else { 7.787 * v + 16.0 / 116.0 };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / WHITE_POINT[0]);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / WHITE_POINT[2]);
    (116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z))
}
/// The colour of this hue and lightness, as strong as asked or as a screen can show.
fn tone(hue: f32, chroma: f32, light: f32) -> Rgb {
    let make = |c: f32| {
        let y = (light + 16.0) / 116.0;
        let f = |v: f32| if v > 0.20689 { v * v * v } else { (v - 16.0 / 116.0) / 7.787 };
        let x = f(y + c * hue.cos() / 500.0) * WHITE_POINT[0];
        let z = f(y - c * hue.sin() / 200.0) * WHITE_POINT[2];
        let y = f(y);
        [3.2406 * x - 1.5372 * y - 0.4986 * z, -0.9689 * x + 1.8758 * y + 0.0415 * z, 0.0557 * x - 0.2040 * y + 1.0570 * z]
    };
    let mut c = chroma;
    while c > 0.5 && make(c).iter().any(|v| !(-0.0005..=1.0005).contains(v)) {
        c -= 0.5;
    }
    let g = |v: f32| if v <= 0.0031308 { 12.92 * v.max(0.0) } else { (1.055 * v.powf(1.0 / 2.4) - 0.055).min(1.0) };
    let [r, gr, b] = make(c);
    Rgb(g(r), g(gr), g(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beats_brighten_and_hurry_the_light() {
        let mut p = Pulse::default();
        for _ in 0..200 {
            p.step(0.016, None, 0.0);
        }
        let (t, calm) = p.step(0.016, None, 0.0);
        // Without sound to follow it is the steady light of the previews.
        assert!((calm - 0.5).abs() < 0.001);
        let (hurried, bright) = p.step(0.016, None, 1.0);
        assert!(bright > 0.95 && hurried - t > 0.05);
        for _ in 0..120 {
            p.step(0.016, None, 0.0);
        }
        assert!(p.step(0.016, None, 0.0).1 < 0.51);
        let mut quiet = Pulse::default();
        for _ in 0..200 {
            quiet.step(0.016, Some(0.0), 0.0);
        }
        assert!(quiet.step(0.016, Some(0.0), 0.0).1 < 0.2);
    }

    #[test]
    fn every_edge_light_moves_without_a_seam() {
        for e in Edge::ALL {
            let mut brightest = 0.0f32;
            for t in 0..400 {
                let t = t as f32 * 0.13;
                for u in 0..200 {
                    let (mix, on) = edge_light(e, u as f32 / 200.0, t, 1.0);
                    assert!((0.0..=1.0).contains(&mix) && (0.0..=1.0).contains(&on), "{e:?}: {mix} {on}");
                    brightest = brightest.max(on);
                }
                let (a, b) = (edge_light(e, 0.0, t, 0.5).1, edge_light(e, 0.99999, t, 0.5).1);
                assert!((a - b).abs() < 0.02, "{e:?} breaks at the corner: {a} {b}");
            }
            assert!(brightest > 0.8, "{e:?} stays dark: {brightest}");
            assert!((0..50).any(|u| edge_light(e, u as f32 / 50.0, 0.0, 0.5) != edge_light(e, u as f32 / 50.0, 2.0, 0.5)));
        }
    }
}
