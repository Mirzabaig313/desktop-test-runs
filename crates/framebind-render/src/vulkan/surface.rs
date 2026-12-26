//! The port a host implements to give the Vulkan backend its window: [`PlatformSurface`], one
//! implementation per platform's window kind, and [`RegionOrigin`], which the backend reads from
//! it for an incremental present.

use std::ffi::CStr;

use ash::vk;

/// Which corner of the image a present region's `y` is measured from.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RegionOrigin {
    /// `y` grows downward from the image's top edge, the space the renderer draws in.
    #[default]
    TopLeft,
    /// `y` grows upward from the image's bottom edge.
    BottomLeft,
}

/// A platform's window, as the Vulkan backend needs it: the instance extensions that make its
/// surface, the surface itself, and the corner its present regions are read from. A host
/// implements it once for each window kind it draws into. Android's is in `framebind-android`;
/// a desktop host adds its own for a Win32, Xlib, XCB or Wayland window.
///
/// [`VulkanBackend::new`](super::VulkanBackend::new) borrows the surface only while it starts:
/// it creates the instance with [`instance_extensions`](Self::instance_extensions), calls
/// [`create`](Self::create) once, copies [`region_origin`](Self::region_origin) and keeps
/// nothing else of it.
///
/// # Safety
/// [`instance_extensions`](Self::instance_extensions) lists every instance extension
/// [`create`](Self::create) calls into, because the backend enables those names and no
/// others. [`create`](Self::create) returns a surface made from the instance it is given, for a
/// window that stays alive until the backend made with this surface is dropped. The backend
/// presents to that surface and destroys it just before the instance, so a surface of another
/// instance or of a window that is gone is undefined behaviour.
pub unsafe trait PlatformSurface {
    /// The instance extensions the platform's surface needs, such as `VK_KHR_android_surface`.
    /// The backend adds `VK_KHR_surface` itself and enables a name once even when it is listed
    /// twice.
    fn instance_extensions(&self) -> &'static [&'static CStr];

    /// The corner the platform's presentation engine reads a present region's `y` from. The
    /// default is [`RegionOrigin::TopLeft`], the space the renderer draws in.
    fn region_origin(&self) -> RegionOrigin {
        RegionOrigin::TopLeft
    }

    /// Creates the window's surface from `instance`.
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
