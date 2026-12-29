//! A dot that follows your finger. Change it into your own app.
#![no_std]
use core::fmt::Write;
use kern::{
    graphics::{Align, Font, Frame, Rect},
    input::{self, Event, Phase},
    Result, Single, View,
};

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    kern::debug::panic(info) // says where in `kern log`
}

struct App {
    view: View,
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    taps: u32,
}
static APP: Single<Option<App>> = Single::new(None);

impl App {
    fn draw(&self) -> Result<()> {
        // One frame is a list of commands; its size is up to you.
        let mut words = [0; 256];
        let mut frame = Frame::new(&mut words, 0x2b2b2b);
        frame.round(Rect::new((self.x - 30) as i16, (self.y - 30) as i16, 60, 60), 0xe3db8a, 30)?;
        let mut label = Line::default();
        let _ = write!(label, "点了 {} 次", self.taps);
        let font = Font { size: 28, color: 0xf4f1df, align: Align::Center };
        frame.text(Rect::new(0, (self.h / 8) as i16, self.w as u16, 40), label.text(), font)?;
        frame.submit(self.view)
    }
}

/// Text on the stack, for write!.
struct Line([u8; 48], usize);
impl Default for Line {
    fn default() -> Self {
        Self([0; 48], 0)
    }
}
impl Line {
    fn text(&self) -> &str {
        core::str::from_utf8(&self.0[..self.1]).unwrap_or("")
    }
}
impl Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.1 + s.len();
        self.0.get_mut(self.1..end).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.1 = end;
        Ok(())
    }
}

fn open(view: View, w: i32, h: i32) -> Result<()> {
    // Nothing moves by itself: call frame() only when something happens.
    view.wait_event()?;
    let app = App { view, w, h, x: w / 2, y: h / 2, taps: 0 };
    app.draw()?;
    APP.with(|slot| {
        *slot = Some(app);
        Ok(())
    })
}
fn frame(_view: View, _dt_ms: i32) -> Result<()> {
    APP.with(|slot| {
        let app = slot.as_mut().ok_or(-13)?;
        input::drain(|event| {
            let Event::Touch(t) = event else { return };
            match t.phase {
                Phase::Down | Phase::Move => (app.x, app.y) = (t.x, t.y),
                Phase::Up => app.taps += 1,
                Phase::Cancel => {}
            }
        })?;
        app.draw()
    })
}

kern::exports! {
    open: open,
    close: |_| {},
    pause: |_, _| {},
    frame: frame,
}
