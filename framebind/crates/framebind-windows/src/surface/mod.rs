//! The window as a surface for the render backends. It builds on every target, so its answers are
//! tested on any machine.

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

const EXTENSIONS: &[&CStr] = &[win32_surface::NAME];

/// A window and the module that made it. It owns neither.
pub(crate) struct Win32Surface {
    hinstance: NonZero<vk::HINSTANCE>,
    hwnd: NonZero<vk::HWND>,
}

impl Win32Surface {
    /// # Safety
    /// From the first use of the surface on, `hinstance` is a live `HINSTANCE` and `hwnd` a live
    /// `HWND` of this process. Both stay alive until every backend made with this surface is
    /// dropped.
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

    /// # Errors
    /// `RenderError::Unsupported` without a Vulkan loader or a device that can present to the
    /// window.
    #[expect(
        unsafe_code,
        reason = "the window outlives the backend: the duty of `Win32Surface::new`"
    )]
    pub(crate) fn vulkan_backend(
        &self,
        size: Size,
        config: &RendererConfig,
    ) -> Result<VulkanBackend, RenderError> {
        // SAFETY: `Win32Surface::new`'s caller keeps the window and its module alive until every
        // backend made with this surface is dropped.
        unsafe { VulkanBackend::new(self, size, config) }
    }

    /// # Errors
    /// `RenderError::Unsupported` in a build without shader bytecode. `RenderError::Device` with
    /// the `HRESULT` when Direct3D refuses the device or the swap chain.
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
        // SAFETY: `Win32Surface::new`'s caller keeps the window alive until every backend made with
        // this surface is dropped.
        unsafe { D3dBackend::new(self.hwnd(), device, size, config) }
    }

    #[cfg(target_os = "windows")]
    fn hwnd(&self) -> NonNull<c_void> {
        let address = self.hwnd.get().cast_unsigned();
        NonNull::new(std::ptr::with_exposed_provenance_mut(address))
            .expect("a NonZero handle is a non-null address")
    }
}

// SAFETY: `create` calls `vkCreateWin32SurfaceKHR`, from the extension that `instance_extensions`
// lists, on the instance it is given. The window and its module stay alive until every backend made
// with this surface is dropped, as `Win32Surface::new` asks.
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
        // SAFETY: the caller made `instance` from `entry` with `VK_KHR_win32_surface` enabled. The
        // window and its module are live, as `Win32Surface::new` asks, and `info` outlives the
        // call.
        unsafe { win32_surface::Instance::new(entry, instance).create_win32_surface(&info, None) }
    }
}
