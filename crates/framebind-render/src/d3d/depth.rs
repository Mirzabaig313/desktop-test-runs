//! The depth buffer of the opaque path: D16, which Direct3D requires of every feature level from
//! 10_0, as Vulkan's depth pass uses. It holds paint-order numbers only, and is cleared before its
//! last reference goes like every other texture.

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_DEPTH_STENCIL, D3D11_CLEAR_DEPTH, ID3D11DepthStencilView,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_D16_UNORM;

use super::device::Gpu;
use super::output::{new_texture, texture_desc};
use super::{call_error, made};
use crate::backend::RenderError;
use crate::geometry::Size;

/// The depth a frame starts from: farther than every paint-order number.
const CLEARED_DEPTH: f32 = 1.0;

/// The view holds a reference to its texture, so the texture lives as long as the view.
struct Target {
    view: ID3D11DepthStencilView,
    size: Size,
}

/// Made on the first frame drawn with depth, and again when the output's size changes.
#[derive(Default)]
pub(crate) struct Depth {
    target: Option<Target>,
}

impl Depth {
    /// The view of a buffer of `size`. A frame drawn with depth clears it first ([`clear`]).
    pub(crate) fn view(
        &mut self,
        gpu: &Gpu,
        size: Size,
    ) -> Result<&ID3D11DepthStencilView, RenderError> {
        if self
            .target
            .as_ref()
            .is_some_and(|target| target.size != size)
        {
            self.clear_and_release(gpu);
        }
        let target = match self.target.take() {
            Some(target) => target,
            None => make(gpu, size)?,
        };
        Ok(&self.target.insert(target).view)
    }

    pub(crate) fn clear_and_release(&mut self, gpu: &Gpu) {
        if let Some(target) = self.target.take() {
            clear(gpu, &target.view);
        }
    }
}

fn make(gpu: &Gpu, size: Size) -> Result<Target, RenderError> {
    let bind = D3D11_BIND_DEPTH_STENCIL.0 as u32;
    let desc = texture_desc(DXGI_FORMAT_D16_UNORM, [size.w, size.h], bind, false);
    let texture = new_texture(gpu, &desc)?;
    let mut view = None;
    // SAFETY: the texture was made with the depth-stencil bind flag in a depth format, which the
    // view takes as it is. The out pointer outlives the call.
    unsafe {
        gpu.device
            .CreateDepthStencilView(&texture, None, Some(&mut view))
    }
    .map_err(call_error)?;
    Ok(Target {
        view: made(view)?,
        size,
    })
}

/// Clears the buffer to [`CLEARED_DEPTH`] for a frame drawn with depth, and before its release.
pub(crate) fn clear(gpu: &Gpu, view: &ID3D11DepthStencilView) {
    // SAFETY: the view is live, and only the renderer uses the context.
    unsafe {
        gpu.context
            .ClearDepthStencilView(view, D3D11_CLEAR_DEPTH.0, CLEARED_DEPTH, 0)
    };
}
