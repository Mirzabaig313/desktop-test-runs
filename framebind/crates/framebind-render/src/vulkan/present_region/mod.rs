//! The rectangles of an incremental present (`VkPresentRegionsKHR`): what this frame changed, not
//! what the acquired image had to redraw.
//!
//! A present without a region is always correct, while a wrong region leaves stale pixels on the
//! screen. So a region is passed only when the window is surely not rotated. The specification
//! gives the rectangles relative to the surface's `currentTransform`, and a turn by 180 degrees
//! changes that without a new swapchain. Android 10 and later then return `SUBOPTIMAL` from every
//! present, so a region needs the `IDENTITY` pre-transform and plain success from the last present
//! and this frame's acquire ([`PresentSignal`]). The first present after a turn can still carry
//! one. Not checked on a device.

use ash::vk;

use super::surface::RegionOrigin;
use crate::clip::PixelRect;
use crate::damage::{Damage, MAX_DAMAGE_RECTS};

/// The rectangles of one present.
pub(super) struct PresentRegion {
    rects: [vk::RectLayerKHR; MAX_DAMAGE_RECTS],
    len: usize,
}

impl PresentRegion {
    /// `damage` is the frame's own, and `extent` is the size of the images. `None` when there is
    /// nothing to pass.
    pub(super) fn of(
        damage: Option<Damage>,
        extent: (u32, u32),
        origin: RegionOrigin,
    ) -> Option<Self> {
        let Some(Damage::Region(region)) = damage else {
            return None;
        };
        let mut listed = Self {
            rects: [vk::RectLayerKHR::default(); MAX_DAMAGE_RECTS],
            len: 0,
        };
        for rect in region.rects() {
            if let Some(clipped) = clip_to_image(rect, extent, origin) {
                listed.rects[listed.len] = clipped;
                listed.len += 1;
            }
        }
        // Vulkan reads zero rectangles as "the entire image changed".
        (listed.len > 0).then_some(listed)
    }

    /// None is empty, and each lies inside the image.
    pub(super) fn rects(&self) -> &[vk::RectLayerKHR] {
        &self.rects[..self.len]
    }
}

/// Whether the window looks rotated, which only shows as `SUBOPTIMAL` results. A new swapchain
/// allows no region until something was presented on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PresentSignal {
    /// Whether the last present was suboptimal. `None` before the first and after an error.
    last_present: Option<bool>,
    /// Whether this frame's acquire was suboptimal.
    acquire_suboptimal: bool,
}

impl PresentSignal {
    pub(super) fn after_acquire(&mut self, suboptimal: bool) {
        self.acquire_suboptimal = suboptimal;
    }

    /// `Ok(true)` is `SUBOPTIMAL`.
    pub(super) fn after_present(&mut self, result: Result<bool, vk::Result>) {
        self.last_present = result.ok();
    }

    fn is_plain(&self) -> bool {
        self.last_present == Some(false) && !self.acquire_suboptimal
    }
}

/// What passing a region depends on in the swapchain.
#[derive(Clone, Copy, Debug)]
pub(super) struct PresentTarget {
    pub extent: (u32, u32),
    /// The rectangles are bounded by the image after this transform. [`PresentRegion::of`] cuts to
    /// the image itself, so it must be `IDENTITY`.
    pub pre_transform: vk::SurfaceTransformFlagsKHR,
    pub signal: PresentSignal,
}

/// The region a present passes. `enabled` is whether the device has the extension.
pub(super) fn select_present_region(
    enabled: bool,
    damage: Option<Damage>,
    target: Option<&PresentTarget>,
    origin: RegionOrigin,
) -> Option<PresentRegion> {
    let target = target.filter(|t| {
        enabled && t.pre_transform == vk::SurfaceTransformFlagsKHR::IDENTITY && t.signal.is_plain()
    })?;
    PresentRegion::of(damage, target.extent, origin)
}

/// Cuts `rect` to the image and measures its `y` from `origin`. `None` when nothing is left.
fn clip_to_image(
    rect: &PixelRect,
    (width, height): (u32, u32),
    origin: RegionOrigin,
) -> Option<vk::RectLayerKHR> {
    let right = rect.x.saturating_add(rect.w).min(width);
    let bottom = rect.y.saturating_add(rect.h).min(height);
    if rect.x >= right || rect.y >= bottom {
        return None;
    }
    // The distance between the two bottom edges.
    let y = match origin {
        RegionOrigin::TopLeft => rect.y,
        RegionOrigin::BottomLeft => height - bottom,
    };
    Some(vk::RectLayerKHR {
        offset: vk::Offset2D {
            x: i32::try_from(rect.x).ok()?,
            y: i32::try_from(y).ok()?,
        },
        extent: vk::Extent2D {
            width: right - rect.x,
            height: bottom - rect.y,
        },
        layer: 0,
    })
}

#[cfg(test)]
mod tests;
