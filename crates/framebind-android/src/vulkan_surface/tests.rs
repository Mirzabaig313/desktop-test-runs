use super::*;

/// A surface whose window is never read: these tests never call `create`.
fn surface() -> AndroidSurface {
    // SAFETY: `AndroidSurface::new`'s duty starts at the first `create` call, and these tests
    // never call `create` nor make a backend, so the dangling window is never read.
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
