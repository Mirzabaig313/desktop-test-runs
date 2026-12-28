//! Choices about the surface and the device, without Vulkan calls.

use std::cmp::Reverse;

use ash::vk;

use crate::backend::RenderError;
use crate::geometry::Size;

/// The surface's current extent, or `wanted` within the supported range when the surface leaves it
/// open.
pub(crate) fn choose_extent(
    caps_current: (u32, u32),
    caps_min: (u32, u32),
    caps_max: (u32, u32),
    wanted: Size,
) -> (u32, u32) {
    // `u32::MAX` means that the swapchain decides (`VkSurfaceCapabilitiesKHR`).
    if caps_current.0 != u32::MAX {
        return caps_current;
    }
    (
        wanted.w.clamp(caps_min.0, caps_max.0.max(caps_min.0)),
        wanted.h.clamp(caps_min.1, caps_max.1.max(caps_min.1)),
    )
}

/// Whether the surface did not give the size the host asked for.
pub(crate) fn extent_mismatch(chosen: (u32, u32), wanted: Size) -> bool {
    chosen != (wanted.w, wanted.h)
}

/// Whether the frame just drawn may not match the surface.
pub(crate) fn frame_is_stale(
    recreate: bool,
    swapchain_extent: Option<(u32, u32)>,
    wanted: Size,
) -> bool {
    recreate || swapchain_extent.is_some_and(|e| extent_mismatch(e, wanted))
}

/// An sRGB format, so that the hardware encodes the shaders' linear output.
pub(crate) fn choose_format(available: &[(i32, i32)]) -> Option<(i32, i32)> {
    let space = vk::ColorSpaceKHR::SRGB_NONLINEAR.as_raw();
    [vk::Format::R8G8B8A8_SRGB, vk::Format::B8G8R8A8_SRGB]
        .into_iter()
        .map(|f| (f.as_raw(), space))
        .find(|want| available.contains(want))
}

/// The backend needs Vulkan 1.1.
pub(crate) fn check_api_version(v: u32) -> Result<(), RenderError> {
    let (major, minor) = (vk::api_version_major(v), vk::api_version_minor(v));
    if major > 1 || (major == 1 && minor >= 1) {
        Ok(())
    } else {
        Err(RenderError::Unsupported("vulkan 1.1"))
    }
}

/// The newest version this backend asks for.
pub(crate) const NEWEST_API_VERSION: u32 = vk::make_api_version(0, 1, 4, 0);

/// The version to ask for when the loader or device reports `available`. The patch number is always
/// 0.
pub(crate) fn requested_api_version(available: u32) -> u32 {
    let as_pair = |v: u32| (vk::api_version_major(v), vk::api_version_minor(v));
    let (major, minor) = as_pair(available).min(as_pair(NEWEST_API_VERSION));
    vk::make_api_version(0, major, minor, 0)
}

/// The order in which devices are preferred, lowest first: by type, then the newest version. An
/// integrated GPU draws a UI with less power than a discrete one, and a CPU device (Mesa's
/// lavapipe) is the last resort.
pub(crate) fn rank_device((kind, version): (vk::PhysicalDeviceType, u32)) -> (u8, Reverse<u32>) {
    let by_type = match kind {
        vk::PhysicalDeviceType::INTEGRATED_GPU => 0,
        vk::PhysicalDeviceType::DISCRETE_GPU => 1,
        vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
        vk::PhysicalDeviceType::CPU => 4,
        _ => 3,
    };
    (by_type, Reverse(requested_api_version(version)))
}

/// The index of the device to open. Each entry is a device that can present. The first one wins a
/// tie.
pub(crate) fn choose_device(devices: &[(vk::PhysicalDeviceType, u32)]) -> Option<usize> {
    (0..devices.len()).min_by_key(|&i| rank_device(devices[i]))
}

/// The first memory type in `type_bits` with all flags of `want`.
pub(crate) fn find_memory_type(type_bits: u32, props: &[u32], want: u32) -> Option<u32> {
    (0..props.len().min(32))
        .find(|&i| type_bits & (1 << i) != 0 && props[i] & want == want)
        .and_then(|i| u32::try_from(i).ok())
}

