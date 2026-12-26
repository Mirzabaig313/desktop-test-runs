//! The Wayland window's [`PlatformSurface`]: the Vulkan surface of a `wl_surface` on a
//! `wl_display`, through `VK_KHR_wayland_surface`, and the log line of the backend made with it.
//!
//! It is compiled on every target, so its answers are tested on the build machine; only the
//! Wayland client, which is Linux-only, makes one and hands it to
//! [`VulkanBackend::new`](framebind_render::vulkan::VulkanBackend::new).

use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

use framebind_render::vulkan::PlatformSurface;
#[cfg(test)]
use framebind_render::vulkan::RegionOrigin;
use framebind_render::vulkan::ash::khr::wayland_surface;
use framebind_render::vulkan::ash::{self, vk};

/// The instance extension of a Wayland window's surface.
const EXTENSIONS: &[&CStr] = &[wayland_surface::NAME];

/// A `wl_surface` on its `wl_display` as the Vulkan backend's surface. It holds the two
/// addresses only, never a reference of its own: the Wayland client keeps both alive.
pub(crate) struct WaylandSurface {
    display: NonNull<c_void>,
    surface: NonNull<c_void>,
}

impl WaylandSurface {
    /// The surface of `surface`, a `wl_surface*`, on `display`, its `wl_display*`.
    ///
    /// # Safety
    /// From the first call of [`PlatformSurface::create`] on, `display` is a live
    /// `wl_display*` and `surface` a live `wl_surface*` of that display, and both stay alive
    /// until every backend made with this surface is dropped.
    #[expect(
        unsafe_code,
        reason = "the caller keeps the Wayland display and surface alive (# Safety)"
    )]
    pub(crate) const unsafe fn new(display: NonNull<c_void>, surface: NonNull<c_void>) -> Self {
        Self { display, surface }
    }
}

// SAFETY: `create` makes the surface with `vkCreateWaylandSurfaceKHR` from the instance it is
// given, for `self.display` and `self.surface`, which from that call on stay alive until every
// backend made with this surface is dropped (the duty of `WaylandSurface::new`'s caller, kept by
// the close path: the render thread stops before the window's objects and the connection go).
// The extension it calls into is the one `instance_extensions` lists.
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
        // SAFETY: `instance` was made from `entry` with `VK_KHR_wayland_surface` enabled (this
        // method's caller contract), and `self.display` and `self.surface` are live from this
        // call on (the contract of `WaylandSurface::new`); `info` outlives the call.
        unsafe {
            wayland_surface::Instance::new(entry, instance).create_wayland_surface(&info, None)
        }
    }
}

/// The log line of the Vulkan backend: `vulkan=<major>.<minor>`, with ` cpu=1` when the device is
/// a CPU (Mesa's `lavapipe`), so a log tells a window drawn in software.
pub(crate) fn vulkan_log_line((major, minor): (u32, u32), is_cpu: bool) -> String {
    let cpu = if is_cpu { " cpu=1" } else { "" };
    format!("vulkan={major}.{minor}{cpu}")
}

#[cfg(test)]
mod tests;
