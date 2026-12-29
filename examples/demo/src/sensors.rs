//! Accelerometer as a ball in a dish, and a dot under each of two fingers.
#![no_std]
mod ui;
use kern::{
    graphics::{Align, Frame, Rect},
    input::{self, Click, Event, Phase, Press},
    motion::{enter, Clock},
    Result, Screen, Single, View,
};
use ui::*;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

struct Page {
    view: View,
    screen: Screen,
    accel: Option<[i32; 3]>,
    fingers: [Option<(i32, i32)>; 2],
    /// How many the panel has reported at once.
    most: u32,
    leave: Press<()>,
    clock: Clock,
}

impl Page {
    const DIAL: i32 = 160;
    const ROW: i32 = 36;
    /// Dial, three rows of numbers, one line about the finger, the button.
    const TALL: i32 = Self::DIAL + 12 + 3 * Self::ROW + 4 + 32 + 10 + 52;
    fn top(&self) -> i32 {
        (self.screen.h - Self::TALL) / 2 - 8
    }
    fn button(&self) -> Rect {
        Rect::new((self.screen.w / 2 - 66) as i16, (self.top() + Self::TALL - 52) as i16, 132, 52)
    }
    fn draw(&self, words: &mut [u32]) -> Result<()> {
        let mut c = Frame::new(words, BACK);
        let s = &self.screen;
        let (dial, row, top) = (Self::DIAL, Self::ROW, self.top());
        let (cx, cy) = (s.w / 2, top + dial / 2);
        let disc = |x: i32, y: i32, r: i32| {
            Rect::new((x - r) as i16, (y - r) as i16, 2 * r as u16, 2 * r as u16)
        };
        // The dial, then line after line.
        let come = |c: &mut Frame, i: i32| enter(c, self.clock.part(i * 60, 300), 0, 36);
        come(&mut c, 0);
        c.round(disc(cx, cy, dial / 2), CARD, dial as u16 / 2)?;
        c.round(disc(cx, cy, 26), DIM, 26)?;
        c.round(disc(cx, cy, 23), CARD, 23)?;
        // It rolls to the lower side; one g moves it to the rim.
        let [x, y, z] = self.accel.unwrap_or_default();
        let push = |v: i32| (v * 62 / 9807).clamp(-62, 62);
        c.round(disc(cx - push(x), cy + push(y), 18), GOLD, 18)?;

        let left = (s.w - 164) / 2;
        for (i, (name, v)) in [("X", x), ("Y", y), ("Z", z)].iter().enumerate() {
            come(&mut c, 2 + i as i32);
            let at = Rect::new(left as i16, (top + dial + 12 + i as i32 * row) as i16, 164, row as u16);
            value(&mut c, at, name, MUTED, Align::Left)?;
            let line = match self.accel {
                Some(_) => {
                    let tenths = (v.abs() + 50) / 100;
                    let sign = if *v < 0 && tenths > 0 { "-" } else { "" };
                    Line::of(format_args!("{sign}{}.{}", tenths / 10, tenths % 10))
                }
                None => Line::of(format_args!("—")),
            };
            value(&mut c, at, line.text(), PAPER, Align::Right)?;
        }
        let line = match (self.fingers, self.accel) {
            ([Some(a), Some(b)], _) => {
                let (x, y) = (a.0 - b.0, a.1 - b.1);
                Line::of(format_args!("两指 相距 {}", (x * x + y * y).unsigned_abs().isqrt()))
            }
            ([Some((x, y)), _] | [_, Some((x, y))], _) => Line::of(format_args!("触摸 {x}, {y}")),
            _ if self.most > 0 => {
                Line::of(format_args!("最多 {} 指 芯片 {:x}", self.most, self.view.touch_controller()))
            }
            (_, None) => Line::of(format_args!("等待加速度计")),
            _ => Line::of(format_args!("单位 米/秒²")),
        };
        come(&mut c, 5);
        body(&mut c, s.row(top + dial + 16 + 3 * row, 32, 8), line.text(), MUTED, Align::Center)?;
        come(&mut c, 6);
        quiet(&mut c, self.button(), "返回", self.leave.target().is_some())?;
        c.group(0, 0, 255);
        for ((x, y), color) in self.fingers.iter().zip([GOLD, PAPER]).filter_map(|(f, c)| Some(((*f)?, c))) {
            c.round(disc(x, y, 34), color, 34)?;
        }
        c.submit(self.view)
    }
}

static PAGE: Single<Option<Page>> = Single::new(None);
static WORDS: Single<[u32; 500]> = Single::new([0; 500]);

fn open(view: View, w: i32, h: i32) -> Result<()> {
    PAGE.with(|slot| {
        view.set_interval(33)?;
        view.set_accelerometer(40)?;
        let page = Page { view, screen: Screen::new(w, h), accel: None, fingers: [None; 2], most: 0, leave: Press::new(), clock: Clock::new() };
        WORDS.with(|words| page.draw(words))?;
        *slot = Some(page);
        Ok(())
    })
}
fn close(_: View) {
    let _ = PAGE.with(|slot| {
        *slot = None;
        Ok(())
    });
}
fn frame(_: View, dt: i32) -> Result<()> {
    PAGE.with(|slot| {
        let page = slot.as_mut().ok_or(-13)?;
        // An older kernel knows nothing of a second finger.
        page.clock.step(dt);
        page.most = page.view.set_fingers(2).unwrap_or(0);
        let button = page.button();
        let mut leave = false;
        input::drain(|event| match event {
            Event::Touch(t) => {
                leave |= matches!(page.leave.touch(&t, |x, y| button.contains(x, y).then_some(())), Click::Clicked(()));
                page.fingers[(t.finger != 0) as usize] = match t.phase {
                    Phase::Down | Phase::Move => Some((t.x, t.y)),
                    Phase::Up | Phase::Cancel => None,
                }
            }
            Event::Accel { x, y, z, .. } => page.accel = Some([x, y, z]),
            _ => {}
        })?;
        if leave {
            return page.view.close();
        }
        WORDS.with(|words| page.draw(words))
    })
}

kern::exports! {
    open: open,
    close: close,
    pause: |_, _| {},
    frame: frame,
}
