//! How large a backend makes the textures of the glass pass and how long it keeps them: the rules every
//! backend follows for its layers' targets and its page.
//!
//! A texture is made for the first frame that needs it and kept. A frame that needs more takes the place
//! of it with one that is no smaller on either axis, and one that no frame fills ([`is_filled`]) for
//! [`TARGET_IDLE`] goes, so a sheet's does not stay for a bar. Each holds drawn pixels, so a backend zeroes
//! it on the GPU before its memory goes, whatever the reason.

use std::time::Duration;

use super::TARGET_STEP_PX;
use crate::geometry::Size;

/// How long a layer's target is kept after the last frame that filled it, in nanoseconds. It is
/// checked when a frame is drawn, so nothing wakes for it and a screen at rest keeps its targets.
pub(crate) const GLASS_TARGET_IDLE_NS: i64 = 10_000_000_000;

/// [`GLASS_TARGET_IDLE_NS`] as the clock measures.
pub(crate) const TARGET_IDLE: Duration = Duration::from_nanos(GLASS_TARGET_IDLE_NS as u64);

/// Noted once when a backend's GPU makes no glass pipeline or no texture of the pass: the pass is off for the
/// backend's life and every surface draws its fallback.
pub(crate) const WARN_GLASS_PASS_FAILED: &str = "GlassPassFailed";

/// A frame fills a target when the one it would make for itself is at least this share of it: one
/// over this number. A target no frame fills is let go, so a sheet's does not stay for a bar.
const FILLED_SHARE: u64 = 4;

/// The size of the target made for a layer that needs `need`.
fn stepped(need: Size) -> Size {
    Size {
        w: need.w.next_multiple_of(TARGET_STEP_PX),
        h: need.h.next_multiple_of(TARGET_STEP_PX),
    }
}

fn area(size: Size) -> u64 {
    u64::from(size.w) * u64::from(size.h)
}

/// The size of a texture made for `need`: stepped, and no smaller on either axis than `replaced`, the one
/// it takes the place of.
pub(crate) fn grown(need: Size, replaced: Option<Size>) -> Size {
    let old = replaced.unwrap_or(Size { w: 0, h: 0 });
    Size {
        w: stepped(need).w.max(old.w),
        h: stepped(need).h.max(old.h),
    }
}

/// Whether a device whose textures have sides of at most `max_side` makes one for `need`: neither side 0
/// or, stepped, above it.
pub(crate) fn is_usable(need: Size, max_side: u32) -> bool {
    let made = stepped(need);
    [made.w, made.h]
        .iter()
        .all(|side| (1..=max_side).contains(side))
}

/// Whether a frame that used `need` of a texture of `size` keeps it.
pub(crate) fn is_filled(need: Size, size: Size) -> bool {
    area(stepped(need)) * FILLED_SHARE >= area(size)
}

/// Whether a texture of `size` has room for `need`.
pub(crate) fn holds(size: Size, need: Size) -> bool {
    need.w <= size.w && need.h <= size.h
}

#[cfg(test)]
mod tests;
