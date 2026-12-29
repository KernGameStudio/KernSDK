//! One 16x16 RGB565A8 texture, two clipped sprites, text and a close button.
#![no_std]

use kern::{
    graphics::{Align, Font, Frame, Rect, Style, Texture},
    input::{self, Click, Event, Press},
    Result, Single, View,
};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

struct Demo {
    view: View,
    bounds: Rect,
    star: Texture,
    press: Press<()>,
    x: i32,
}

impl Demo {
    fn open(view: View) -> Result<Self> {
        let mut pixels = [0u8; 16 * 16 * 3];
        for i in 0..256 {
            let x = (2 * (i % 16) as i32 - 15).abs();
            let y = (2 * (i / 16) as i32 - 15).abs();
            let color = if x + y < 10 { 0xffffu16 } else { 0xe6d1u16 };
            pixels[2 * i..2 * i + 2].copy_from_slice(&color.to_le_bytes());
            pixels[512 + i] = if x + y <= 16 { 255 } else { 0 };
        }
        view.set_interval(20)?;
        Ok(Self {
            view,
            bounds: view.info()?.usable,
            star: Texture::rgb565_a8(16, 16, &pixels)?,
            press: Press::new(),
            x: 0,
        })
    }
    fn close_button(&self) -> Rect {
        let r = self.bounds;
        Rect::new(r.x + 36, r.y + r.h as i16 - 90, r.w - 72, 48)
    }

    fn draw(&self) -> Result<()> {
        let r = self.bounds;
        let y = r.y + (r.h / 2) as i16;
        let mut words = [0; 256];
        let mut frame = Frame::new(&mut words, 0x2b2b2b);
        frame.fill(Rect::new(r.x, y, r.w, 2), 0x6e6942)?;
        // Sprites enter and leave through the edges of the view.
        let inside = Style {
            clip: r,
            ..Style::default()
        };
        let src = Rect::new(0, 0, 16, 16);
        for (x, y) in [(self.x - 16, y - 8), (r.w as i32 - self.x, y + 16)] {
            let dst = Rect::new(r.x + x as i16, y, 16, 16);
            frame.image_with(self.star.id(), src, dst, 0, &inside)?;
        }
        let font = Font {
            size: (r.w / 13).clamp(16, 24),
            color: 0xffffff,
            align: Align::Center,
        };
        frame.text(Rect::new(r.x, r.y + 28, r.w, 40), "Kern 2D", font)?;
        let close = self.close_button();
        frame.round(close, 0x42413a, 13)?;
        frame.text(close, "退出测试", font)?;
        frame.submit(self.view)
    }
}

static STATE: Single<Option<Demo>> = Single::new(None);

fn open(view: View, _w: i32, _h: i32) -> Result<()> {
    STATE.with(|s| {
        if s.is_some() {
            return Err(-16);
        }
        let demo = Demo::open(view)?;
        demo.draw()?;
        *s = Some(demo);
        Ok(())
    })
}
fn close(_: View) {
    // Dropping the demo frees its textures.
    let _ = STATE.with(|s| {
        *s = None;
        Ok(())
    });
}
fn frame(_: View, dt: i32) -> Result<()> {
    STATE.with(|s| {
        let demo = s.as_mut().ok_or(-13)?;
        let button = demo.close_button();
        let mut leave = false;
        input::drain(|event| {
            if let Event::Touch(t) = event {
                let click = demo
                    .press
                    .touch(&t, |x, y| button.contains(x, y).then_some(()));
                leave |= click == Click::Clicked(());
            }
        })?;
        if leave {
            return demo.view.close();
        }
        // 2 pixels per 20 ms, whatever the real frame rate is.
        demo.x = (demo.x + dt.clamp(0, 200) / 10) % (demo.bounds.w as i32 + 16);
        demo.draw()
    })
}

kern::exports! {
    open: open,
    close: close,
    pause: |_, _| {},
    frame: frame,
}
