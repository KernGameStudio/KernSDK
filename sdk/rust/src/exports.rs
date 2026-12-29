//! What the host calls. `exports!` wires plain functions to the ABI, so how a
//! program stores its state and splits its work stays its own decision.
use core::cell::{Cell, UnsafeCell};

/// Program state in a `static`. The host runs one callback at a time and guest
/// calls never re-enter, so no lock is needed; a nested `with` is refused.
pub struct Single<T> {
    busy: Cell<bool>,
    value: UnsafeCell<T>,
}
// A wasm32 guest has exactly one thread.
#[cfg(target_arch = "wasm32")]
unsafe impl<T> Sync for Single<T> {}
impl<T> Single<T> {
    pub const fn new(value: T) -> Self {
        Self {
            busy: Cell::new(false),
            value: UnsafeCell::new(value),
        }
    }
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> crate::Result<R>) -> crate::Result<R> {
        if self.busy.replace(true) {
            return Err(-16);
        }
        // `busy` makes this the only live reference.
        let out = f(unsafe { &mut *self.value.get() });
        self.busy.set(false);
        out
    }
}

/// Backs `kern_alloc`: the host places an invoke's name and data here. The
/// space is reclaimed when the invoke returns.
#[doc(hidden)]
#[repr(C, align(8))]
pub struct Inbox<const N: usize> {
    bytes: UnsafeCell<[u8; N]>,
    used: Cell<usize>,
}
#[cfg(target_arch = "wasm32")]
unsafe impl<const N: usize> Sync for Inbox<N> {}
impl<const N: usize> Inbox<N> {
    pub const fn new() -> Self {
        Self {
            bytes: UnsafeCell::new([0; N]),
            used: Cell::new(0),
        }
    }
    pub fn alloc(&self, bytes: u32) -> *mut u8 {
        let start = self.used.get();
        let size = (bytes as usize).saturating_add(7) & !7;
        if size > N - start {
            // The host gives up on this message. Do not leak its first half.
            self.used.set(0);
            return core::ptr::null_mut();
        }
        self.used.set(start + size);
        unsafe { self.bytes.get().cast::<u8>().add(start) }
    }
    pub fn reset(&self) {
        self.used.set(0);
    }
}
impl<const N: usize> Default for Inbox<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// ```ignore
/// kern::exports! {
///     open: fn(View, i32, i32) -> Result<()>,
///     close: fn(View),
///     pause: fn(View, bool),
///     frame: fn(View, i32) -> Result<()>,
///     invoke(1024): fn(&str, &[u8]) -> Result<i32>,   // optional
///     debug_set: fn(u32, i32, i32) -> Result<()>,     // optional
/// }
/// ```
/// A frame that returns an error asks the page to close the view. Without the
/// view functions the program has no picture and refuses to open one.
#[macro_export]
macro_rules! exports {
    (open: $open:expr, close: $close:expr, pause: $pause:expr, frame: $frame:expr
     $(, invoke($inbox:expr): $invoke:expr)? $(, debug_set: $debug:expr)? $(,)?) => {
        #[no_mangle]
        pub extern "C" fn kern_open(view: i32, w: i32, h: i32) -> i32 {
            let open: fn($crate::View, i32, i32) -> $crate::Result<()> = $open;
            $crate::screen::activate(view);
            match open($crate::View(view), w, h) {
                Ok(()) => 0,
                Err(e) => {
                    $crate::screen::activate(0);
                    e
                }
            }
        }
        #[no_mangle]
        pub extern "C" fn kern_close(view: i32) {
            let close: fn($crate::View) = $close;
            $crate::screen::activate(view);
            close($crate::View(view));
            $crate::screen::activate(0);
        }
        #[no_mangle]
        pub extern "C" fn kern_pause(view: i32, paused: i32) {
            let pause: fn($crate::View, bool) = $pause;
            $crate::screen::activate(view);
            pause($crate::View(view), paused != 0)
        }
        #[no_mangle]
        pub extern "C" fn kern_frame(view: i32, dt_ms: i32) {
            let frame: fn($crate::View, i32) -> $crate::Result<()> = $frame;
            $crate::screen::activate(view);
            let view = $crate::View(view);
            if frame(view, dt_ms).is_err() {
                let _ = view.close();
            }
        }
        $crate::exports!(@rest $(invoke($inbox): $invoke,)? $(debug_set: $debug,)?);
    };
    (invoke($inbox:expr): $invoke:expr $(,)?) => {
        #[no_mangle]
        pub extern "C" fn kern_open(_: i32, _: i32, _: i32) -> i32 { -95 }
        #[no_mangle]
        pub extern "C" fn kern_close(_: i32) {}
        #[no_mangle]
        pub extern "C" fn kern_pause(_: i32, _: i32) {}
        #[no_mangle]
        pub extern "C" fn kern_frame(_: i32, _: i32) {}
        $crate::exports!(@rest invoke($inbox): $invoke,);
    };
    (@rest $(invoke($inbox:expr): $invoke:expr,)? $(debug_set: $debug:expr,)?) => {
        #[no_mangle]
        pub extern "C" fn kern_abi() -> i32 { $crate::ABI }
        $(
            static KERN_INBOX: $crate::exports::Inbox<{ $inbox }> = $crate::exports::Inbox::new();
            #[no_mangle]
            pub extern "C" fn kern_alloc(bytes: u32) -> *mut u8 { KERN_INBOX.alloc(bytes) }
            /// # Safety
            /// The host passes ranges it obtained from kern_alloc.
            #[no_mangle]
            pub unsafe extern "C" fn kern_invoke(name: *const u8, name_bytes: u32,
                                                 data: *const u8, bytes: u32) -> i32 {
                let invoke: fn(&str, &[u8]) -> $crate::Result<i32> = $invoke;
                let slice = |p: *const u8, n: u32| if n == 0 { &[][..] } else {
                    core::slice::from_raw_parts(p, n as usize)
                };
                let rc = match core::str::from_utf8(slice(name, name_bytes)) {
                    Ok(name) => invoke(name, slice(data, bytes)).unwrap_or_else(|e| e),
                    Err(_) => -22,
                };
                KERN_INBOX.reset();
                rc
            }
        )?
        $(
            #[no_mangle]
            pub extern "C" fn kern_debug_set(node: u32, key: i32, value: i32) -> i32 {
                let set: fn(u32, i32, i32) -> $crate::Result<()> = $debug;
                set(node, key, value).map_or_else(|e| e, |_| 0)
            }
        )?
    };
}
