//! Events are queued by the host. Drain them at the start of a frame.
use crate::{checked, Result, View};

#[link(wasm_import_module = "kern")]
extern "C" {
    fn events(out: *mut Raw, capacity: u32) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Raw {
    at: u32,
    kind: u16,
    view: u16,
    a: i32,
    b: i32,
    c: i32,
}
const _: () = assert!(core::mem::size_of::<Raw>() == 20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    /// Same clock as `now_ms`.
    pub at: u32,
    pub view: View,
    pub finger: i32,
    pub phase: Phase,
    /// View pixels.
    pub x: i32,
    pub y: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Touch(Touch),
    /// Acceleration in mm/s^2.
    Accel { at: u32, x: i32, y: i32, z: i32 },
    /// The queue overflowed and this many events are gone.
    Lost(i32),
}

impl Raw {
    fn decode(self) -> Option<Event> {
        let phase = match self.kind {
            1 => Phase::Down,
            2 => Phase::Move,
            3 => Phase::Up,
            4 => Phase::Cancel,
            5 => {
                return Some(Event::Accel {
                    at: self.at,
                    x: self.a,
                    y: self.b,
                    z: self.c,
                })
            }
            6 => return Some(Event::Lost(self.a)),
            _ => return None,
        };
        Some(Event::Touch(Touch {
            at: self.at,
            view: View(self.view.into()),
            finger: self.c,
            phase,
            x: self.a,
            y: self.b,
        }))
    }
}

/// Hand every queued event to `visit`, oldest first. Types added by a newer
/// host are skipped.
pub fn drain(mut visit: impl FnMut(Event)) -> Result<()> {
    let mut batch = [Raw::default(); 8];
    loop {
        let n = checked(unsafe { events(batch.as_mut_ptr(), batch.len() as u32) })? as usize;
        batch[..n.min(batch.len())]
            .iter()
            .filter_map(|e| e.decode())
            .for_each(&mut visit);
        if n < batch.len() {
            return Ok(());
        }
    }
}

/// Turns touches into button clicks. A click is a press and a release on the
/// same target without dragging; the finger belongs to its target throughout.
#[derive(Clone, Copy, Debug)]
pub struct Press<T> {
    held: Option<(i32, T, i32, i32)>,
}
impl<T> Default for Press<T> {
    fn default() -> Self {
        Self { held: None }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click<T> {
    /// This touch does not belong to a button. Use it for the game.
    Pass,
    /// Captured by a button that has not been clicked yet, or no longer can be.
    Held,
    Clicked(T),
}
impl<T: Copy + PartialEq> Press<T> {
    pub const SLOP: i32 = 12;
    pub const fn new() -> Self {
        Self { held: None }
    }
    pub fn cancel(&mut self) {
        self.held = None;
    }
    /// The target currently under a finger, for a pressed look.
    pub fn target(&self) -> Option<T> {
        self.held.map(|h| h.1)
    }
    pub fn touch(&mut self, t: &Touch, hit: impl FnOnce(i32, i32) -> Option<T>) -> Click<T> {
        if t.phase == Phase::Down {
            // The same finger again: its release never came.
            if self.held.is_some_and(|h| h.0 != t.finger) {
                return Click::Pass;
            }
            self.held = None;
            return match hit(t.x, t.y) {
                Some(target) => {
                    self.held = Some((t.finger, target, t.x, t.y));
                    Click::Held
                }
                None => Click::Pass,
            };
        }
        let Some((finger, target, x, y)) = self.held else {
            return Click::Pass;
        };
        if finger != t.finger {
            return Click::Pass;
        }
        let near = (t.x - x).abs() <= Self::SLOP && (t.y - y).abs() <= Self::SLOP;
        match t.phase {
            Phase::Up => {
                self.held = None;
                if near && hit(t.x, t.y) == Some(target) {
                    Click::Clicked(target)
                } else {
                    Click::Held
                }
            }
            Phase::Cancel => {
                self.held = None;
                Click::Held
            }
            _ => {
                // Far drags stay captured, but returning cannot revive them.
                if !near {
                    self.held = Some((finger, target, i32::MIN / 2, i32::MIN / 2));
                }
                Click::Held
            }
        }
    }
}
