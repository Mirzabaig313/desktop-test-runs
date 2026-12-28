//! [`PlatformSurface`], which a host implements to give the Vulkan backend its window.

use std::ffi::CStr;

use ash::vk;

/// The corner from which the `y` of a present region is measured.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RegionOrigin {
    /// `y` grows downward from the top edge, as in a scene.
    #[default]
    TopLeft,
    /// `y` grows upward from the bottom edge.
    BottomLeft,
}

/// A window the Vulkan backend can draw into. A host implements it once for each kind of window.
///
/// [`VulkanBackend::new`](super::VulkanBackend::new) borrows the surface only while it starts and
/// calls [`create`](Self::create) once.
///
/// # Safety
/// [`instance_extensions`](Self::instance_extensions) lists every instance extension that
/// [`create`](Self::create) uses. [`create`](Self::create) returns a surface of the instance it is
/// given, for a window that outlives the backend.
pub unsafe trait PlatformSurface {
    /// The instance extensions the surface needs, such as `VK_KHR_android_surface`. The backend
    /// adds `VK_KHR_surface` itself.
    fn instance_extensions(&self) -> &'static [&'static CStr];

    /// The corner from which the platform reads the `y` of a present region.
    fn region_origin(&self) -> RegionOrigin {
        RegionOrigin::TopLeft
    }

    /// Creates the window's surface.
    ///
    /// # Safety
    /// `instance` was made from `entry` with every name of
    /// [`instance_extensions`](Self::instance_extensions) enabled.
    unsafe fn create(
        &self,
        entry: &ash::Entry,
        instance: &ash::Instance,
    ) -> Result<vk::SurfaceKHR, vk::Result>;
}
