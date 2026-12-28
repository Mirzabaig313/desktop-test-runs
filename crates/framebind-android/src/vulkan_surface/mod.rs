//! Android's [`PlatformSurface`]: the Vulkan surface of an `ANativeWindow`.

use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

use framebind_render::vulkan::ash::khr::android_surface;
use framebind_render::vulkan::ash::{self, vk};
use framebind_render::vulkan::{PlatformSurface, RegionOrigin};

const EXTENSIONS: &[&CStr] = &[android_surface::NAME];

/// The address of an `ANativeWindow`. It holds no reference: the maker keeps the window alive.
pub(crate) struct AndroidSurface {
    window: NonNull<c_void>,
}

impl AndroidSurface {
    /// # Safety
    /// From the first call of [`PlatformSurface::create`] on, `window` is a live `ANativeWindow*`
    /// that stays alive until every backend made with this surface is dropped.
    pub(crate) const unsafe fn new(window: NonNull<c_void>) -> Self {
        Self { window }
    }
}

// SAFETY: `create` makes the surface with `vkCreateAndroidSurfaceKHR` from the given instance, for
// a window that stays alive until every backend made with it is dropped (`AndroidSurface::new`).
unsafe impl PlatformSurface for AndroidSurface {
    fn instance_extensions(&self) -> &'static [&'static CStr] {
        EXTENSIONS
    }

    /// Android's Vulkan loader passes each rectangle's `offset.y` unflipped to
    /// `native_window_set_surface_damage`, whose origin is the bottom-left corner.
    fn region_origin(&self) -> RegionOrigin {
        RegionOrigin::BottomLeft
    }

    unsafe fn create(
        &self,
        entry: &ash::Entry,
        instance: &ash::Instance,
    ) -> Result<vk::SurfaceKHR, vk::Result> {
        let info = vk::AndroidSurfaceCreateInfoKHR::default().window(self.window.as_ptr());
        // SAFETY: `instance` was made from `entry` with `VK_KHR_android_surface` enabled (caller),
        // `self.window` is a live `ANativeWindow` (`AndroidSurface::new`), and `info` outlives the
        // call.
        unsafe {
            android_surface::Instance::new(entry, instance).create_android_surface(&info, None)
        }
    }
}

#[cfg(test)]
mod tests;
