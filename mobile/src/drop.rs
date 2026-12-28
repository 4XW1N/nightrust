//! Movement of the glass: springs, and the drop that slides between the tabs.
use crate::painter::{Rect, rect};

#[derive(Clone, Copy, Default)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}
impl Spring {
    pub fn at(x: f32) -> Spring {
        Spring { x, v: 0.0 }
    }
    /// Moves towards `to` and returns whether it still moves. `near` is a distance nobody sees.
    pub fn step(&mut self, to: f32, stiffness: f32, damping: f32, near: f32, dt: f32) -> bool {
        let n = (dt * 240.0).ceil().max(1.0);
        let h = dt / n;
        for _ in 0..n as u32 {
            self.v += ((to - self.x) * stiffness - self.v * damping) * h;
            self.x += self.v * h;
        }
        if (self.x - to).abs() < near && self.v.abs() < near * 20.0 {
            *self = Spring::at(to);
            return false;
        }
        true
    }
}

/// The highlight of the chosen tab. Its front edge runs ahead and its back edge follows, so it
/// stretches on the way; it lifts off as clear glass and settles as a solid pill.
#[derive(Default)]
pub struct Drop {
    left: Spring,
    right: Spring,
    lift: Spring,
    shown: bool,
    /// Where a finger holds it, and whether that finger has moved.
    pub hold: Option<(f32, bool)>,
}
impl Drop {
    pub fn hide(&mut self) {
        *self = Drop::default();
    }
    /// The finger that drags it.
    pub fn finger(&self) -> Option<f32> {
        self.hold.filter(|h| h.1).map(|h| h.0)
    }
    /// Moves towards the place `q`. Returns whether it still moves.
    pub fn step(&mut self, q: Rect, u: f32, dt: f32) -> bool {
        let (l, r) = (q.x, q.x + q.w);
        if !self.shown {
            (self.left, self.right, self.lift, self.shown) = (Spring::at(l), Spring::at(r), Spring::at(0.0), true);
        }
        let ahead = l + r > self.left.x + self.right.x;
        let (front, back) = ((520.0, 34.0), (230.0, 25.0));
        let (a, b) = if ahead { (back, front) } else { (front, back) };
        let near = u * 0.0005;
        let mut moving = self.left.step(l, a.0, a.1, near, dt);
        moving |= self.right.step(r, b.0, b.1, near, dt);
        let away = (self.left.x - l).abs() + (self.right.x - r).abs();
        let up = self.finger().is_some() || away > u * 0.04;
        moving | self.lift.step(up as u8 as f32, 320.0, 26.0, 0.002, dt)
    }
    /// How far it has lifted off, 0..1.
    pub fn lifted(&self) -> f32 {
        self.lift.x.clamp(0.0, 1.0)
    }
    /// Its shape now, for a tab as wide and high as `q`.
    pub fn shape(&self, q: Rect, u: f32) -> Rect {
        let grow = self.lift.x * u * 0.014;
        let w = (self.right.x - self.left.x).max(q.h * 0.8);
        // Longer means thinner, as with a real drop.
        let thin = q.h * 0.16 * (w / q.w - 1.0).clamp(0.0, 1.0);
        let mid = (self.left.x + self.right.x) / 2.0;
        let h = q.h - thin + 2.0 * grow;
        rect(mid - w / 2.0 - grow, q.y + (q.h - h) / 2.0, w + 2.0 * grow, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drop_stretches_arrives_and_rests() {
        for dt in [1.0 / 120.0, 1.0 / 60.0, 0.05] {
            for (from, to) in [(40.0, 600.0), (600.0, 40.0)] {
                let (a, b) = (rect(from, 100.0, 150.0, 80.0), rect(to, 100.0, 200.0, 80.0));
                let mut d = Drop::default();
                assert!(!d.step(a, 1080.0, dt));
                assert_eq!(d.shape(a, 1080.0).x, a.x);
                let (mut widest, mut time) = (0.0_f32, 0.0);
                while d.step(b, 1080.0, dt) {
                    let s = d.shape(b, 1080.0);
                    widest = widest.max(s.w);
                    time += dt;
                    assert!(s.x > 0.0 && s.x + s.w < 860.0, "far past the mark: {} {}", s.x, s.w);
                    assert!(time < 1.5, "never rests");
                }
                assert!(widest > 260.0, "did not stretch: {widest}");
                let s = d.shape(b, 1080.0);
                assert_eq!((s.x, s.w, s.h, d.lifted()), (b.x, b.w, b.h, 0.0));
            }
        }
    }
}
