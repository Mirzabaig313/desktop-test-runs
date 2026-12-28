use std::num::NonZero;

use framebind_render::vulkan::RegionOrigin;

use super::*;

/// The handles name no window, since no test here calls `create`.
#[expect(
    unsafe_code,
    reason = "a surface over made-up handles, for the tests of its answers"
)]
fn surface() -> Win32Surface {
    let handle = NonZero::new(1).expect("1 is not 0");
    // SAFETY: the contract of `Win32Surface::new` starts at the first `create` call, which no test
    // here makes.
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
