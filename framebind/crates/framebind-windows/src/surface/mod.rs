//! The Win32 window's [`PlatformSurface`]: the Vulkan surface of an `HWND`, through
//! `VK_KHR_win32_surface`.
//!
//! It is compiled on every target with the Vulkan backend, so its answers are tested on the
//! build machine; nothing makes one outside the tests.

use std::ffi::CStr;
use std::num::NonZero;

use framebind_render::vulkan::PlatformSurface;
use framebind_render::vulkan::ash::khr::win32_surface;
use framebind_render::vulkan::ash::{self, vk};

#[cfg(test)]
mod tests;

/// The instance extension of a Win32 window's surface.
const EXTENSIONS: &[&CStr] = &[win32_surface::NAME];

/// A window and the module that made it as the Vulkan backend's surface. It holds the two
/// handles only: the host's window owns the window. Handles are numbers in `ash`, and a null one
/// cannot be written here.
pub(crate) struct Win32Surface {
    hinstance: NonZero<vk::HINSTANCE>,
    hwnd: NonZero<vk::HWND>,
}

impl Win32Surface {
    /// The surface of the window `hwnd`, made by the module `hinstance`.
    ///
    /// # Safety
    /// From the first call of [`PlatformSurface::create`] on, `hinstance` is a live `HINSTANCE`
    /// and `hwnd` a live `HWND` of this process, and both stay alive until every backend made
    /// with this surface is dropped.
    #[expect(
        unsafe_code,
        reason = "the caller keeps the window and its module alive (# Safety)"
    )]
    pub(crate) const unsafe fn new(
        hinstance: NonZero<vk::HINSTANCE>,
        hwnd: NonZero<vk::HWND>,
    ) -> Self {
        Self { hinstance, hwnd }
    }
}

// SAFETY: `create` makes the surface with `vkCreateWin32SurfaceKHR` from the instance it is
// given, for `self.hinstance` and `self.hwnd`, which from that call on stay alive until every
// backend made with this surface is dropped (the duty of `Win32Surface::new`'s caller). The
// extension it calls into is the one `instance_extensions` lists.
#[expect(
    unsafe_code,
    reason = "the Vulkan backend's port: the window outlives every backend made with it"
)]
unsafe impl PlatformSurface for Win32Surface {
    fn instance_extensions(&self) -> &'static [&'static CStr] {
        EXTENSIONS
    }

    #[expect(
        unsafe_code,
        reason = "vkCreateWin32SurfaceKHR on the instance and the live window"
    )]
    unsafe fn create(
        &self,
        entry: &ash::Entry,
        instance: &ash::Instance,
    ) -> Result<vk::SurfaceKHR, vk::Result> {
        let info = vk::Win32SurfaceCreateInfoKHR::default()
            .hinstance(self.hinstance.get())
            .hwnd(self.hwnd.get());
        // SAFETY: `instance` was made from `entry` with `VK_KHR_win32_surface` enabled (this
        // method's caller contract), and the window and its module are live from this call on
        // (the contract of `Win32Surface::new`); `info` outlives the call.
        unsafe { win32_surface::Instance::new(entry, instance).create_win32_surface(&info, None) }
    }
}
