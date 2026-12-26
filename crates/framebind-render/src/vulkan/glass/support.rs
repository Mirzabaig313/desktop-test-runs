//! What the glass pass asks of a device beyond Vulkan 1.1: that its images can be drawn on, blended on and
//! sampled with a linear filter in both formats, and that one image can be seen in both.
//!
//! The specification asks every device for the two formats' features and leaves views of another format to
//! the driver's answer about such an image, so this refuses broken drivers rather than old phones.

use ash::vk;

use super::super::device::Gpu;
use super::super::timing::TimestampClock;
use super::image::{DRAWN_FORMAT, LEVEL_FORMAT, USAGE};
use crate::draw_plan::glass::TARGET_STEP_PX;
use crate::glass::DEEPEST_LEVEL;

/// The least side of an image a device must make: the widest phone's glass with its reach fits. A surface
/// whose image is larger than a device makes turns the pass off when it comes.
const MIN_IMAGE_SIDE_PX: u32 = 4096;

const _: () = assert!(MIN_IMAGE_SIDE_PX.is_multiple_of(TARGET_STEP_PX));

/// The longest side of an image a device both makes and draws on: a framebuffer has limits of its own.
pub(super) fn longest_side(limits: &vk::PhysicalDeviceLimits) -> u32 {
    let drawn = limits
        .max_framebuffer_width
        .min(limits.max_framebuffer_height);
    limits.max_image_dimension2_d.min(drawn)
}

/// What a device answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Support {
    /// The features of an image of [`LEVEL_FORMAT`].
    pub(super) level: vk::FormatFeatureFlags,
    /// Those of a view of [`DRAWN_FORMAT`].
    pub(super) drawn: vk::FormatFeatureFlags,
    /// The most mip levels of a target's image.
    pub(super) mips: u32,
    /// The longest side of the page, which has a view of the other format; 0 when the device makes none.
    pub(super) page_side: u32,
}

impl Support {
    /// Whether the device runs the pass, with `clock` its GPU's clock. One that gives no GPU time does not:
    /// nothing would say that the pass is too much for it.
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

/// What `gpu` answers. A question it answers with an error is one it does not support.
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
