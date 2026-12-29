//! A tree in action. Everything on screen hangs under the "ui" node:
//!
//! ui
//! ├── button ── caption
//! ├── leave ── leave text
//! └── panel ── title, hint, bar ── level, badge ── badge text
//!
//! The button knows nothing about what is in the panel. It finds the panel by
//! name and hides it, and everything beneath it follows. Dragging moves the
//! panel the same way. A debug kernel shows this very tree.
#![no_std]
use kern::{
    graphics::{degrees, Align, Font, Frame, Rect},
    input::{self, Click, Event, Phase, Press},
    motion::{enter, Clock},
    screen::{BODY, LARGE},
    tree::{Local, NodeId, Tree},
    Result, Screen, Single, View,
};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

struct Page {
    view: View,
    tree: Tree<16>,
    words: [u32; 512],
    press: Press<NodeId>,
    drag: Option<(i32, i32)>,
    time: i32,
    clock: Clock,
}
static PAGE: Single<Page> = Single::new(Page {
    view: View(0),
    tree: Tree::new(),
    words: [0; 512],
    press: Press::new(),
    drag: None,
    time: 0,
    clock: Clock::new(),
});

const CAPTION: Font = font(LARGE, 0x2b2b2b, Align::Center);
const fn font(size: u16, color: u32, align: Align) -> Font {
    Font { size, color, align }
}

impl Page {
    fn build(&mut self, area: Rect) -> Result<()> {
        let t = &mut self.tree;
        let (w, h) = (area.w as i32, area.h as i32);
        // Clear of the round ends of a pill, near the edge of a flat screen.
        let end = if Screen::new(w, h).is_pill() { 64 } else { 36 };
        // Moving "ui" moves the whole interface into the usable area.
        let ui = t.add(None, "ui", Local::new(area.x.into(), area.y.into(), area.w, area.h))?;

        let button = Local::new(w / 2 - 80, h - end - 120, 160, 60).touchable();
        let button = t.add(Some(ui), "button", button)?;
        t.round(button, 0xe3db8a, 10)?;
        let caption = t.add(Some(button), "caption", Local::new(0, 0, 160, 60))?;
        t.text(caption, "隐藏面板", CAPTION)?;

        let leave = t.add(Some(ui), "leave", Local::new(w / 2 - 60, h - end - 50, 120, 50).touchable())?;
        t.round(leave, 0x42413a, 10)?;
        let text = t.add(Some(leave), "leave text", Local::new(0, 0, 120, 50))?;
        t.text(text, "返回", font(LARGE, 0xe3db8a, Align::Center))?;

        let (pw, ph) = (w - 40, h - 2 * end - 120 - 16);
        let panel = Local::new(20, end, pw as u16, ph as u16).touchable();
        let panel = t.add(Some(ui), "panel", panel)?;
        t.round(panel, 0x42413a, 16)?;
        let title = t.add(Some(panel), "title", Local::new(16, 12, pw as u16 - 32, 36))?;
        t.text(title, "船舱状态", font(LARGE, 0xe3db8a, Align::Left))?;
        let hint = t.add(Some(panel), "hint", Local::new(16, 52, pw as u16 - 32, 28))?;
        t.text(hint, "按住拖动试试", font(BODY, 0xb3af98, Align::Left))?;
        let bar = t.add(Some(panel), "bar", Local::new(16, 98, pw as u16 - 32, 20))?;
        t.round(bar, 0x2b2b2b, 10)?;
        let level = t.add(Some(bar), "level", Local::new(3, 3, pw as u16 - 38, 14))?;
        t.round(level, 0xe3db8a, 7)?;
        let mut badge = Local::new(pw / 2 - 40, (118 + ph) / 2 - 40, 80, 80);
        badge.pivot = (40, 40);
        let badge = t.add(Some(panel), "badge", badge)?;
        t.round(badge, 0xe3db8a, 12)?;
        let text = t.add(Some(badge), "badge text", Local::new(0, 0, 80, 80))?;
        t.text(text, "氧气", CAPTION)?;
        Ok(())
    }

