//! What the demo's programs share: colours, text with numbers, buttons and a
//! list that scrolls.
#![allow(dead_code)]
use core::fmt::Write;
use kern::{
    graphics::{Align, Font, Frame, Rect, Style},
    input::{Phase, Touch},
    motion::{self, mix, Clock},
    screen::{BODY, LARGE, TITLE},
    Result, Screen,
};

pub const BACK: u32 = 0x2b2b2b;
pub const DEEP: u32 = 0x1e1e1c;
pub const CARD: u32 = 0x42413a;
pub const DIM: u32 = 0x6e6942;
pub const GOLD: u32 = 0xe3db8a;
pub const PAPER: u32 = 0xf4f1df;
pub const MUTED: u32 = 0xb3af98;

/// Text built with write!, on the stack.
pub struct Line {
    bytes: [u8; 64],
    used: usize,
}
impl Line {
    pub fn of(args: core::fmt::Arguments) -> Self {
        let mut line = Self { bytes: [0; 64], used: 0 };
        let _ = line.write_fmt(args);
        line
    }
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.used]).unwrap_or("")
    }
}
impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.used + s.len();
        self.bytes.get_mut(self.used..end).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.used = end;
        Ok(())
    }
}

const fn font(size: u16, color: u32, align: Align) -> Font {
    Font { size, color, align }
}
pub fn title(c: &mut Frame, at: Rect, text: &str) -> Result<()> {
    c.text(at, text, font(TITLE, GOLD, Align::Center))
}
pub fn body(c: &mut Frame, at: Rect, text: &str, color: u32, align: Align) -> Result<()> {
    c.text(at, text, font(BODY, color, align))
}
pub fn value(c: &mut Frame, at: Rect, text: &str, color: u32, align: Align) -> Result<()> {
    c.text(at, text, font(LARGE, color, align))
}

pub const BUTTON_H: i32 = 60;
/// A centred button at `y`, never wider than a thumb needs.
pub fn button_at(screen: &Screen, y: i32) -> Rect {
    let row = screen.row(y, BUTTON_H, 16);
    let w = (row.w as i32).min(220);
    Rect::new(((screen.w - w) / 2) as i16, y as i16, w as u16, BUTTON_H as u16)
}
pub fn button(c: &mut Frame, at: Rect, text: &str, pressed: bool) -> Result<()> {
    c.round(at, if pressed { MUTED } else { GOLD }, 10)?;
    value(c, at, text, BACK, Align::Center)
}

/// The other button of a page: the way out.
pub fn quiet(c: &mut Frame, at: Rect, text: &str, pressed: bool) -> Result<()> {
    c.round(at, if pressed { DIM } else { CARD }, 10)?;
    value(c, at, text, GOLD, Align::Center)
}

/// How a page with a scene starts: a line of light is drawn across the middle,
/// parts, and its halves pull the dark away. The scene should stand still for
/// so long; see `on`.
pub struct Opening(Clock);
impl Opening {
    const LINE: i32 = 260;
    const PART: i32 = 420;
    pub const fn new() -> Self {
        Self(Clock::new())
    }
    pub fn step(&mut self, dt: i32) {
        self.0.step(dt);
    }
    pub fn on(&self) -> bool {
        self.0.ms < Self::LINE + Self::PART
    }
    /// Draw it last.
    pub fn draw(&self, c: &mut Frame, screen: &Screen) -> Result<()> {
        if !self.on() {
            return Ok(());
        }
        c.group(0, 0, 255);
        let (w, h) = (screen.w, screen.h);
        let wide = mix(0, w, motion::ease_out(self.0.part(0, Self::LINE)));
        let part = self.0.part(Self::LINE, Self::PART);
        let up = mix(h / 2, 0, motion::ease_in_out(part));
        if up > 0 {
            c.fill(Rect::new(0, 0, w as u16, up as u16), BACK)?;
            c.fill(Rect::new(0, (h - up) as i16, w as u16, up as u16), BACK)?;
        }
        if wide == 0 {
            return Ok(());
        }
        // Bright until they are nearly there.
        let style = Style { alpha: mix(255, 0, motion::ease_in(part)) as u8, ..Style::default() };
        for y in [up - 2, h - up] {
            c.fill_with(Rect::new(((w - wide) / 2) as i16, y as i16, wide as u16, 2), GOLD, 0, &style)?;
        }
        Ok(())
    }
}

/// A page taller than the screen, moved by one finger and its momentum.
#[derive(Default)]
pub struct Scroll {
    pub y: i32,
    range: i32,
    finger: Option<i32>,
    /// Pixels per second.
    speed: i32,
}
impl Scroll {
    pub fn set_range(&mut self, content: i32, view: i32) {
        self.range = (content - view).max(0);
        self.y = self.y.clamp(0, self.range);
    }
    pub fn touch(&mut self, t: &Touch, dt: i32) {
        match t.phase {
            Phase::Down => (self.finger, self.speed) = (Some(t.y), 0),
            Phase::Move => {
                if let Some(last) = self.finger.replace(t.y) {
                    let moved = last - t.y;
                    self.y = (self.y + moved).clamp(0, self.range);
                    self.speed = (self.speed + moved * 1000 / dt.max(8)) / 2;
                }
            }
            Phase::Up | Phase::Cancel => self.finger = None,
        }
    }
    /// Glides on after the finger. False once nothing moves any more.
    pub fn step(&mut self, dt: i32) -> bool {
        if self.finger.is_none() && self.speed != 0 {
            self.y += self.speed * dt / 1000;
            self.speed = self.speed * 9 / 10;
            if self.speed.abs() < 30 || self.y <= 0 || self.y >= self.range {
                self.speed = 0;
            }
            self.y = self.y.clamp(0, self.range);
        }
        self.finger.is_some() || self.speed != 0
    }
}
