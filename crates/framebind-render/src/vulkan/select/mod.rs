//! Pure decisions about surface and device properties, kept free of Vulkan
//! calls so they can be tested without a GPU.

use std::cmp::Reverse;

use ash::vk;

use crate::backend::RenderError;
use crate::geometry::Size;

/// Swapchain extent: the surface's current extent when it defines one,
/// otherwise the wanted size clamped to the supported range.
pub(crate) fn choose_extent(
    caps_current: (u32, u32),
    caps_min: (u32, u32),
    caps_max: (u32, u32),
    wanted: Size,
) -> (u32, u32) {
    // 0xFFFFFFFF means "the swapchain decides" (spec: VkSurfaceCapabilitiesKHR).
    if caps_current.0 != u32::MAX {
        return caps_current;
    }
    (
        wanted.w.clamp(caps_min.0, caps_max.0.max(caps_min.0)),
        wanted.h.clamp(caps_min.1, caps_max.1.max(caps_min.1)),
    )
}

/// Whether the swapchain extent differs from the size the host asked for
/// (the surface's current extent wins over the requested size).
pub(crate) fn extent_mismatch(chosen: (u32, u32), wanted: Size) -> bool {
    chosen != (wanted.w, wanted.h)
}

/// Whether the frame just drawn may not match the surface: the swapchain is due for
/// recreation, or its extent differs from the size asked for.
pub(crate) fn frame_is_stale(
    recreate: bool,
    swapchain_extent: Option<(u32, u32)>,
    wanted: Size,
) -> bool {
    recreate || swapchain_extent.is_some_and(|e| extent_mismatch(e, wanted))
}

/// Picks an sRGB swapchain format so the hardware encodes our linear output:
/// `R8G8B8A8_SRGB`, then `B8G8R8A8_SRGB`, both in `SRGB_NONLINEAR`.
pub(crate) fn choose_format(available: &[(i32, i32)]) -> Option<(i32, i32)> {
    let space = vk::ColorSpaceKHR::SRGB_NONLINEAR.as_raw();
    [vk::Format::R8G8B8A8_SRGB, vk::Format::B8G8R8A8_SRGB]
        .into_iter()
        .map(|f| (f.as_raw(), space))
        .find(|want| available.contains(want))
}

/// The backend needs Vulkan 1.1 (instance and device).
pub(crate) fn check_api_version(v: u32) -> Result<(), RenderError> {
    let (major, minor) = (vk::api_version_major(v), vk::api_version_minor(v));
    if major > 1 || (major == 1 && minor >= 1) {
        Ok(())
    } else {
        Err(RenderError::Unsupported("vulkan 1.1"))
    }
}

/// The newest Vulkan version this backend asks for. Vulkan 1.1 stays the
/// floor ([`check_api_version`]); a phone with a newer driver gets the newer
/// instance and device version, so newer features can be turned on where the
/// driver has them without dropping older phones.
pub(crate) const NEWEST_API_VERSION: u32 = vk::make_api_version(0, 1, 4, 0);

/// The version to request from a loader or device reporting `available`: the
/// lower of the two, as `major.minor.0` (patch and variant are not part of
/// what an application asks for).
pub(crate) fn requested_api_version(available: u32) -> u32 {
    let as_pair = |v: u32| (vk::api_version_major(v), vk::api_version_minor(v));
    let (major, minor) = as_pair(available).min(as_pair(NEWEST_API_VERSION));
    vk::make_api_version(0, major, minor, 0)
}

/// The place of a physical device among the ones that can present, the lowest first: its type,
/// then the newest version this backend asks of it ([`requested_api_version`], so two devices
/// past [`NEWEST_API_VERSION`] are equal). An integrated GPU comes before a discrete one because
/// it draws a UI at lower power, and a CPU device (Mesa's `lavapipe`) comes last, so it is used
/// only when no other device can present. A type Vulkan adds later counts as `OTHER`.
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

/// The index of the device to open among `devices`, the type and the reported version of each
/// one that can present, in enumeration order: the lowest [`rank_device`], the first enumerated
/// on a tie. `None` only for an empty list, so one device is taken whatever its type.
pub(crate) fn choose_device(devices: &[(vk::PhysicalDeviceType, u32)]) -> Option<usize> {
    // `min_by_key` gives the first of equal elements.
    (0..devices.len()).min_by_key(|&i| rank_device(devices[i]))
}

