//! Movement for the interface: every control asks for the value it wants and gets one on its way there.
//! Small things spring, large things glide, colours only fade. With `on` unset everything is there at once.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq)]
pub enum Feel {
    /// Colours and highlights, 0..1.
    Fade,
    /// Parts that open and close, 0..1.
    Open,
    /// Buttons and knobs, 0..1, a little past the mark and back.
    Snappy,
    /// Distances in pixels, without overshoot.
    Glide,
    /// The front and back edge of a drop that travels, in pixels: it stretches, then gathers itself.
    Lead,
    Trail,
}

struct Value {
    x: f32,
    v: f32,
    from: f32,
    to: f32,
    t: f32,
    seen: u64,
}

#[derive(Default)]
pub struct Motion {
    pub on: bool,
    /// Something is still moving, so another frame is wanted soon.
    pub busy: bool,
    last: Option<Instant>,
    dt: f32,
    /// Seconds of movement so far, for what never rests.
    clock: f32,
    frame: u64,
    values: HashMap<u64, Value>,
    timers: HashMap<u64, (f32, u64)>,
}

/// How long `age` counts before it rests.
const AGE: f32 = 0.7;

pub fn key(of: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

impl Motion {
    pub fn begin(&mut self) {
        let dt = self.last.replace(Instant::now()).map_or(0.0, |t| t.elapsed().as_secs_f32());
        // After a rest the time since the last frame says nothing about the movement starting now.
        self.step(if self.busy { dt.min(0.1) } else { dt.min(1.0 / 60.0) });
    }
    fn step(&mut self, dt: f32) {
        (self.dt, self.busy) = (dt, false);
        self.clock = (self.clock + dt) % 3600.0;
        let last = self.frame;
        self.values.retain(|_, v| v.seen == last);
        self.timers.retain(|_, t| t.1 == last);
        self.frame += 1;
    }

    /// The value for `key` on its way to `to`. One not drawn in the previous frame starts there.
    pub fn to(&mut self, key: u64, to: f32, feel: Feel) -> f32 {
        if !self.on {
            return to;
        }
        let (dt, seen) = (self.dt, self.frame);
        let v = self.values.entry(key).or_insert(Value { x: to, v: 0.0, from: to, to, t: 1.0, seen });
        v.seen = seen;
        if v.to != to {
            (v.from, v.to, v.t) = (v.x, to, 0.0);
        }
        if v.x == to && v.v == 0.0 {
            return to;
        }
        let (stiffness, damping, near, slow) = match feel {
            Feel::Fade | Feel::Open => {
                v.t = (v.t + dt / if feel == Feel::Fade { 0.15 } else { 0.3 }).min(1.0);
                v.x = if v.t >= 1.0 { to } else { v.from + (to - v.from) * ease_out(v.t) };
                self.busy |= v.x != to;
                return v.x;
            }
            Feel::Snappy => (320.0, 20.0, 0.001, 0.01),
            Feel::Glide => (420.0, 36.0, 0.1, 2.0),
            Feel::Lead => (520.0, 34.0, 0.1, 2.0),
            Feel::Trail => (230.0, 25.0, 0.1, 2.0),
        };
        let steps = (dt * 240.0).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            v.v += ((to - v.x) * stiffness - v.v * damping) * h;
            v.x += v.v * h;
        }
        if (v.x - to).abs() < near && v.v.abs() < slow {
            (v.x, v.v) = (to, 0.0);
        } else {
            self.busy = true;
        }
        v.x
    }

    /// The time for something that keeps moving while it is drawn.
    #[allow(dead_code)] // Not used by the setup.
    pub fn flow(&mut self) -> f32 {
        self.busy |= self.on;
        self.clock
    }

    /// Where a value is now, before asking for another place.
    pub fn at(&self, key: u64) -> Option<f32> {
        self.values.get(&key).filter(|_| self.on).map(|v| v.x)
    }

    /// Seconds since `key` was first drawn, for things that come in.
    pub fn age(&mut self, key: u64) -> f32 {
        if !self.on {
            return AGE;
        }
        let t = self.timers.entry(key).or_insert((-self.dt, 0));
        *t = ((t.0 + self.dt).min(AGE), self.frame);
        self.busy |= t.0 < AGE;
        t.0
    }
}

/// Whether Windows itself is set to show animations.
pub fn wanted_by_windows() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default());
    }
    on.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_arrives_and_rests() {
        for (feel, to, past) in [(Feel::Fade, 1.0, false), (Feel::Open, 1.0, false), (Feel::Snappy, 1.0, true), (Feel::Glide, 300.0, false), (Feel::Lead, 300.0, true), (Feel::Trail, 300.0, true)] {
            // Also at the few frames a second of a busy computer.
            for dt in [1.0 / 144.0, 1.0 / 60.0, 0.1] {
                let mut m = Motion { on: true, ..Motion::default() };
                m.step(dt);
                assert_eq!(m.to(1, 0.0, feel), 0.0);
                assert!(!m.busy);
                let (mut most, mut time) = (0.0_f32, 0.0);
                loop {
                    m.step(dt);
                    let x = m.to(1, to, feel);
                    most = most.max(x);
                    time += dt;
                    assert!(time < 1.2, "still moving at {x}");
                    if !m.busy {
                        assert_eq!(x, to);
                        break;
                    }
                }
                assert!(most <= to * if past { 1.25 } else { 1.005 }, "{most}");
            }
        }
    }

    #[test]
    fn without_animations_nothing_moves() {
        let mut m = Motion::default();
        m.begin();
        m.to(1, 0.0, Feel::Snappy);
        assert_eq!(m.to(1, 1.0, Feel::Snappy), 1.0);
        assert!(m.age(2) >= AGE && !m.busy);
    }

    #[test]
    fn what_was_not_drawn_starts_afresh() {
        let mut m = Motion { on: true, ..Motion::default() };
        m.step(0.1);
        m.to(1, 0.0, Feel::Glide);
        m.age(2);
        m.step(0.1);
        m.step(0.1);
        assert_eq!(m.to(1, 50.0, Feel::Glide), 50.0);
        assert_eq!(m.age(2), 0.0);
    }
}
