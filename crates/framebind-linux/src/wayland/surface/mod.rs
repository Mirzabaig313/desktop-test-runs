//! The Vulkan surface of a Wayland window.

use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

use framebind_render::vulkan::PlatformSurface;
#[cfg(test)]
use framebind_render::vulkan::RegionOrigin;
use framebind_render::vulkan::ash::khr::wayland_surface;
use framebind_render::vulkan::ash::{self, vk};

const EXTENSIONS: &[&CStr] = &[wayland_surface::NAME];

/// Holds two raw pointers. The Wayland client keeps the objects alive.
pub(crate) struct WaylandSurface {
    display: NonNull<c_void>,
    surface: NonNull<c_void>,
}

impl WaylandSurface {
    /// `surface` is a `wl_surface*` and `display` its `wl_display*`.
    ///
    /// # Safety Both are live from the first call of [`PlatformSurface::create`] until every
    /// backend made with this surface is dropped.
    #[expect(
        unsafe_code,
        reason = "the caller keeps the Wayland display and surface alive (# Safety)"
    )]
    pub(crate) const unsafe fn new(display: NonNull<c_void>, surface: NonNull<c_void>) -> Self {
        Self { display, surface }
    }
}

// SAFETY: `create` uses the given instance and two pointers that stay alive until every backend
// made with this surface is dropped, as the caller of `new` guarantees. `instance_extensions` lists
// the extension it calls into.
#[expect(
    unsafe_code,
    reason = "the Vulkan backend's port: the surface outlives every backend made with it"
)]
unsafe impl PlatformSurface for WaylandSurface {
    fn instance_extensions(&self) -> &'static [&'static CStr] {
        EXTENSIONS
    }

    #[expect(
        unsafe_code,
        reason = "vkCreateWaylandSurfaceKHR on the instance and the live Wayland pointers"
    )]
    unsafe fn create(
        &self,
        entry: &ash::Entry,
        instance: &ash::Instance,
    ) -> Result<vk::SurfaceKHR, vk::Result> {
        let info = vk::WaylandSurfaceCreateInfoKHR::default()
            .display(self.display.as_ptr())
            .surface(self.surface.as_ptr());
        // SAFETY: the caller made `instance` from `entry` with `VK_KHR_wayland_surface` enabled.
        // Both pointers are live by the contract of `new`, and `info` outlives the call.
        unsafe {
            wayland_surface::Instance::new(entry, instance).create_wayland_surface(&info, None)
        }
    }
}

/// `vulkan=<major>.<minor>`, with ` cpu=1` when drawing in software (Mesa's `lavapipe`).
pub(crate) fn vulkan_log_line((major, minor): (u32, u32), is_cpu: bool) -> String {
    let cpu = if is_cpu { " cpu=1" } else { "" };
    format!("vulkan={major}.{minor}{cpu}")
}

#[cfg(test)]
mod tests;