/// First memory type allowed by `type_bits` whose flags include all of `want`.
pub(crate) fn find_memory_type(type_bits: u32, props: &[u32], want: u32) -> Option<u32> {
    (0..props.len().min(32))
        .find(|&i| type_bits & (1 << i) != 0 && props[i] & want == want)
        .and_then(|i| u32::try_from(i).ok())
}

/// The memory type for a buffer the host reads after the GPU wrote it (the lab's readback), and
/// whether that type is `HOST_COHERENT`. A host read of device-written memory is slow from
/// uncached memory, so the first choice is `HOST_VISIBLE | HOST_CACHED` (with `HOST_COHERENT` if
/// a type has it); the fallback is `HOST_VISIBLE | HOST_COHERENT`. A cached type that is not
/// coherent needs an invalidate before the read and a flush after the host writes it.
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

/// The surface's minimum image count (at least two), within `max` (0 = no limit).
///
/// The minimum already counts the images the compositor holds: on Android it is the window's
/// undequeued buffers plus one for the app. That one is enough because the frame loop
/// (`flow::FrameLoop`) holds at most one acquired image: each draw acquires one image and
/// presents it before the next acquire, so no image is ever acquired while another waits. With
/// FIFO present an extra image would only let the app run a frame further ahead of the
/// display, at the cost of one full-screen image (14 MB on the maintainer's phone, with no
/// change in frame times). An acquire that waits longer for an image because of this is
/// bounded like any other: after `WAIT_TIMEOUT_NS` the frame is skipped with
/// `WARN_ACQUIRE_TIMEOUT` and drawn again later.
pub(crate) fn choose_image_count(min: u32, max: u32) -> u32 {
    let n = min.max(2);
    if max == 0 { n } else { n.min(max) }
}

/// What the swapchain's images are used for: the colour attachment today, plus `TRANSFER_SRC`
/// when the lab's retention check asks for it and the surface's `supportedUsageFlags` has it.
/// With `wants_transfer_src` false the result is exactly the usage every swapchain had before
/// the check existed, whatever the surface supports.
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

/// The usage [`choose_image_usage`] chose, as `VkImageUsageFlags` bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImageUsage {
    /// The bits the swapchain is created with.
    pub flags: u32,
    /// Whether `TRANSFER_SRC` is among them.
    pub transfer_src: bool,
}

/// `INHERIT` (often the only choice on Android), then `OPAQUE`, then any
/// supported mode so a picky driver still gets a swapchain.
pub(crate) fn choose_composite_alpha(supported: u32) -> Option<u32> {
    let inherit = vk::CompositeAlphaFlagsKHR::INHERIT.as_raw();
    let opaque = vk::CompositeAlphaFlagsKHR::OPAQUE.as_raw();
    [inherit, opaque]
        .into_iter()
        .find(|m| supported & m != 0)
        .or_else(|| (supported != 0).then(|| 1 << supported.trailing_zeros()))
}

/// `IDENTITY` when the surface supports it, so the compositor rotates our
/// upright output (the backend does no pre-rotation); otherwise the surface's
/// current transform. Raw `VkSurfaceTransformFlagsKHR` bits.
pub(crate) fn choose_pre_transform(supported: u32, current: u32) -> u32 {
    let identity = vk::SurfaceTransformFlagsKHR::IDENTITY.as_raw();
    if supported & identity != 0 {
        identity
    } else {
        current
    }
}

/// Whether a `VK_SUBOPTIMAL_KHR` result warrants rebuilding the swapchain.
/// Android 10+ reports SUBOPTIMAL on every present while the pre-transform
/// differs from the window's transform hint, so only a changed size counts;
/// an undefined current extent (`0xFFFFFFFF`) counts as unchanged. Rotation
/// still recreates through `resize()` and `VK_ERROR_OUT_OF_DATE_KHR`.
pub(crate) fn suboptimal_needs_recreate(
    current_extent: (u32, u32),
    swapchain_extent: (u32, u32),
) -> bool {
    current_extent.0 != u32::MAX && current_extent != swapchain_extent
}

/// True for the results of a bounded wait (`vkWaitForFences`,
/// `vkAcquireNextImageKHR`) that mean "not yet": the frame is skipped, not
/// failed. Neither result signals the acquire semaphore or touches the fence.
pub(crate) fn is_wait_timeout(r: vk::Result) -> bool {
    r == vk::Result::TIMEOUT || r == vk::Result::NOT_READY
}

#[cfg(test)]
mod tests;
