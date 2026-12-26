use std::num::NonZero;

use framebind_render::vulkan::RegionOrigin;

use super::*;

/// A surface whose handles name no window: these tests never call `create`.
#[expect(
    unsafe_code,
    reason = "a surface over made-up handles, for the tests of its answers"
)]
fn surface() -> Win32Surface {
    let handle = NonZero::new(1).expect("1 is not 0");
    // SAFETY: `Win32Surface::new`'s duty starts at the first `create` call, and these tests
    // never call `create` nor make a backend, so no call is given the handles.
    unsafe { Win32Surface::new(handle, handle) }
}

#[test]
fn the_win32_surface_asks_for_its_extension() {
    assert_eq!(surface().instance_extensions(), [c"VK_KHR_win32_surface"]);
}

#[test]
fn the_win32_surface_reads_regions_top_left() {
    assert_eq!(surface().region_origin(), RegionOrigin::TopLeft);
}