/// The memory type for a buffer the host reads back, and whether it is `HOST_COHERENT`. Cached
/// memory comes first, since host reads from uncached memory are slow. A type that is not coherent
/// needs an invalidate before the read and a flush after a write.
#[cfg(any(test, feature = "lab"))]
pub(crate) fn pick_readback_memory(type_bits: u32, props: &[u32]) -> Option<(u32, bool)> {
    let visible = vk::MemoryPropertyFlags::HOST_VISIBLE.as_raw();
    let cached = vk::MemoryPropertyFlags::HOST_CACHED.as_raw();
    let coherent = vk::MemoryPropertyFlags::HOST_COHERENT.as_raw();
    [
        visible | cached | coherent,
        visible | cached,
        visible | coherent,
    ]
    .into_iter()
    .find_map(|want| find_memory_type(type_bits, props, want))
    .map(|index| (index, props[index as usize] & coherent != 0))
}

/// The surface's minimum image count, but at least two and at most `max` (0 means no limit).
///
/// The minimum already counts the images the compositor holds. One more is enough, since the frame
/// loop presents each image before it acquires the next. An extra image would only add latency and
/// the memory of a full screen.
pub(crate) fn choose_image_count(min: u32, max: u32) -> u32 {
    let n = min.max(2);
    if max == 0 { n } else { n.min(max) }
}

/// `COLOR_ATTACHMENT`, and `TRANSFER_SRC` when it is wanted and the surface allows it.
pub(crate) fn choose_image_usage(wants_transfer_src: bool, supported: u32) -> ImageUsage {
    let colour = vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw();
    let transfer_src = vk::ImageUsageFlags::TRANSFER_SRC.as_raw();
    let granted = wants_transfer_src && supported & transfer_src != 0;
    ImageUsage {
        flags: if granted {
            colour | transfer_src
        } else {
            colour
        },
        transfer_src: granted,
    }
}

/// The usage of the swapchain's images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageUsage {
    /// `VkImageUsageFlags`.
    pub flags: u32,
    /// Whether `flags` has `TRANSFER_SRC`.
    pub transfer_src: bool,
}

/// `INHERIT` (often the only choice on Android), then `OPAQUE`, then anything supported.
pub(crate) fn choose_composite_alpha(supported: u32) -> Option<u32> {
    let inherit = vk::CompositeAlphaFlagsKHR::INHERIT.as_raw();
    let opaque = vk::CompositeAlphaFlagsKHR::OPAQUE.as_raw();
    [inherit, opaque]
        .into_iter()
        .find(|m| supported & m != 0)
        .or_else(|| (supported != 0).then(|| 1 << supported.trailing_zeros()))
}

/// `IDENTITY` when the surface supports it, so that the compositor rotates the output, otherwise
/// the current transform. The values are `VkSurfaceTransformFlagsKHR`.
pub(crate) fn choose_pre_transform(supported: u32, current: u32) -> u32 {
    let identity = vk::SurfaceTransformFlagsKHR::IDENTITY.as_raw();
    if supported & identity != 0 {
        identity
    } else {
        current
    }
}

/// Whether a `VK_SUBOPTIMAL_KHR` calls for a new swapchain. Android 10 and later report it on every
/// present while the window is rotated against the pre-transform, so only a changed size counts.
pub(crate) fn suboptimal_needs_recreate(
    current_extent: (u32, u32),
    swapchain_extent: (u32, u32),
) -> bool {
    current_extent.0 != u32::MAX && current_extent != swapchain_extent
}

/// Whether a bounded wait ran out. The semaphore and the fence are untouched then, so the frame can
/// be skipped.
pub(crate) fn is_wait_timeout(r: vk::Result) -> bool {
    r == vk::Result::TIMEOUT || r == vk::Result::NOT_READY
}

#[cfg(test)]
mod tests;
