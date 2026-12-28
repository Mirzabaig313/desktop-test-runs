use super::*;

fn surface() -> AndroidSurface {
    // SAFETY: these tests never call `create`, so the dangling window is never read.
    unsafe { AndroidSurface::new(NonNull::dangling()) }
}

#[test]
fn the_surface_needs_only_the_android_extension() {
    assert_eq!(surface().instance_extensions(), [c"VK_KHR_android_surface"]);
}

#[test]
fn android_reads_regions_from_the_bottom() {
    assert_eq!(surface().region_origin(), RegionOrigin::BottomLeft);
}
