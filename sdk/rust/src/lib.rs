//! Kern guest SDK, ABI 2. See sdk/include/kern_abi2.h for the wire contract.
//!
//! Start from `exports!` (what the host calls), `View` (what the page gives
//! you) and `graphics::Frame` (what you paint). Everything else is optional:
//! `tree` and `framework` are two ready-made ways to organise a game, and an
//! app that uses neither pays nothing for them.
#![no_std]

pub mod audio;
pub mod bridge;
pub mod compute;
pub mod debug;
pub mod exports;
#[cfg(target_arch = "wasm32")]
pub mod frame;
pub mod framework;
pub mod graphics;
pub mod headset;
pub mod input;
pub mod motion;
pub mod physics;
pub mod screen;
pub mod space;
pub mod tilt;
pub mod tree;
pub mod view;
pub use exports::Single;
#[cfg(target_arch = "wasm32")]
pub use frame::{settings, Settings};
pub use screen::Screen;
pub use view::{now_ms, View};

#[link(wasm_import_module = "kern")]
extern "C" {
    // Unchanged ABI 1 imports, used by audio and compute only.
    fn audio(op: i32, a: i32, b: i32, c: i32, d: i32, e: i32) -> i32;
    fn buffer(op: i32, arg: i32, ptr: *const u8, len: u32) -> i32;
    #[link_name = "view"]
    fn compute_cancel(op: i32, arg: i32) -> i32;
}
pub const ABI: i32 = 2;
/// Errors are negative errno values from the host.
pub type Result<T> = core::result::Result<T, i32>;

fn checked(rc: i32) -> Result<i32> {
    if rc < 0 {
        Err(rc)
    } else {
        Ok(rc)
    }
}
