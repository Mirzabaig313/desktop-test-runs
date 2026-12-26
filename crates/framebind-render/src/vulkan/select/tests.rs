use super::*;

const RGBA_SRGB: i32 = 43;
const BGRA_SRGB: i32 = 50;
const RGBA_UNORM: i32 = 37;
const NONLINEAR: i32 = 0;

#[test]
fn choose_extent_uses_current_when_defined() {
    assert_eq!(
        choose_extent((1080, 2400), (1, 1), (4096, 4096), Size { w: 10, h: 10 }),
        (1080, 2400)
    );
}

#[test]
fn choose_extent_clamps_wanted_when_current_is_undefined() {
    let undefined = (u32::MAX, u32::MAX);
    assert_eq!(
        choose_extent(undefined, (1, 1), (4096, 4096), Size { w: 5000, h: 100 }),
        (4096, 100)
    );
    assert_eq!(
        choose_extent(undefined, (16, 16), (4096, 4096), Size { w: 0, h: 8 }),
        (16, 16)
    );
}

/// Wayland: the surface reports no size of its own, so the window's size is the swapchain's.
#[test]
fn an_undefined_extent_takes_the_wanted_size() {
    let undefined = (u32::MAX, u32::MAX);
    let wanted = Size { w: 1024, h: 720 };
    let chosen = choose_extent(undefined, (1, 1), (16_384, 16_384), wanted);
    assert_eq!(chosen, (1024, 720));
    // The swapchain made at that size matches what the host asked for.
    assert!(!extent_mismatch(chosen, wanted));
}

#[test]
fn extent_mismatch_compares_with_the_requested_size() {
    let wanted = Size { w: 1080, h: 2400 };
    assert!(!extent_mismatch((1080, 2400), wanted));
    assert!(extent_mismatch((2400, 1080), wanted));
    assert!(extent_mismatch((1080, 2399), wanted));
}

#[test]
fn stale_when_recreating_or_sized_differently() {
    let wanted = Size { w: 2400, h: 1080 };
    assert!(!frame_is_stale(false, Some((2400, 1080)), wanted));
    assert!(frame_is_stale(true, Some((2400, 1080)), wanted));
    // Rotation: the swapchain was made at the old (portrait) extent.
    assert!(frame_is_stale(false, Some((1080, 2400)), wanted));
    assert!(!frame_is_stale(false, None, wanted));
}

#[test]
fn prefers_rgba_srgb_then_bgra_srgb() {
    let both = [
        (RGBA_UNORM, NONLINEAR),
        (BGRA_SRGB, NONLINEAR),
        (RGBA_SRGB, NONLINEAR),
    ];
    assert_eq!(choose_format(&both), Some((RGBA_SRGB, NONLINEAR)));
    let bgra = [(RGBA_UNORM, NONLINEAR), (BGRA_SRGB, NONLINEAR)];
    assert_eq!(choose_format(&bgra), Some((BGRA_SRGB, NONLINEAR)));
}

#[test]
fn no_srgb_format_is_none() {
    assert_eq!(choose_format(&[]), None);
    assert_eq!(choose_format(&[(RGBA_UNORM, NONLINEAR)]), None);
    // An sRGB format in a non-sRGB color space does not count.
    assert_eq!(choose_format(&[(RGBA_SRGB, 1_000_104_001)]), None);
}

#[test]
fn rejects_vulkan_1_0() {
    assert!(matches!(
        check_api_version(vk::API_VERSION_1_0),
        Err(RenderError::Unsupported(_))
    ));
    assert!(check_api_version(vk::make_api_version(0, 1, 0, 290)).is_err());
    assert!(check_api_version(vk::API_VERSION_1_1).is_ok());
    assert!(check_api_version(vk::API_VERSION_1_3).is_ok());
    assert!(check_api_version(vk::make_api_version(0, 2, 0, 0)).is_ok());
}

#[test]
fn requests_the_newest_version_both_sides_have() {
    let v = |major, minor, patch| vk::make_api_version(0, major, minor, patch);
    assert_eq!(requested_api_version(v(1, 1, 128)), v(1, 1, 0));
    assert_eq!(requested_api_version(v(1, 3, 280)), v(1, 3, 0));
    assert_eq!(requested_api_version(v(1, 4, 0)), v(1, 4, 0));
    // A driver newer than this backend knows still gets 1.4.
    assert_eq!(requested_api_version(v(1, 9, 0)), v(1, 4, 0));
    assert_eq!(requested_api_version(v(2, 0, 0)), v(1, 4, 0));
}

const INTEGRATED: vk::PhysicalDeviceType = vk::PhysicalDeviceType::INTEGRATED_GPU;
const DISCRETE: vk::PhysicalDeviceType = vk::PhysicalDeviceType::DISCRETE_GPU;
const VIRTUAL: vk::PhysicalDeviceType = vk::PhysicalDeviceType::VIRTUAL_GPU;
const OTHER: vk::PhysicalDeviceType = vk::PhysicalDeviceType::OTHER;
const CPU: vk::PhysicalDeviceType = vk::PhysicalDeviceType::CPU;

