//! Node table for the IDE. A release kernel ignores it at the cost of one call.
use crate::{checked, Result};

#[link(wasm_import_module = "kern")]
extern "C" {
    fn debug_node(id: u32, parent: u32, name: *const u8, bytes: u32) -> i32;
}

/// Declare or update a node. Parent 0 is the root. Draws carry the same id in
/// `Style::node`, so hierarchy never depends on draw order.
pub fn node(id: u32, parent: u32, name: &str) -> Result<()> {
    if id == 0 || name.is_empty() {
        return Err(-22);
    }
    checked(unsafe { debug_node(id, parent, name.as_ptr(), name.len() as u32) }).map(|_| ())
}
/// A line for `kern log`, cut after 160 bytes. See also [`crate::log!`].
pub fn log(line: &str) {
    if !line.is_empty() {
        let _ = unsafe { debug_node(0, 0, line.as_ptr(), line.len() as u32) };
    }
}
/// For the panic handler: says where it happened, then stops the program.
#[cfg(target_arch = "wasm32")]
pub fn panic(info: &core::panic::PanicInfo) -> ! {
    if let Some(at) = info.location() {
        crate::log!("panic {}:{}", at.file(), at.line());
    }
    core::arch::wasm32::unreachable()
}
#[doc(hidden)]
pub struct Line {
    bytes: [u8; 160],
    used: usize,
}
impl Line {
    #[doc(hidden)]
    pub fn write(words: core::fmt::Arguments) {
        let mut line = Self { bytes: [0; 160], used: 0 };
        let _ = core::fmt::write(&mut line, words);
        log(core::str::from_utf8(&line.bytes[..line.used]).unwrap_or(""));
    }
}
impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let mut n = s.len().min(self.bytes.len() - self.used);
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        self.bytes[self.used..self.used + n].copy_from_slice(&s.as_bytes()[..n]);
        self.used += n;
        Ok(())
    }
}
/// `kern::log!("speed {}", v)`: a line for `kern log`.
#[macro_export]
macro_rules! log {
    ($($words:tt)*) => { $crate::debug::Line::write(core::format_args!($($words)*)) };
}
pub fn remove(id: u32) -> Result<()> {
    checked(unsafe { debug_node(id, 0, core::ptr::null(), 0) }).map(|_| ())
}
