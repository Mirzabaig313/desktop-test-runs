//! The sizes and lifetime of the glass pass's textures.
//!
//! A texture is kept from frame to frame, replaced by a larger one when needed, and released when
//! no frame has filled it for [`TARGET_IDLE`]. It holds drawn pixels, so the backend zeroes it on
//! the GPU first.

use std::time::Duration;

use super::TARGET_STEP_PX;
use crate::geometry::Size;

/// Checked when a frame is drawn, so a screen at rest keeps its targets.
pub(crate) const GLASS_TARGET_IDLE_NS: i64 = 10_000_000_000;

pub(crate) const TARGET_IDLE: Duration = Duration::from_nanos(GLASS_TARGET_IDLE_NS as u64);

/// The GPU could not make a pipeline or texture of the pass. All glass draws its fallback from then
/// on.
pub(crate) const WARN_GLASS_PASS_FAILED: &str = "GlassPassFailed";

/// A frame fills a texture when it needs at least one part in this many of its area.
const FILLED_SHARE: u64 = 4;

fn stepped(need: Size) -> Size {
    Size {
        w: need.w.next_multiple_of(TARGET_STEP_PX),
        h: need.h.next_multiple_of(TARGET_STEP_PX),
    }
}

fn area(size: Size) -> u64 {
    u64::from(size.w) * u64::from(size.h)
}

/// The size of a new texture for `need`, no smaller than the one it replaces.
pub(crate) fn grown(need: Size, replaced: Option<Size>) -> Size {
    let old = replaced.unwrap_or(Size { w: 0, h: 0 });
    Size {
        w: stepped(need).w.max(old.w),
        h: stepped(need).h.max(old.h),
    }
}

/// Whether a device with this texture limit can make a texture for `need`.
pub(crate) fn is_usable(need: Size, max_side: u32) -> bool {
    let made = stepped(need);
    [made.w, made.h]
        .iter()
        .all(|side| (1..=max_side).contains(side))
}

/// Whether a frame that needs `need` keeps a texture of `size` from being idle.
pub(crate) fn is_filled(need: Size, size: Size) -> bool {
    area(stepped(need)) * FILLED_SHARE >= area(size)
}

/// Whether `need` fits a texture of `size`.
pub(crate) fn holds(size: Size, need: Size) -> bool {
    need.w <= size.w && need.h <= size.h
}

#[cfg(test)]
mod tests;
