//! Laying a full page out on any band: a 212x520 pill or 336x480
//! with rounded corners. Ask for a row and get one the corners do not cut.
use crate::graphics::Rect;
use core::sync::atomic::{AtomicI32, Ordering};

// 同一程序可驱动多个视图，宿主按顺序派发回调。
static ACTIVE_VIEW: AtomicI32 = AtomicI32::new(0);

#[doc(hidden)]
pub fn activate(view: i32) {
    ACTIVE_VIEW.store(view, Ordering::Relaxed);
}

/// 当前视图的像素尺寸。视图尚未打开或已关闭时返回 (0, 0)。
pub fn size() -> (i32, i32) {
    let id = ACTIVE_VIEW.load(Ordering::Relaxed);
    if id == 0 {
        return (0, 0);
    }
    crate::View(id)
        .info()
        .map(|info| (i32::from(info.width), i32::from(info.height)))
        .unwrap_or_default()
}

/// 当前视图的像素宽度。
pub fn width() -> i32 {
    size().0
}

/// 当前视图的像素高度。
pub fn height() -> i32 {
    size().1
}

/// Pixels per inch are the same on all of them, so one set of sizes reads the
/// same everywhere. BODY is for everyday text, LARGE for buttons and values.
/// SMALL is the least anyone should have to read, for long passages only.
pub const SMALL: u16 = 18;
pub const BODY: u16 = 22;
pub const LARGE: u16 = 26;
pub const TITLE: u16 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub w: i32,
    pub h: i32,
    /// Corner radius of the glass.
    pub corner: i32,
}

impl Screen {
    pub const fn new(w: i32, h: i32) -> Self {
        // A pill's ends are half circles.
        let corner = if h >= 2 * w { w / 2 } else { w / 7 };
        Self { w, h, corner }
    }
    pub const fn is_pill(&self) -> bool {
        self.h >= 2 * self.w
    }
    /// How far the glass reaches in from each side at row `y`.
    pub const fn inset(&self, y: i32) -> i32 {
        let edge = if y < self.h - 1 - y { y } else { self.h - 1 - y };
        let up = self.corner - edge;
        if up <= 0 {
            return 0;
        }
        if edge < 0 {
            return self.corner;
        }
        let rest = self.corner * self.corner - up * up;
        let mut x = 0;
        while (x + 1) * (x + 1) <= rest {
            x += 1;
        }
        self.corner - x
    }
    /// The widest centred box of height `h` at `y` that keeps `margin` pixels
    /// from the glass on both sides.
    pub const fn row(&self, y: i32, h: i32, margin: i32) -> Rect {
        let (a, b) = (self.inset(y), self.inset(y + h - 1));
        let side = margin + if a > b { a } else { b };
        let w = if self.w > 2 * side { self.w - 2 * side } else { 0 };
        Rect::new(side as i16, y as i16, w as u16, h as u16)
    }
}

const _: () = {
    let pill = Screen::new(212, 520);
    assert!(pill.inset(260) == 0 && pill.inset(0) > 90 && pill.inset(0) == pill.inset(519));
    let card = Screen::new(336, 480);
    assert!(card.corner == 48 && card.inset(48) == 0 && card.row(200, 60, 12).w == 312);
};