#[test]
fn integrated_wins_over_discrete() {
    let (old, new) = (vk::API_VERSION_1_1, vk::API_VERSION_1_3);
    assert_eq!(
        choose_device(&[(DISCRETE, new), (INTEGRATED, old)]),
        Some(1)
    );
    assert_eq!(
        choose_device(&[(INTEGRATED, old), (DISCRETE, new)]),
        Some(0)
    );
}

#[test]
fn a_gpu_wins_over_a_newer_cpu_device() {
    let (old, new) = (vk::API_VERSION_1_1, vk::API_VERSION_1_3);
    for gpu in [INTEGRATED, DISCRETE, VIRTUAL, OTHER] {
        assert_eq!(choose_device(&[(CPU, new), (gpu, old)]), Some(1), "{gpu:?}");
        assert_eq!(choose_device(&[(gpu, old), (CPU, new)]), Some(0), "{gpu:?}");
        // At the newest version asked for the two tie, and the CPU device is listed first.
        let newest = NEWEST_API_VERSION;
        let tied = [(CPU, newest), (gpu, newest)];
        assert_eq!(choose_device(&tied), Some(1), "{gpu:?} at 1.4");
    }
}

#[test]
fn a_cpu_device_is_taken_when_alone() {
    assert_eq!(choose_device(&[(CPU, vk::API_VERSION_1_3)]), Some(0));
    assert_eq!(choose_device(&[]), None);
}

/// A phone: one device, opened whatever its type and version.
#[test]
fn a_single_device_is_always_taken() {
    for kind in [INTEGRATED, DISCRETE, VIRTUAL, OTHER, CPU] {
        for version in [vk::API_VERSION_1_1, NEWEST_API_VERSION] {
            assert_eq!(choose_device(&[(kind, version)]), Some(0), "{kind:?}");
        }
    }
}

#[test]
fn version_decides_within_a_type() {
    let (old, new) = (vk::API_VERSION_1_1, vk::API_VERSION_1_3);
    for kind in [INTEGRATED, DISCRETE, VIRTUAL, OTHER, CPU] {
        assert_eq!(choose_device(&[(kind, old), (kind, new)]), Some(1));
        assert_eq!(choose_device(&[(kind, new), (kind, old)]), Some(0));
    }
}

#[test]
fn enumeration_order_decides_a_full_tie() {
    let v = |minor, patch| vk::make_api_version(0, 1, minor, patch);
    assert_eq!(choose_device(&[(DISCRETE, v(3, 0)); 3]), Some(0));
    // The patch, and what is past the newest version asked for, are not compared.
    let patches = [(DISCRETE, v(3, 1)), (DISCRETE, v(3, 280))];
    assert_eq!(choose_device(&patches), Some(0));
    let past = [(DISCRETE, NEWEST_API_VERSION), (DISCRETE, v(9, 0))];
    assert_eq!(choose_device(&past), Some(0));
}

#[test]
fn device_types_rank_in_their_order() {
    let version = vk::API_VERSION_1_3;
    let ranked = [INTEGRATED, DISCRETE, VIRTUAL, OTHER, CPU].map(|k| rank_device((k, version)));
    assert!(ranked.is_sorted_by(|a, b| a < b), "{ranked:?}");
    // A type this backend does not know ranks as `OTHER`, so still before a CPU device.
    let unknown = vk::PhysicalDeviceType::from_raw(99);
    assert_eq!(
        rank_device((unknown, version)),
        rank_device((OTHER, version))
    );
}

#[test]
fn memory_type_respects_type_bits_and_flags() {
    const DEVICE_LOCAL: u32 = 0x1;
    const HOST_VISIBLE: u32 = 0x2;
    const HOST_COHERENT: u32 = 0x4;
    let props = [
        DEVICE_LOCAL,
        HOST_VISIBLE,
        HOST_VISIBLE | HOST_COHERENT,
        DEVICE_LOCAL,
    ];
    let host = HOST_VISIBLE | HOST_COHERENT;
    assert_eq!(find_memory_type(0b1111, &props, host), Some(2));
    assert_eq!(find_memory_type(0b1011, &props, host), None);
    assert_eq!(find_memory_type(0b1000, &props, DEVICE_LOCAL), Some(3));
    assert_eq!(find_memory_type(0b1111, &props, 0), Some(0));
    // Type bits beyond the property list are ignored.
    assert_eq!(find_memory_type(1 << 31, &props, 0), None);
}

