//! The band's Bluetooth headset, for a page where somebody picks one: search,
//! connect, compare a pairing code. The band remembers the last one.
//!
//! Stop the sound first (`audio::stop`): while a stream is open the calls that
//! change something return -16. Reading is always allowed.
use crate::{audio, buffer, checked, Result};

fn call(op: i32, a: i32, b: i32) -> Result<i32> {
    checked(unsafe { audio(12, op, a, b, 0, 0) })
}
/// Looks for headsets that are in pairing mode, until `stop_scan` or a while.
pub fn scan() -> Result<()> {
    call(1, 0, 0).map(|_| ())
}
pub fn stop_scan() -> Result<()> {
    call(2, 0, 0).map(|_| ())
}
/// The one that was used last, if `Headsets::remembered`.
pub fn reconnect() -> Result<()> {
    call(4, 0, 0).map(|_| ())
}
/// Also gives up on a connection that is being made.
pub fn disconnect() -> Result<()> {
    call(5, 0, 0).map(|_| ())
}
/// Forgets the last one.
pub fn forget() -> Result<()> {
    call(6, 0, 0).map(|_| ())
}
/// Whether both sides show this code.
pub fn confirm(same: bool, code: u32) -> Result<()> {
    call(7, same.into(), code as i32).map(|_| ())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    None,
    /// On the way: reaching it, pairing, or agreeing on the sound.
    Connecting,
    /// Sound can be played.
    Ready,
    Leaving,
    Failed,
}
/// A headset's name as UTF-8, at most twenty characters.
#[derive(Clone, Copy)]
pub struct Name([u8; 60], usize);
impl Name {
    fn read(units: &[u8]) -> Self {
        let mut name = Self([0; 60], 0);
        let units = units.chunks_exact(2).map(|u| u16::from_le_bytes([u[0], u[1]])).take_while(|&u| u != 0);
        for c in char::decode_utf16(units).flatten().filter(|c| !c.is_control()) {
            if name.1 + c.len_utf8() <= name.0.len() {
                name.1 += c.encode_utf8(&mut name.0[name.1..]).len();
            }
        }
        name
    }
    /// Empty if it has none.
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.0[..self.1]).unwrap_or("")
    }
}

/// How things stood when it was read.
pub struct Headsets([u8; 624]);
impl Headsets {
    /// `Err(-11)`: busy this moment, ask again.
    pub fn read() -> Result<Self> {
        let mut raw = [0; 624];
        checked(unsafe { buffer(2, 0, raw.as_mut_ptr(), 624) })?;
        Ok(Self(raw))
    }
    pub fn link(&self) -> Link {
        match self.0[0] {
            0 => Link::None,
            7 => Link::Ready,
            8 => Link::Leaving,
            9 => Link::Failed,
            _ => Link::Connecting,
        }
    }
    pub fn scanning(&self) -> bool {
        matches!(self.0[1], 1 | 2)
    }
    pub fn remembered(&self) -> bool {
        self.0[3] & 1 != 0
    }
    /// The six digits to compare with the headset's. Answer with `confirm`.
    pub fn code(&self) -> Option<u32> {
        if self.0[3] & 4 == 0 {
            return None;
        }
        call(7, -1, 0).ok().map(|code| code as u32).filter(|&code| code < 1_000_000)
    }
    /// Why the last attempt failed, 0 if it did not.
    pub fn error(&self) -> i32 {
        i32::from_le_bytes([self.0[4], self.0[5], self.0[6], self.0[7]])
    }
    /// Of the one connected or being connected, else the last one.
    pub fn name(&self) -> Name {
        Name::read(&self.0[8..48])
    }
    /// How many a search has found, at most 12.
    pub fn count(&self) -> usize {
        usize::from(self.0[2]).min(12)
    }
    pub fn found(&self, i: usize) -> Name {
        Name::read(&self.0[56 + i * 48..96 + i * 48])
    }
    pub fn connect(&self, i: usize) -> Result<()> {
        let a = &self.0[48 + i * 48..54 + i * 48];
        let part = |a: &[u8]| i32::from_le_bytes([a[0], a[1], a[2], 0]);
        call(3, part(&a[..3]), part(&a[3..])).map(|_| ())
    }
}
