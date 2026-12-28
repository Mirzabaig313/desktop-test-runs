//! Whether a device can run the glass pass. The specification asks every device for what is checked
//! here, except for an image with views in two formats, so this only refuses broken drivers.

use ash::vk;

use super::super::device::Gpu;
use super::super::timing::TimestampClock;
use super::image::{DRAWN_FORMAT, LEVEL_FORMAT, USAGE};
use crate::draw_plan::glass::TARGET_STEP_PX;
use crate::glass::DEEPEST_LEVEL;

/// Enough for the glass of the widest phone. A surface that needs more than the device allows turns
/// the pass off when it is drawn.
const MIN_IMAGE_SIDE_PX: u32 = 4096;

const _: () = assert!(MIN_IMAGE_SIDE_PX.is_multiple_of(TARGET_STEP_PX));

/// The longest side of an image that a framebuffer can hold too.
pub(super) fn longest_side(limits: &vk::PhysicalDeviceLimits) -> u32 {
    let drawn = limits
        .max_framebuffer_width
        .min(limits.max_framebuffer_height);
    limits.max_image_dimension2_d.min(drawn)
}

/// What the device supports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Support {
    /// For images of [`LEVEL_FORMAT`].
    pub(super) level: vk::FormatFeatureFlags,
    /// For views of [`DRAWN_FORMAT`].
    pub(super) drawn: vk::FormatFeatureFlags,
    /// The most mip levels of a target.
    pub(super) mips: u32,
    /// The longest side of an image with views in both formats, 0 when there is none.
    pub(super) page_side: u32,
}

impl Support {
    /// Without a `clock` the pass does not run, since nothing would tell that it is too much for
    /// the device.
    pub(super) fn draws_glass(self, clock: Option<TimestampClock>) -> bool {
        let sampled = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR
            | vk::FormatFeatureFlags::COLOR_ATTACHMENT;
        self.level.contains(sampled)
            && self
                .drawn
                .contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND)
            && self.mips >= u32::from(DEEPEST_LEVEL)
            && self.page_side >= MIN_IMAGE_SIDE_PX
            && clock.is_some()
    }
}

/// A failed query counts as not supported.
///
/// # Safety
/// `gpu` is valid.
pub(super) unsafe fn of(gpu: &Gpu) -> Support {
    let (instance, physical) = (&gpu.instance, gpu.physical);
    let features = |format| {
        // SAFETY: valid instance and physical device (caller).
        unsafe { instance.get_physical_device_format_properties(physical, format) }
            .optimal_tiling_features
    };
    let image = |flags| {
        // SAFETY: as above.
        unsafe {
            instance.get_physical_device_image_format_properties(
                physical,
                LEVEL_FORMAT,
                vk::ImageType::TYPE_2D,
                vk::ImageTiling::OPTIMAL,
                USAGE,
                flags,
            )
        }
        .unwrap_or_default()
    };
    let page = image(vk::ImageCreateFlags::MUTABLE_FORMAT).max_extent;
    Support {
        level: features(LEVEL_FORMAT),
        drawn: features(DRAWN_FORMAT),
        mips: image(vk::ImageCreateFlags::empty()).max_mip_levels,
        page_side: page.width.min(page.height).min(longest_side(&gpu.limits)),
    }
}
