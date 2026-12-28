//! What the frame loops of all backends share.

#[cfg(any(test, feature = "lab"))]
use crate::damage::{Damage, Region};

pub(crate) const FRAMES_IN_FLIGHT: u32 = 2;
/// Instance memory, split evenly between the frames in flight.
pub(crate) const RING_BYTES: u64 = 4 << 20;

/// Which atlases are ready to sample. Glyphs of the other kind are skipped.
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
    /// The whole surface, cleared first.
    Clear,
    /// Partial redraw: the region's bounding box, over what the image already holds.
    #[cfg(any(test, feature = "lab"))]
    Load(Region),
}

#[cfg(any(test, feature = "lab"))]
impl PassPlan {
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
