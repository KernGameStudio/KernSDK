//! Steering by tilting the band, with the feel of the toy box in the demo: the
//! tilt is a force, not a place, so things gather speed and glide on. Optional.
//!
//! Ask for a sample every 20 ms, hand each one to `Tilt::feel`, and call
//! `Tilt::level` when play starts: however the arm is held then is straight.

/// The smallest tilt that counts, in g. A band at rest on an arm shakes less.
const STILL: f32 = 0.025;
/// Of the way to a new sample. At 20 ms a sample it follows within 0.1 s, and
/// taps on the glass do not come through.
const FOLLOW: f32 = 0.35;

/// Which way is down on the glass, from where it was at `level`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tilt {
    down: [f32; 2],
    zero: [f32; 2],
    seen: bool,
    waits: bool,
}
impl Tilt {
    pub const fn new() -> Self {
        Self { down: [0.0; 2], zero: [0.0; 2], seen: false, waits: true }
    }
    /// One sample in mm/s², as `Event::Accel` brings it. `sideways` is for a
    /// picture that lies on its side, as `graphics::turned` has it.
    pub fn feel(&mut self, x: i32, y: i32, sideways: bool) {
        let (x, y) = (x as f32 / 9807.0, y as f32 / 9807.0);
        let to = if sideways { [-y, -x] } else { [-x, y] };
        if !self.seen {
            (self.down, self.seen) = (to, true);
        }
        for (now, to) in self.down.iter_mut().zip(to) {
            // A knock is no tilt.
            *now += (to.clamp(-1.0, 1.0) - *now) * FOLLOW;
        }
        if self.waits {
            (self.zero, self.waits) = (self.down, false);
        }
    }
    /// How the band is held now is straight: at the start and after a pause.
    /// Without a sample so far, the first one is.
    pub fn level(&mut self) {
        (self.zero, self.waits) = (self.down, !self.seen);
    }
    /// The band has a sensor and it has spoken.
    pub fn works(&self) -> bool {
        self.seen
    }
    /// Filtered gravity along the picture's right and down axes, in g.
    pub fn down(&self) -> [f32; 2] {
        self.down
    }
    /// Right and down on the picture, each -1 to 1. `full` is the tilt in g that
    /// is as much as there is: 0.35 is 20 degrees. Starts softly from 0.
    pub fn pull(&self, full: f32) -> [f32; 2] {
        let one = |i: usize| {
            let v = self.down[i] - self.zero[i];
            let far = (v.abs() - STILL).max(0.0) / (full - STILL).max(0.01);
            if v < 0.0 { -far.min(1.0) } else { far.min(1.0) }
        };
        [one(0), one(1)]
    }
}

/// One direction of something that glides: pushed by a tilt, a stick or a
/// current, held back by the water or the air.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glide {
    pub at: f32,
    pub speed: f32,
}
impl Glide {
    pub const fn new(at: f32) -> Self {
        Self { at, speed: 0.0 }
    }
    /// `push` is the speed it would reach, and `grip` how fast it takes it on:
    /// 3 a second is ice, 8 is a boat, 15 is a cursor. `dt` in seconds.
    pub fn step(&mut self, push: f32, grip: f32, dt: f32) {
        // Short steps: the same path whatever the frame rate.
        let mut left = dt.clamp(0.0, 0.2);
        while left > 0.0001 {
            let dt = left.min(0.01);
            let k = grip * dt;
            self.speed = (self.speed + push * k) / (1.0 + k);
            self.at += self.speed * dt;
            left -= dt;
        }
    }
    /// Stays between two walls, and bounces off with this much of its speed.
    pub fn keep(&mut self, low: f32, high: f32, bounce: f32) -> bool {
        let to = self.at.clamp(low, high);
        let hit = to != self.at;
        if hit && (self.at - to) * self.speed > 0.0 {
            self.speed *= -bounce;
        }
        self.at = to;
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const G: i32 = 9807;
    #[test]
    fn straight_is_how_it_is_held() {
        let mut t = Tilt::new();
        assert_eq!((t.works(), t.pull(0.35)), (false, [0.0; 2]));
        // Held at 45 degrees, as one looks at a wrist.
        for _ in 0..20 {
            t.feel(100, G * 7 / 10, false);
        }
        assert_eq!(t.pull(0.35), [0.0; 2]);
        // The right side goes down: x falls.
        for _ in 0..8 {
            t.feel(-G / 5, G * 7 / 10, false);
        }
        let [x, y] = t.pull(0.35);
        assert!(x > 0.5 && x < 0.7 && y == 0.0, "{x} {y}");
        t.level();
        assert_eq!(t.pull(0.35), [0.0; 2]);
    }
    #[test]
    fn a_picture_on_its_side() {
        let mut t = Tilt::new();
        t.feel(0, 0, true);
        for _ in 0..20 {
            t.feel(0, -G / 2, true);
        }
        assert_eq!(t.pull(0.35), [1.0, 0.0]);
        for _ in 0..30 {
            t.feel(-G / 2, 0, true);
        }
        assert_eq!(t.pull(0.35), [0.0, 1.0]);
    }
    #[test]
    fn it_glides_the_same_at_any_rate() {
        let run = |ms: usize| {
            let mut g = Glide::new(0.0);
            for i in 0..1200 / ms {
                g.step(if i * ms < 600 { 200.0 } else { 0.0 }, 6.0, ms as f32 / 1000.0);
            }
            g
        };
        let (fine, coarse) = (run(10), run(50));
        assert!((fine.at - coarse.at).abs() < 6.0, "{fine:?} {coarse:?}");
        assert!(fine.at > 100.0 && fine.speed > 0.0 && fine.speed < 20.0);
        let mut g = Glide { at: 9.0, speed: 100.0 };
        g.step(100.0, 6.0, 0.02);
        assert!(g.keep(0.0, 10.0, 0.3) && g.at == 10.0 && (g.speed + 30.0).abs() < 0.01, "{g:?}");
    }
}
