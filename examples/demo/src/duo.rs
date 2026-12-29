//! One program behind two views: each shows a tank that fills when tapped.
//! The page hears "level" and can call "balance", which answers.
#![no_std]
use kern::{
    bridge,
    graphics::{Align, Font, Frame, Rect},
    input::{self, Event, Phase},
    Result, Single, View,
};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

#[derive(Clone, Copy)]
struct Tank {
    view: View,
    w: i16,
    h: i16,
    level: i32,
    /// Where the water is, in thousandths: it takes a moment to get to `level`.
    water: i32,
    changed: bool,
}

impl Tank {
    fn draw(&mut self) -> Result<()> {
        let left = self.level * 10 - self.water;
        self.water += if left.abs() < 6 { left } else { left / 5 + left.signum() };
        self.changed = self.water != self.level * 10;
        let mut words = [0; 96];
        let mut frame = Frame::new(&mut words, 0x42413a);
        let fill = (self.h as i32 * self.water / 1000) as i16;
        if fill > 0 {
            let water = Rect::new(0, self.h - fill, self.w as u16, fill as u16);
            frame.fill(water, 0x6e6942)?;
        }
        let font = Font {
            size: 28,
            color: 0xf4f1df,
            align: Align::Center,
        };
        let mut digits = [0; 3];
        let label = Rect::new(0, self.h / 2 - 20, self.w as u16, 40);
        frame.text(label, number(self.level, &mut digits), font)?;
        frame.submit(self.view)
    }
}

/// 0..=100 in decimal.
fn number(value: i32, out: &mut [u8; 3]) -> &str {
    let (mut at, mut rest) = (3, value.clamp(0, 100));
    loop {
        at -= 1;
        out[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            return core::str::from_utf8(&out[at..]).unwrap_or("");
        }
    }
}

static TANKS: Single<[Option<Tank>; 2]> = Single::new([None; 2]);

fn open(view: View, w: i32, h: i32) -> Result<()> {
    TANKS.with(|tanks| {
        let slot = tanks.iter_mut().find(|t| t.is_none()).ok_or(-16)?;
        let mut tank = Tank {
            view,
            w: w as i16,
            h: h as i16,
            level: 20,
            water: 0,
            changed: false,
        };
        view.set_interval(40)?;
        tank.draw()?;
        *slot = Some(tank);
        Ok(())
    })
}
fn close(view: View) {
    let _ = TANKS.with(|tanks| {
        for slot in tanks {
            if slot.is_some_and(|t| t.view == view) {
                *slot = None;
            }
        }
        Ok(())
    });
}
fn frame(view: View, _dt: i32) -> Result<()> {
    TANKS.with(|tanks| {
        // Events of every view arrive in one queue.
        input::drain(|event| {
            let Event::Touch(t) = event else { return };
            if !matches!(t.phase, Phase::Down) {
                return;
            }
            for tank in tanks.iter_mut().flatten().filter(|k| k.view == t.view) {
                tank.level = if tank.level >= 100 { 0 } else { tank.level + 20 };
                tank.changed = true;
                let mut data = [0; 8];
                data[..4].copy_from_slice(&t.view.0.to_le_bytes());
                data[4..].copy_from_slice(&tank.level.to_le_bytes());
                let _ = bridge::emit("level", &data);
            }
        })?;
        for tank in tanks.iter_mut().flatten() {
            if tank.view == view && tank.changed {
                tank.draw()?;
            }
        }
        Ok(())
    })
}
fn invoke(name: &str, _data: &[u8]) -> Result<i32> {
    if name != "balance" {
        return Err(-95);
    }
    TANKS.with(|tanks| {
        let count = tanks.iter().flatten().count() as i32;
        let sum: i32 = tanks.iter().flatten().map(|t| t.level).sum();
        let level = sum / count.max(1);
        // The next frame of each view shows it.
        for tank in tanks.iter_mut().flatten() {
            tank.level = level;
            tank.changed = true;
        }
        bridge::reply(&level.to_le_bytes())?;
        Ok(0)
    })
}

kern::exports! {
    open: open,
    close: close,
    pause: |_, _| {},
    frame: frame,
    invoke(64): invoke,
}
