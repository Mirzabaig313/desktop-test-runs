//! What an incremental present carries: the rectangles of `VkPresentRegionsKHR`.
//!
//! The rectangles are the area "changed since the last image was presented": this frame's own
//! damage ([`crate::damage::DamageTracker::frame_damage`]), not the union an acquired image
//! redraws. They are in the image's own pixels, each cut to the swapchain's extent, which is the
//! valid usage of `VkRectLayerKHR` (offset plus extent inside the image). Their `y` is measured
//! from the corner the platform reads it from ([`RegionOrigin`]): the surface chooses it
//! ([`PlatformSurface::region_origin`](super::PlatformSurface::region_origin)), the top edge by
//! default, the space the renderer draws in. The pure part is here; the Vulkan calls are in
//! `Draw::present`.
//!
//! No region is passed (the present is the one without the extension) for full damage, for a
//! frame with no damage record, for a region with no pixel, and where [`select_present_region`]
//! withholds it (below): `VkPresentRegionKHR` reads zero rectangles as "the entire image
//! changed", so an unchanged frame cannot be a list of none, and a present with no region is
//! always correct.
//!
//! The specification words the rectangles as relative to the surface's `currentTransform`,
//! regardless of the swapchain's `preTransform`, which the presentation engine applies to them.
//! The rectangles here are in the image's own upright pixels, which is that while
//! `currentTransform` and `preTransform` are both `IDENTITY`. `currentTransform` is read once,
//! when the swapchain is made, and a turn of the phone that keeps the extent (180 degrees) does
//! not make the swapchain again, so a stored value goes stale. A wrong region leaves stale pixels
//! on the screen, so a region is passed only when the swapchain's pre-transform is `IDENTITY`
//! and the swapchain's last present and this frame's acquire both returned plain success
//! ([`PresentSignal`]).
//! Android 10 and later return `SUBOPTIMAL` from a present on every frame while the
//! pre-transform differs from the window's transform hint, which is the rotated case under
//! `IDENTITY` (`select::suboptimal_needs_recreate` documents it). That mapping is the documented
//! Android behaviour; it is not confirmed on a device. The first present after a turn can still
//! carry a region if neither its acquire nor the present before it returned `SUBOPTIMAL`.
//! Whether a compositor expects the image's own coordinates while `currentTransform` is a
//! rotation is not confirmed on a device either.

use ash::vk;

use super::surface::RegionOrigin;
use crate::clip::PixelRect;
use crate::damage::{Damage, MAX_DAMAGE_RECTS};

/// The rectangles of one present's region, in a fixed array: a frame's damage holds at most
/// [`MAX_DAMAGE_RECTS`], so no heap is used.
pub(super) struct PresentRegion {
    rects: [vk::RectLayerKHR; MAX_DAMAGE_RECTS],
    len: usize,
}

impl PresentRegion {
    /// The region of a frame whose own damage is `damage`, for a swapchain whose images are
    /// `extent` pixels, with each rectangle's `y` measured from `origin`. `None` when the
    /// present passes no region.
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
                // A region holds at most `MAX_DAMAGE_RECTS` rectangles, so the array has room.
                listed.rects[listed.len] = clipped;
                listed.len += 1;
            }
        }
        // Zero rectangles would read as "the entire image changed".
        (listed.len > 0).then_some(listed)
    }

    /// The rectangles, none empty and each inside the image.
    pub(super) fn rects(&self) -> &[vk::RectLayerKHR] {
        &self.rects[..self.len]
    }
}

/// What a swapchain's acquires and presents have said about whether the window is rotated: a
/// result of `SUBOPTIMAL` is the only sign the backend gets (module doc). The default is a
/// swapchain nothing was presented on, which allows no region; each swapchain starts there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PresentSignal {
    /// The last present of the swapchain: `Some(suboptimal)` for one that went through, `None`
    /// for none yet or one that returned an error.
    last_present: Option<bool>,
    /// Whether the acquire of the frame being presented returned `SUBOPTIMAL`.
    acquire_suboptimal: bool,
}

impl PresentSignal {
    /// An acquire of the swapchain returned `suboptimal`.
    pub(super) fn after_acquire(&mut self, suboptimal: bool) {
        self.acquire_suboptimal = suboptimal;
    }

    /// A present of the swapchain returned `result` (`Ok(true)` is `SUBOPTIMAL`).
    pub(super) fn after_present(&mut self, result: Result<bool, vk::Result>) {
        self.last_present = result.ok();
    }

    /// Whether a region may be passed: the last present went through plainly and so did this
    /// frame's acquire.
    fn is_plain(&self) -> bool {
        self.last_present == Some(false) && !self.acquire_suboptimal
    }
}

/// The swapchain a present goes to, as far as passing a region depends on it.
#[derive(Clone, Copy, Debug)]
pub(super) struct PresentTarget {
    /// The images' extent in pixels.
    pub extent: (u32, u32),
    /// The pre-transform the swapchain was made with. The valid usage of `VkRectLayerKHR`
    /// bounds each rectangle "after being transformed according to the `preTransform`", and
    /// [`PresentRegion::of`] cuts to the image's own extent, which is that bound only under
    /// `IDENTITY`.
    pub pre_transform: vk::SurfaceTransformFlagsKHR,
    /// What the swapchain's acquires and presents have said.
    pub signal: PresentSignal,
}

/// The region a present passes: `None` unless the device was made with the extension
/// (`enabled`), there is a swapchain (`target`) made with the `IDENTITY` pre-transform whose
/// acquires and presents show no rotation ([`PresentSignal`]), and `damage` (the frame's own,
/// `None` when no frame is pending) lists a region ([`PresentRegion::of`]), with each
/// rectangle's `y` measured from `origin`, the surface's.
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

/// `rect` cut to an image of `width` by `height` pixels, as a layer-0 rectangle with its `y`
/// measured from `origin`; `None` when nothing of it lies inside the image. The cut comes first:
/// the flip needs the rectangle's bottom edge inside the image.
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
    // From the bottom, the rectangle's `y` is the distance from the image's bottom edge to the
    // rectangle's bottom edge: `height - rect.y - clipped height`, which is `height - bottom`.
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
