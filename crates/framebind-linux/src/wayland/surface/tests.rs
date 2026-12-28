use super::*;

/// Its pointers are never read, because these tests never call `create`.
#[expect(
    unsafe_code,
    reason = "a surface over dangling pointers, for the tests of its answers"
)]
fn surface() -> WaylandSurface {
    // SAFETY: the contract starts with the first `create` call, and these tests never call it or
    // make a backend.
    unsafe { WaylandSurface::new(NonNull::dangling(), NonNull::dangling()) }
}

#[test]
fn the_wayland_surface_asks_for_its_extension() {
    assert_eq!(surface().instance_extensions(), [c"VK_KHR_wayland_surface"]);
}

#[test]
fn the_wayland_surface_reads_regions_top_left() {
    assert_eq!(surface().region_origin(), RegionOrigin::TopLeft);
}

#[test]
fn the_vulkan_line_names_a_cpu_device() {
    assert_eq!(vulkan_log_line((1, 3), false), "vulkan=1.3");
    assert_eq!(vulkan_log_line((1, 4), true), "vulkan=1.4 cpu=1");
}
