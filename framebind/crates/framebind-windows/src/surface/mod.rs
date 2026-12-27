//! The Win32 window's [`PlatformSurface`]: the Vulkan surface of an `HWND`, through
//! `VK_KHR_win32_surface`.
//!
//! It is compiled on every target with the Vulkan backend, so its answers are tested on the
//! build machine; nothing makes one outside the tests. [`Win32Surface::vulkan_backend`] makes the
//! Vulkan backend of the window, and on Windows `Win32Surface::d3d_backend` its Direct3D 11
//! backend, both under the duty its `new` carries.

use std::ffi::CStr;
#[cfg(target_os = "windows")]
use std::ffi::c_void;
use std::num::NonZero;
#[cfg(target_os = "windows")]
use std::ptr::NonNull;

use framebind_render::backend::RenderError;
#[cfg(target_os = "windows")]
use framebind_render::d3d::{D3dBackend, D3dDevice};
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;
use framebind_render::vulkan::ash::khr::win32_surface;
use framebind_render::vulkan::ash::{self, vk};
use framebind_render::vulkan::{PlatformSurface, VulkanBackend};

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
    /// From the first call of [`PlatformSurface::create`] or of `d3d_backend` on, `hinstance` is a
    /// live `HINSTANCE` and `hwnd` a live `HWND` of this process, and both stay alive until every
    /// backend made with this surface is dropped.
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

    /// The Vulkan backend of the window, at `size`, with what the app asked of the renderer.
    ///
    /// # Errors
    /// What [`VulkanBackend::new`] refuses: `RenderError::Unsupported` without a Vulkan loader or
    /// a device that presents to the window.
    #[expect(
        unsafe_code,
        reason = "the window outlives the backend: the duty of `Win32Surface::new`"
    )]
    pub(crate) fn vulkan_backend(
        &self,
        size: Size,
        config: &RendererConfig,
    ) -> Result<VulkanBackend, RenderError> {
        // SAFETY: the window and its module stay alive until every backend made with this
        // surface is dropped, this one too (the contract of `Win32Surface::new`).
        unsafe { VulkanBackend::new(self, size, config) }
    }

    /// The Direct3D 11 backend of the window on `device`, at `size`, with what the app asked of
    /// the renderer.
    ///
    /// # Errors
    /// What [`D3dBackend::new`] refuses: `RenderError::Unsupported` for a build with no shader
    /// bytecode, `RenderError::Device` with the `HRESULT` of a device or swap chain Direct3D does
    /// not make.
    #[cfg(target_os = "windows")]
    #[expect(
        unsafe_code,
        reason = "the window outlives the backend: the duty of `Win32Surface::new`"
    )]
    pub(crate) fn d3d_backend(
        &self,
        device: D3dDevice,
        size: Size,
        config: &RendererConfig,
    ) -> Result<D3dBackend, RenderError> {
        // SAFETY: the window stays alive until every backend made with this surface is dropped,
        // this one too (the contract of `Win32Surface::new`).
        unsafe { D3dBackend::new(self.hwnd(), device, size, config) }
    }

    /// The window as the address an `HWND` is: never null, as the handle is not.
    #[cfg(target_os = "windows")]
    fn hwnd(&self) -> NonNull<c_void> {
        let address = self.hwnd.get().cast_unsigned();
        NonNull::new(std::ptr::with_exposed_provenance_mut(address))
            .expect("a NonZero handle is a non-null address")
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
