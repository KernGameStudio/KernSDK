//! Single-flight native jobs. The host copies inputs during submission.
use crate::{buffer, compute_cancel, graphics::Rect, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preference {
    Auto,
    Main,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Main,
    Coprocessor,
}

#[must_use = "finish the query before the result is needed, or drop it to cancel"]
pub struct Overlaps {
    ticket: i32,
    count: usize,
}

impl Overlaps {
    /// Submit up to 32 half-open rectangles. Edge contact alone is not overlap.
    /// Only one query may be outstanding per instance.
    pub fn submit(boxes: &[Rect], preference: Preference) -> Result<Self> {
        if boxes.is_empty() || boxes.len() > 32 {
            return Err(-22);
        }
        let ticket = unsafe {
            buffer(
                12,
                (preference == Preference::Main) as i32,
                boxes.as_ptr().cast(),
                core::mem::size_of_val(boxes) as u32,
            )
        };
        if ticket <= 0 {
            return Err(if ticket == 0 { -95 } else { ticket });
        }
        Ok(Self {
            ticket,
            count: boxes.len(),
        })
    }

    /// Never waits for CP. Bit j in masks[i] means i overlaps j. No self bits.
    pub fn finish(mut self, masks: &mut [u32]) -> Result<Backend> {
        if masks.len() != self.count {
            return Err(-22);
        }
        let rc = unsafe {
            buffer(
                13,
                self.ticket,
                masks.as_mut_ptr().cast(),
                core::mem::size_of_val(masks) as u32,
            )
        };
        if rc < 0 {
            return Err(rc);
        }
        self.ticket = 0;
        Ok(if rc == 1 {
            Backend::Coprocessor
        } else {
            Backend::Main
        })
    }
}

impl Drop for Overlaps {
    fn drop(&mut self) {
        if self.ticket > 0 {
            unsafe {
                compute_cancel(11, self.ticket);
            }
        }
    }
}
