//! Android's [`PlatformSurface`]: the Vulkan surface of an `ANativeWindow`.
//!
//! It is compiled on every target, so its answers are tested on the build machine; only the
//! JNI exports, which are Android-only, make one and hand it to
//! [`VulkanBackend::new`](framebind_render::vulkan::VulkanBackend::new).

use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

use framebind_render::vulkan::ash::khr::android_surface;
use framebind_render::vulkan::ash::{self, vk};
use framebind_render::vulkan::{PlatformSurface, RegionOrigin};

/// The instance extension of an Android window's surface.
const EXTENSIONS: &[&CStr] = &[android_surface::NAME];

/// An `ANativeWindow` as the Vulkan backend's surface. It holds the window's address only, never
/// a reference of its own: whoever made it keeps the window alive.
pub(crate) struct AndroidSurface {
    window: NonNull<c_void>,
}

impl AndroidSurface {
    /// The surface of `window`.
    ///
    /// # Safety
    /// From the first call of [`PlatformSurface::create`] on, `window` is a live
    /// `ANativeWindow*` that stays alive until every backend made with this surface is dropped.
    pub(crate) const unsafe fn new(window: NonNull<c_void>) -> Self {
        Self { window }
    }
}

// SAFETY: `create` makes the surface with `vkCreateAndroidSurfaceKHR` from the instance it is
// given, for `self.window`, which from that call on stays alive until every backend made with
// this surface is dropped (the duty of `AndroidSurface::new`'s caller).
unsafe impl PlatformSurface for AndroidSurface {
    fn instance_extensions(&self) -> &'static [&'static CStr] {
        EXTENSIONS
    }

    /// Bottom-left. The Vulkan specification words `VkRectLayerKHR::offset` as "the origin of
    /// the rectangle" and names no direction. Android's platform loader hands each rectangle's
    /// `offset.y` to `native_window_set_surface_damage` as the rectangle's bottom edge without
    /// flipping it, and that call documents "the origin of the surface is considered to be the
    /// bottom-left corner, as in OpenGL ES". A top-left region reached the compositor mirrored
    /// vertically on the Poco X8 Pro (Perfetto trace of 2026-11-30: the spinner drawn at y 625
    /// to 703 of a 2,756 px image arrived as y 2,053 to 2,131). The loader is platform code, so
    /// this holds for every Android device.
    fn region_origin(&self) -> RegionOrigin {
        RegionOrigin::BottomLeft
    }

    unsafe fn create(
        &self,
        entry: &ash::Entry,
        instance: &ash::Instance,
    ) -> Result<vk::SurfaceKHR, vk::Result> {
        let info = vk::AndroidSurfaceCreateInfoKHR::default().window(self.window.as_ptr());
        // SAFETY: `instance` was made from `entry` with `VK_KHR_android_surface` enabled (this
        // method's caller contract), and `self.window` is a live `ANativeWindow` from this call
        // on (the contract of `AndroidSurface::new`); `info` outlives the call.
        unsafe {
            android_surface::Instance::new(entry, instance).create_android_surface(&info, None)
        }
    }
}

#[cfg(test)]
mod tests;
