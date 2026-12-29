//! Motion for transitions: a clock, easing curves and an entrance. Optional.
//! Progress is 16.16 fixed point, 0 to `ONE`.
use crate::graphics::{Frame, ONE};

/// Counts up from the moment a transition starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub ms: i32,
}
impl Clock {
    pub const fn new() -> Self {
        Self { ms: 0 }
    }
    /// One that has run out: everything is in its place.
    pub const fn over() -> Self {
        Self { ms: 1 << 20 }
    }
    pub fn restart(&mut self) {
        self.ms = 0;
    }
    /// A long frame, such as the first one after loading, skips nothing.
    pub fn step(&mut self, dt: i32) {
        self.ms = (self.ms + dt.clamp(0, 50)).min(1 << 20);
    }
    /// How much of `length` ms has passed, `delay` ms after the start.
    pub fn part(&self, delay: i32, length: i32) -> i32 {
        let ms = (self.ms - delay).clamp(0, length.max(1));
        (ms as i64 * ONE as i64 / length.max(1) as i64) as i32
    }
}

fn mul(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 16) as i32
}
/// From `a` to `b`.
pub fn mix(a: i32, b: i32, t: i32) -> i32 {
    a + (((b - a) as i64 * t as i64 + (ONE / 2) as i64) >> 16) as i32
}
/// Slow at first: for what leaves.
pub fn ease_in(t: i32) -> i32 {
    mul(mul(t, t), t)
}
/// Slow at the end: for what arrives.
pub fn ease_out(t: i32) -> i32 {
    ONE - ease_in(ONE - t)
}
/// Slow at both ends: for what moves from one place to another.
pub fn ease_in_out(t: i32) -> i32 {
    mul(mul(t, t), 3 * ONE - 2 * t)
}
/// Arrives a little too far and comes back.
pub fn spring(t: i32) -> i32 {
    let u = t - ONE;
    let uu = mul(u, u);
    // 2.4 u^3 + 1.4 u^2 + 1
    ONE + mul(mul(uu, u), 157286) + mul(uu, 91750)
}
/// What is drawn next comes in from `(x, y)` away and fades in. At `t` = `ONE`
/// it is in its place. End the group with `c.group(0, 0, 255)`.
pub fn enter(c: &mut Frame, t: i32, x: i32, y: i32) {
    let left = ONE - ease_out(t);
    c.group(mix(0, x, left), mix(0, y, left), mix(0, 255, t) as u8);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curves_start_and_end_exactly() {
        for curve in [ease_in, ease_out, ease_in_out, spring] {
            assert!(curve(0).abs() <= 2);
            assert_eq!(curve(ONE), ONE);
        }
        assert!((0..=64).any(|i| spring(i * ONE / 64) > ONE + ONE / 50));
        assert!((0..=64).all(|i| spring(i * ONE / 64) < ONE + ONE / 8));
    }
    #[test]
    fn a_clock_waits_and_stops() {
        let mut clock = Clock::new();
        clock.step(5000);
        assert_eq!((clock.ms, clock.part(50, 100), clock.part(0, 100)), (50, 0, ONE / 2));
        assert_eq!(Clock::over().part(400, 300), ONE);
        assert_eq!((mix(10, 20, 0), mix(10, 20, ONE), mix(20, 10, ONE / 2)), (10, 20, 15));
    }
    #[test]
    fn a_picture_stands_still() {
        use crate::graphics::Rect;
        let mut words = [0; 64];
        let mut c = Frame::new(&mut words, 7);
        c.fill(Rect::new(1, 2, 3, 4), 5).unwrap();
        let mark = c.mark();
        c.fill(Rect::new(9, 9, 9, 9), 9).unwrap();
        let (first, whole) = (mark, c.bytes());
        let mut c = Frame::new(&mut words, 7);
        c.resume(&first);
        c.fill(Rect::new(8, 8, 8, 8), 8).unwrap();
        assert_eq!(c.bytes(), whole);
        let _ = c;
        assert!(words.contains(&(1 | 2 << 16)) && words.contains(&(8 | 8 << 16)) && !words.contains(&(9 | 9 << 16)));
    }
    #[test]
    fn a_group_moves_and_fades() {
        use crate::graphics::{Rect, Style};
        let mut words = [0; 64];
        let mut c = Frame::new(&mut words, 0);
        let at = c.bytes() / 4;
        enter(&mut c, 0, 7, -3);
        c.fill_with(Rect::new(1, 2, 3, 4), 0, 0, &Style::default()).unwrap();
        c.group(0, 0, 255);
        c.fill(Rect::new(1, 2, 3, 4), 0).unwrap();
        let _ = c;
        let place = |w: u32| (w as i16, (w >> 16) as i16);
        assert_eq!((words[at + 6], place(words[at + 7])), (0, (8, -1)));
        assert_eq!((words[at + 16], place(words[at + 17])), (255, (1, 2)));
    }
}
