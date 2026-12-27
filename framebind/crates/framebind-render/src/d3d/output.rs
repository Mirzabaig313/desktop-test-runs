//! What a renderer draws into: the [`Output`] trait, which the window's swap chain
//! (`swapchain.rs`) and the off-screen target of the tests ([`Offscreen`]) implement.

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE,
    D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ_WRITE, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11RenderTargetView,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;

use super::device::Gpu;
use super::{LATENCY_WAIT_MS, WAIT_TIMED_OUT, call_error, device_error, made};
use crate::backend::{RenderError, wipe};
use crate::geometry::Size;
use crate::testing::reference::Image;

/// A target a frame is drawn into, and what follows the draw.
pub(crate) trait Output {
    /// Waits until the target can take a frame, at most `LATENCY_WAIT_MS`: `Ok(false)` is late.
    fn wait(&mut self) -> Result<bool, RenderError>;
    /// The view the frame is drawn into; `None` when the output has none (a failed resize).
    fn target(&self) -> Option<&ID3D11RenderTargetView>;
    /// The target's size in pixels.
    fn size(&self) -> Size;
    /// The step after the frame's draws: the present, or the copy for the readback.
    fn finish(&mut self, gpu: &Gpu) -> Result<(), RenderError>;
}

/// Queues a clear of `view`'s every texel to zero: the drawn pixels of a target, or what an atlas or
/// a picture held before its texture goes.
pub(crate) fn clear_view(gpu: &Gpu, view: &ID3D11RenderTargetView) {
    // SAFETY: a live view on the context the renderer alone uses; the colour outlives the call.
    unsafe { gpu.context.ClearRenderTargetView(view, &[0.0; 4]) };
}

/// The format of the off-screen target: R, G, B, A bytes in the order of a reference [`Image`],
/// encoded to sRGB on write as the swap chain's view is.
const OFFSCREEN_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;

/// How long the readback rests between two tries of a map that is still drawing.
const MAP_POLL: Duration = Duration::from_micros(50);

/// A texture the tests draw into, and the staging texture each frame is copied to for the readback.
pub(crate) struct Offscreen {
    texture: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    readback: ID3D11Texture2D,
    size: Size,
    /// A frame was copied and not read yet.
    unread: bool,
}

/// A `width` by `height` texture of `format` with the `bind` flags: a GPU texture, or with `staging` a
/// staging texture the CPU reads and writes (the readback, which is wiped once read).
pub(crate) fn texture_desc(
    format: DXGI_FORMAT,
    [width, height]: [u32; 2],
    bind: u32,
    staging: bool,
) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if staging {
            D3D11_USAGE_STAGING
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: bind,
        CPUAccessFlags: if staging {
            (D3D11_CPU_ACCESS_READ.0 | D3D11_CPU_ACCESS_WRITE.0) as u32
        } else {
            0
        },
        MiscFlags: 0,
    }
}

/// A texture of `desc`, with no initial data.
pub(crate) fn new_texture(
    gpu: &Gpu,
    desc: &D3D11_TEXTURE2D_DESC,
) -> Result<ID3D11Texture2D, RenderError> {
    let mut texture = None;
    // SAFETY: the description and the out pointer outlive the call; no initial data is passed.
    unsafe { gpu.device.CreateTexture2D(desc, None, Some(&mut texture)) }.map_err(call_error)?;
    made(texture)
}

