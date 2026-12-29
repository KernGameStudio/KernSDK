//! Messages between the program and the QuickApp that carries it.
use crate::{checked, Result};

#[link(wasm_import_module = "kern")]
extern "C" {
    #[link_name = "emit"]
    fn host_emit(name: *const u8, name_bytes: u32, data: *const u8, bytes: u32) -> i32;
    #[link_name = "reply"]
    fn host_reply(data: *const u8, bytes: u32) -> i32;
}

/// Reaches `program.on(name, fn)` in JS. The host copies the bytes.
pub fn emit(name: &str, data: &[u8]) -> Result<()> {
    checked(unsafe {
        host_emit(
            name.as_ptr(),
            name.len() as u32,
            data.as_ptr(),
            data.len() as u32,
        )
    })
    .map(|_| ())
}

/// May the system's back swipe leave the page now? Hold it while the player's
/// fingers need the whole screen, and allow it on every menu. The packaged
/// page templates act on this; your own page can listen for "back".
pub fn allow_back(allowed: bool) -> Result<()> {
    emit("back", &[allowed as u8])
}

/// The bytes `program.invoke()` returns. Valid only while handling an invoke.
pub fn reply(data: &[u8]) -> Result<()> {
    checked(unsafe { host_reply(data.as_ptr(), data.len() as u32) }).map(|_| ())
}