    fn animate(&mut self, dt: i32) -> Result<()> {
        self.time = (self.time + dt.clamp(0, 200)) % 4000;
        // 0 to 1 and back over four seconds, in 16.16.
        let wave = (self.time - 2000).abs() * 65536 / 2000;
        if let Some(level) = self.tree.find("level") {
            self.tree.local_mut(level)?.scale_x = 6554 + wave / 10 * 9;
        }
        if let Some(badge) = self.tree.find("badge") {
            self.tree.local_mut(badge)?.rotation = degrees(12) * (wave - 32768) / 32768;
        }
        Ok(())
    }

    fn toggle_panel(&mut self) -> Result<()> {
        let panel = self.tree.find("panel").ok_or(-2)?;
        let visible = !self.tree.local(panel)?.visible;
        self.tree.set_visible(panel, visible)?;
        if let Some(caption) = self.tree.find("caption") {
            let text = if visible { "隐藏面板" } else { "显示面板" };
            self.tree.text(caption, text, CAPTION)?;
        }
        Ok(())
    }

    fn event(&mut self, event: Event) -> Result<()> {
        let Event::Touch(t) = event else {
            return Ok(());
        };
        let tree = &mut self.tree;
        let click = self.press.touch(&t, |x, y| tree.hit_test(x, y));
        let held = self.press.target();
        if t.phase == Phase::Down && click == Click::Held && self.drag.is_none() {
            self.drag = Some((t.x, t.y));
        }
        match click {
            Click::Clicked(node) => {
                self.drag = None;
                match self.tree.name(node)? {
                    "button" => self.toggle_panel()?,
                    "leave" => self.view.close()?,
                    _ => {}
                }
            }
            Click::Held => match (held, self.drag) {
                (Some(node), Some((x, y))) if self.tree.name(node)? == "panel" => {
                    let local = self.tree.local_mut(node)?;
                    local.x += t.x - x;
                    local.y += t.y - y;
                    self.drag = Some((t.x, t.y));
                }
                (None, _) => self.drag = None,
                _ => {}
            },
            Click::Pass => {}
        }
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        let mut frame = Frame::new(&mut self.words, 0x2b2b2b);
        // The whole tree comes up at once.
        enter(&mut frame, self.clock.part(0, 320), 0, 48);
        self.tree.draw(&mut frame)?;
        frame.submit(self.view)
    }
}

fn open(view: View, _: i32, _: i32) -> Result<()> {
    PAGE.with(|p| {
        if !p.tree.is_empty() {
            return Err(-16);
        }
        (p.view, p.clock) = (view, Clock::new());
        view.set_interval(33)?;
        p.build(view.info()?.usable)?;
        p.animate(0)?;
        p.draw()
    })
}
fn close(_: View) {
    let _ = PAGE.with(|p| {
        if let Some(ui) = p.tree.find("ui") {
            p.tree.remove(ui)?;
        }
        p.press.cancel();
        p.drag = None;
        p.time = 0;
        Ok(())
    });
}
fn frame(_: View, dt: i32) -> Result<()> {
    PAGE.with(|p| {
        let mut result = Ok(());
        input::drain(|event| {
            if result.is_ok() {
                result = p.event(event);
            }
        })?;
        result?;
        p.clock.step(dt);
        p.animate(dt)?;
        p.draw()
    })
}
/// The IDE switches or fades a node without knowing the program.
fn debug_set(node: u32, key: i32, value: i32) -> Result<()> {
    PAGE.with(|p| {
        let id = p.tree.by_raw(node).ok_or(-13)?;
        let local = p.tree.local_mut(id)?;
        match key {
            1 => local.visible = value != 0,
            2 => local.alpha = value.clamp(0, 255) as u8,
            3 => local.x = value,
            4 => local.y = value,
            _ => return Err(-22),
        }
        Ok(())
    })
}

kern::exports! {
    open: open,
    close: close,
    pause: |_, _| {},
    frame: frame,
    debug_set: debug_set,
}