/// The render target view of `texture`, in the texture's own format.
pub(crate) fn target_view(
    gpu: &Gpu,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11RenderTargetView, RenderError> {
    let mut view = None;
    // SAFETY: the texture is live and was made with the render target bind flag; the out pointer
    // outlives the call; no description makes a view of the whole texture in its format.
    unsafe {
        gpu.device
            .CreateRenderTargetView(texture, None, Some(&mut view))
    }
    .map_err(call_error)?;
    made(view)
}

impl Offscreen {
    /// A target of `size`, with its readback texture.
    pub(crate) fn new(gpu: &Gpu, size: Size) -> Result<Offscreen, RenderError> {
        let pixels = [size.w, size.h];
        let bind = D3D11_BIND_RENDER_TARGET.0 as u32;
        let texture = new_texture(gpu, &texture_desc(OFFSCREEN_FORMAT, pixels, bind, false))?;
        let readback = new_texture(gpu, &texture_desc(OFFSCREEN_FORMAT, pixels, 0, true))?;
        let target = target_view(gpu, &texture)?;
        Ok(Offscreen {
            texture,
            target,
            readback,
            size,
            unread: false,
        })
    }

    /// The last frame's pixels: maps the readback texture once the GPU is done with the copy, at most
    /// [`LATENCY_WAIT_MS`] (`Device(WAIT_TIMED_OUT)` past it), copies its rows into an image and
    /// zeroes the mapped rows. A frame is read once; with none unread it is
    /// `Unsupported("d3d no unread frame")`.
    pub(crate) fn read(&mut self, gpu: &Gpu) -> Result<Image, RenderError> {
        if !std::mem::replace(&mut self.unread, false) {
            return Err(RenderError::Unsupported("d3d no unread frame"));
        }
        let mapped = self.map_when_done(gpu)?;
        let row_bytes = self.size.w as usize * 4;
        let rows = self.size.h as usize;
        let mut pixels = Vec::with_capacity(row_bytes * rows);
        for row in 0..rows {
            // SAFETY: the map gives `RowPitch` bytes for each of the texture's rows, at least
            // `4 * width` of them for this 4-byte format, valid until the unmap below; the rows are
            // written only through this slice, by the wipe after the copy.
            let line = unsafe {
                std::slice::from_raw_parts_mut(
                    mapped
                        .pData
                        .cast::<u8>()
                        .add(row * mapped.RowPitch as usize),
                    row_bytes,
                )
            };
            pixels.extend_from_slice(line);
            wipe(line);
        }
        // SAFETY: the texture was mapped above, and nothing reads the mapped rows after this.
        unsafe { gpu.context.Unmap(&self.readback, 0) };
        Ok(Image {
            width: self.size.w,
            height: self.size.h,
            pixels,
        })
    }

    /// Maps the readback texture for reading and its wipe, trying again while the GPU still draws into it, at most
    /// [`LATENCY_WAIT_MS`].
    fn map_when_done(&self, gpu: &Gpu) -> Result<D3D11_MAPPED_SUBRESOURCE, RenderError> {
        let end = Instant::now() + Duration::from_millis(u64::from(LATENCY_WAIT_MS));
        loop {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: a staging texture with CPU read and write access, mapped whole; the out pointer
            // outlives the call; `DO_NOT_WAIT` returns at once while the copy is not done.
            let result = unsafe {
                gpu.context.Map(
                    &self.readback,
                    0,
                    D3D11_MAP_READ_WRITE,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                    Some(&mut mapped),
                )
            };
            match result {
                Ok(()) => return Ok(mapped),
                Err(error) if error.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                    if Instant::now() >= end {
                        return Err(device_error(WAIT_TIMED_OUT));
                    }
                    std::thread::sleep(MAP_POLL);
                }
                Err(error) => return Err(call_error(error)),
            }
        }
    }
}

impl Output for Offscreen {
    fn wait(&mut self) -> Result<bool, RenderError> {
        Ok(true)
    }

    fn target(&self) -> Option<&ID3D11RenderTargetView> {
        Some(&self.target)
    }

    fn size(&self) -> Size {
        self.size
    }

    /// Copies the frame to the readback texture.
    fn finish(&mut self, gpu: &Gpu) -> Result<(), RenderError> {
        // SAFETY: two live textures of one size and format; the target's draws are queued before the
        // copy on the same context.
        unsafe { gpu.context.CopyResource(&self.readback, &self.texture) };
        self.unread = true;
        Ok(())
    }
}