#[test]
fn readback_memory_prefers_cached_then_coherent() {
    const DEVICE_LOCAL: u32 = 0x1;
    const HOST_VISIBLE: u32 = 0x2;
    const HOST_COHERENT: u32 = 0x4;
    const HOST_CACHED: u32 = 0x8;
    let coherent = HOST_VISIBLE | HOST_COHERENT;
    let cached = HOST_VISIBLE | HOST_CACHED;
    let both = HOST_VISIBLE | HOST_COHERENT | HOST_CACHED;
    // A cached and coherent type wins over a coherent one that comes first.
    let props = [DEVICE_LOCAL, coherent, both];
    assert_eq!(pick_readback_memory(0b111, &props), Some((2, true)));
    // A cached type that is not coherent wins over a coherent one: the caller invalidates.
    let props = [DEVICE_LOCAL, coherent, cached];
    assert_eq!(pick_readback_memory(0b111, &props), Some((2, false)));
    // The type bits decide what is allowed: without the cached type, the coherent one.
    assert_eq!(pick_readback_memory(0b011, &props), Some((1, true)));
    // No host-visible type at all, or none allowed.
    assert_eq!(pick_readback_memory(0b111, &[DEVICE_LOCAL]), None);
    assert_eq!(pick_readback_memory(0b001, &props), None);
    // Host-visible memory that is neither cached nor coherent is not used.
    assert_eq!(
        pick_readback_memory(0b11, &[DEVICE_LOCAL, HOST_VISIBLE]),
        None
    );
}

/// Maintainer's phone (2026-11-14): the driver's minimum (3) instead of minimum + 1 saved
/// one full-screen image (14 MB) with no change in frame times.
#[test]
fn image_count_is_the_minimum_at_least_two_within_max() {
    // At least two, whatever the driver says.
    assert_eq!(choose_image_count(0, 0), 2);
    assert_eq!(choose_image_count(1, 0), 2);
    // The driver's minimum as it is, never one more.
    assert_eq!(choose_image_count(2, 0), 2);
    assert_eq!(choose_image_count(3, 0), 3);
    assert_eq!(choose_image_count(2, 8), 2);
    // Within the maximum, which wins over the floor of two.
    assert_eq!(choose_image_count(3, 3), 3);
    assert_eq!(choose_image_count(1, 1), 1);
}

#[test]
fn composite_alpha_prefers_inherit_then_opaque() {
    let opaque = vk::CompositeAlphaFlagsKHR::OPAQUE.as_raw();
    let inherit = vk::CompositeAlphaFlagsKHR::INHERIT.as_raw();
    let pre = vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED.as_raw();
    assert_eq!(choose_composite_alpha(opaque | inherit), Some(inherit));
    assert_eq!(choose_composite_alpha(opaque | pre), Some(opaque));
    assert_eq!(choose_composite_alpha(pre), Some(pre));
    assert_eq!(choose_composite_alpha(0), None);
}
#[test]
fn pre_transform_is_identity_when_supported() {
    let identity = vk::SurfaceTransformFlagsKHR::IDENTITY.as_raw();
    let rot90 = vk::SurfaceTransformFlagsKHR::ROTATE_90.as_raw();
    assert_eq!(choose_pre_transform(identity | rot90, rot90), identity);
}

#[test]
fn pre_transform_falls_back_to_current_without_identity() {
    let rot90 = vk::SurfaceTransformFlagsKHR::ROTATE_90.as_raw();
    let rot270 = vk::SurfaceTransformFlagsKHR::ROTATE_270.as_raw();
    assert_eq!(choose_pre_transform(rot90 | rot270, rot270), rot270);
}

#[test]
fn suboptimal_recreates_only_when_the_extent_changed() {
    assert!(!suboptimal_needs_recreate((1080, 2400), (1080, 2400)));
    assert!(suboptimal_needs_recreate((2400, 1080), (1080, 2400)));
    assert!(!suboptimal_needs_recreate(
        (u32::MAX, u32::MAX),
        (1080, 2400)
    ));
}

/// Wayland: the undefined extent is never read as a size that differs from the swapchain's.
#[test]
fn an_undefined_extent_is_never_suboptimal() {
    for swapchain in [(1, 1), (1024, 720), (16_384, 16_384)] {
        assert!(!suboptimal_needs_recreate((u32::MAX, u32::MAX), swapchain));
    }
}

#[test]
fn only_timeout_and_not_ready_are_skipped_frames() {
    assert!(is_wait_timeout(vk::Result::TIMEOUT));
    assert!(is_wait_timeout(vk::Result::NOT_READY));
    for r in [
        vk::Result::SUCCESS,
        vk::Result::SUBOPTIMAL_KHR,
        vk::Result::ERROR_OUT_OF_DATE_KHR,
        vk::Result::ERROR_SURFACE_LOST_KHR,
        vk::Result::ERROR_DEVICE_LOST,
    ] {
        assert!(!is_wait_timeout(r), "{r:?}");
    }
}
