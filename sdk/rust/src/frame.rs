//! 项目运行期间共用的帧率上限和毫秒时钟。
use crate::{bridge, Result, Single, View};

struct FrameClock {
    view: Option<View>,
    fps: u32,
    max_fps: u32,
    credit: u32,
    pending_ms: u32,
}

impl FrameClock {
    fn schedule(&self) -> Result<()> {
        if let Some(view) = self.view {
            view.set_interval((1000 - self.credit).div_ceil(self.fps))?;
        }
        Ok(())
    }
}

static CLOCK: Single<Option<FrameClock>> = Single::new(None);

/// 本次运行的设置。字段改动在设置值离开作用域时提交。
pub struct Settings {
    /// 项目帧率上限（FPS）。超出范围时保留原值。
    pub frame_rate_limit: u32,
    original_fps: u32,
}

/// 直接赋值在语句结束时生效，例如 `kern::settings().frame_rate_limit = 60;`。
pub fn settings() -> Settings {
    let fps = CLOCK
        .with(|clock| Ok(clock.as_ref().map_or(0, |c| c.fps)))
        .unwrap_or(0);
    Settings {
        frame_rate_limit: fps,
        original_fps: fps,
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        let fps = self.frame_rate_limit;
        if fps == self.original_fps {
            return;
        }
        let result = CLOCK.with(|state| {
            let clock = state.as_mut().ok_or(-22)?;
            if !(1..=clock.max_fps).contains(&fps) {
                return Err(-22);
            }
            if fps != clock.fps {
                let next = FrameClock {
                    fps,
                    credit: 0,
                    ..*clock
                };
                next.schedule()?;
                *clock = next;
            }
            Ok(())
        });
        if result.is_err() {
            let _ = bridge::emit("warn", "帧率上限设置失败，已保留原值".as_bytes());
        }
    }
}

#[doc(hidden)]
pub fn open(view: Option<View>, fps: u32, max_fps: u32) -> Result<()> {
    if max_fps > 1000 || !(1..=max_fps).contains(&fps) {
        return Err(-22);
    }
    CLOCK.with(|state| {
        let clock = FrameClock {
            view,
            fps,
            max_fps,
            credit: 0,
            pending_ms: 0,
        };
        clock.schedule()?;
        *state = Some(clock);
        Ok(())
    })
}

#[doc(hidden)]
pub fn advance(dt: i32) -> Result<Option<u32>> {
    CLOCK.with(|state| {
        let clock = state.as_mut().ok_or(-22)?;
        let ms = dt.clamp(0, 1000) as u32;
        clock.pending_ms = (clock.pending_ms + ms).min(1000);
        // 保留上一帧的余数，60 FPS 等非整毫秒间隔不会逐帧漂移。
        clock.credit += ms * clock.fps;
        if clock.credit < 1000 {
            return Ok(None);
        }
        clock.credit %= 1000;
        clock.schedule()?;
        Ok(Some(core::mem::take(&mut clock.pending_ms)))
    })
}

#[doc(hidden)]
pub fn close() {
    let _ = CLOCK.with(|state| {
        *state = None;
        Ok(())
    });
}
