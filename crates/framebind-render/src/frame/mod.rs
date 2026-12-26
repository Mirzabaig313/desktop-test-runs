//! What every backend's frame loop shares, with no graphics API in it: how many frames are in
//! flight, the instance ring they split, which atlases a frame may sample, and what part of the
//! surface a frame redraws.

#[cfg(any(test, feature = "lab"))]
use crate::damage::{Damage, Region};

pub(crate) const FRAMES_IN_FLIGHT: u32 = 2;
/// Host-visible instance memory, split evenly between frames in flight.
pub(crate) const RING_BYTES: u64 = 4 << 20;

/// Which atlases a batch of glyphs may sample: a glyph kind whose atlas is not usable is
/// skipped.
#[derive(Clone, Copy)]
pub(crate) struct AtlasUse {
    pub grey: bool,
    pub color: bool,
}

/// What a frame redraws.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PassPlan {
    /// The whole surface, with the production pass.
    Clear,
    /// The region's bounding box, with the pass that loads: partial redraw, the lab's.
    #[cfg(any(test, feature = "lab"))]
    Load(Region),
}

#[cfg(any(test, feature = "lab"))]
impl PassPlan {
    /// The plan for an image whose damage is `damage`: full damage clears, a region loads.
    #[cfg_attr(
        target_os = "ios",
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) fn of(damage: Damage) -> Self {
        match damage {
            Damage::Full => PassPlan::Clear,
            Damage::Region(region) => PassPlan::Load(region),
        }
    }
}

#[cfg(test)]
mod tests;
