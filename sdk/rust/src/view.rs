//! A surface the QuickApp page gave this program. One program may drive
//! several; the id arrives in every callback.
use crate::{checked, graphics::Rect, Result};

#[link(wasm_import_module = "kern")]
extern "C" {
    fn view_info(view: i32, out: *mut Info) -> i32;
    fn view_set(view: i32, option: i32, value: i32) -> i32;
    fn now() -> u32;
}

/// Monotonic milliseconds. Use wrapping_sub for elapsed time.
pub fn now_ms() -> u32 {
    unsafe { now() }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Info {
    pub width: u16,
    pub height: u16,
    /// The part of the view that is actually on screen.
    pub usable: Rect,
}
const _: () = assert!(core::mem::size_of::<Info>() == 12);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View(pub i32);

impl View {
    pub fn info(self) -> Result<Info> {
        let mut out = Info::default();
        checked(unsafe { view_info(self.0, &mut out) })?;
        Ok(out)
    }
    fn set(self, option: i32, value: i32) -> Result<()> {
        checked(unsafe { view_set(self.0, option, value) }).map(|_| ())
    }
    /// Milliseconds between frames.
    pub fn set_interval(self, ms: u32) -> Result<()> {
        if ms == 0 {
            return Err(-22);
        }
        self.set(1, ms.min(i32::MAX as u32) as i32)
    }
    /// No periodic frames: the next one comes with the next event.
    pub fn wait_event(self) -> Result<()> {
        self.set(1, 0)
    }
    /// The screen stays on while the view shows, also with the wrist down, unless
    /// this says `false`. A palm on it still darkens it.
    pub fn keep_awake(self, on: bool) -> Result<()> {
        self.set(2, on as i32)
    }
    /// Deliver accelerometer events every `ms`. Zero turns the sensor off. At
    /// rest they point up with 9807: x to the right, y to the top, z out of the
    /// glass. So what falls goes to (-x, y) on the view.
    pub fn set_accelerometer(self, ms: u32) -> Result<()> {
        self.set(3, ms.min(i32::MAX as u32) as i32)
    }
    /// Two: touches of a second finger arrive too, with `finger` 1. It counts
    /// from the moment the first one is on this view, and may outlast it.
    /// Returns how many the panel has reported at once so far; 0 or 1 says
    /// nothing yet, since nobody may have tried.
    pub fn set_fingers(self, count: u32) -> Result<u32> {
        checked(unsafe { view_set(self.0, 5, count.min(3) as i32) }).map(|n| n as u32)
    }
    /// The touch panel's controller, for reports of trouble with two fingers.
    pub fn touch_controller(self) -> u32 {
        checked(unsafe { view_set(self.0, 6, 0) }).unwrap_or(0) as u32
    }
    /// Ask the page to end this view.
    pub fn close(self) -> Result<()> {
        self.set(4, 0)
    }
}
