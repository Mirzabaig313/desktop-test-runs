//! The window's flip-model swap chain (learn.microsoft.com: "DXGI flip model"; "Reduce latency with
//! DXGI 1.3 swap chains"): two `B8G8R8A8_UNORM` buffers made with `CreateSwapChainForHwnd`,
//! `DXGI_SWAP_EFFECT_FLIP_DISCARD`, the frame latency waitable object at a maximum latency of 1, and a
//! `B8G8R8A8_UNORM_SRGB` render target view of the back buffer, so a shader's linear output is
//! encoded to sRGB on write, as the Vulkan and Metal targets do. A flip-model swap chain takes no sRGB
//! format of its own, and its buffers take an sRGB view ("DXGI_SWAP_EFFECT").
//!
//! In Direct3D 11 buffer 0 is always the back buffer: each present moves the identity the one view
//! refers to ("IDXGISwapChain::GetBuffer"), so the view is made once for each size.

use std::ffi::c_void;
use std::ptr::NonNull;

use windows::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HWND, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_RENDER_TARGET_VIEW_DESC, D3D11_RENDER_TARGET_VIEW_DESC_0, D3D11_RTV_DIMENSION_TEXTURE2D,
    D3D11_TEX2D_RTV, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_MWA_NO_WINDOW_CHANGES, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain2,
};
use windows::core::{BOOL, HRESULT, Interface};

use super::device::Gpu;
use super::flow::BUFFER_COUNT;
use super::output::Output;
use super::{LATENCY_WAIT_MS, call_error, device_error, made};
use crate::backend::RenderError;
use crate::geometry::Size;

/// The swap chain's buffer format; its view's is [`TARGET_FORMAT`].
const BUFFER_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

/// The render target view's format: the buffer's, encoded to sRGB on write.
pub(crate) const TARGET_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;

/// How many frames the CPU may queue ahead of the screen: `SetMaximumFrameLatency`'s value.
const MAX_FRAME_LATENCY: u32 = 1;

/// The swap chain's flags, the same at creation and at every `ResizeBuffers`: a swap chain made with
/// the waitable object keeps the flag ("IDXGISwapChain2::GetFrameLatencyWaitableObject").
const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

// Declared here because the bindings' own needs the `windows` feature `Win32_System_Threading`.
// `synchapi.h`: `DWORD WaitForSingleObjectEx(HANDLE hHandle, DWORD dwMilliseconds, BOOL
// bAlertable)`.
windows::core::link!("kernel32.dll" "system" fn WaitForSingleObjectEx(handle: HANDLE, milliseconds: u32, alertable: BOOL) -> WAIT_EVENT);

/// The swap chain's frame latency waitable object, closed once when it goes.
struct Waitable(HANDLE);

// SAFETY: the handle names a kernel object, which any thread of the process may wait on and close;
// the backend that holds it is used by one thread at a time.
unsafe impl Send for Waitable {}

impl Drop for Waitable {
    fn drop(&mut self) {
        // SAFETY: the handle came from `GetFrameLatencyWaitableObject`, whose page says the app
        // closes it, and this drop is its one close. A failure leaves nothing to do.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The swap chain of a window and the view of its back buffer.
pub(crate) struct Swapchain {
    // The view goes before the swap chain: `ResizeBuffers` needs every reference to the buffers gone.
    target: Option<ID3D11RenderTargetView>,
    chain: IDXGISwapChain2,
    waitable: Waitable,
    /// The size the buffers have: the last size with an area the host asked for.
    buffers: Size,
}

impl Swapchain {
    /// The swap chain of the window `hwnd` at `size` (a side of 0 makes buffers of 1 px, as the
    /// first size with an area resizes them), with DXGI's watch of the window's messages and its
    /// Alt+Enter turned off.
    ///
    /// # Safety
    /// `hwnd` is a live window of this process, and stays alive until the swap chain is dropped.
    pub(crate) unsafe fn new(
        gpu: &Gpu,
        hwnd: NonNull<c_void>,
        size: Size,
    ) -> Result<Swapchain, RenderError> {
        let hwnd = HWND(hwnd.as_ptr());
        let factory = factory_of(gpu)?;
        let buffers = Size {
            w: size.w.max(1),
            h: size.h.max(1),
        };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: buffers.w,
            Height: buffers.h,
            Format: BUFFER_FORMAT,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFER_COUNT,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: SWAP_FLAGS.0 as u32,
        };
        // SAFETY: the window is live (this function's contract); the description outlives the call;
        // no full-screen description and no output restriction are passed.
        let chain = unsafe { factory.CreateSwapChainForHwnd(&gpu.device, hwnd, &desc, None, None) }
            .map_err(call_error)?;
        // SAFETY: the window is live; the flags are DXGI's own.
        unsafe {
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_WINDOW_CHANGES | DXGI_MWA_NO_ALT_ENTER)
        }
        .map_err(call_error)?;
        let chain: IDXGISwapChain2 = chain.cast().map_err(call_error)?;
        // SAFETY: a setter on the swap chain just made, which has the waitable flag.
        unsafe { chain.SetMaximumFrameLatency(MAX_FRAME_LATENCY) }.map_err(call_error)?;
        // SAFETY: the swap chain was made with the waitable flag, so the handle is valid; the
        // `Waitable` closes it.
        let waitable = Waitable(unsafe { chain.GetFrameLatencyWaitableObject() });
        let mut swapchain = Swapchain {
            target: None,
            chain,
            waitable,
            buffers,
        };
        swapchain.target = Some(swapchain.make_target(gpu)?);
        Ok(swapchain)
    }

    /// Resizes the buffers to `size` when it has an area and differs from theirs: the view is let go
    /// and unbound first, as `ResizeBuffers` needs. A size without area leaves them as they are.
    pub(crate) fn resize(&mut self, gpu: &Gpu, size: Size) -> Result<(), RenderError> {
        if size.w == 0 || size.h == 0 || size == self.buffers {
            return Ok(());
        }
        self.target = None;
        // SAFETY: unbinding every render target on the context the renderer alone uses; it holds the
        // last reference to the back buffer besides the swap chain's.
        unsafe { gpu.context.OMSetRenderTargets(None, None) };
        // SAFETY: no reference to a buffer is left (above); 0 buffers and the unknown format keep the
        // count and the format; the flags are the creation's.
        unsafe {
            self.chain
                .ResizeBuffers(0, size.w, size.h, DXGI_FORMAT_UNKNOWN, SWAP_FLAGS)
        }
        .map_err(call_error)?;
        self.buffers = size;
        self.target = Some(self.make_target(gpu)?);
        Ok(())
    }

    /// The `B8G8R8A8_UNORM_SRGB` view of buffer 0.
    fn make_target(&self, gpu: &Gpu) -> Result<ID3D11RenderTargetView, RenderError> {
        // SAFETY: buffer 0 of a live swap chain, as a texture, its type.
        let buffer: ID3D11Texture2D = unsafe { self.chain.GetBuffer(0) }.map_err(call_error)?;
        let desc = D3D11_RENDER_TARGET_VIEW_DESC {
            Format: TARGET_FORMAT,
            ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_RTV { MipSlice: 0 },
            },
        };
        let mut view = None;
        // SAFETY: the buffer is live; the description and the out pointer outlive the call.
        unsafe {
            gpu.device
                .CreateRenderTargetView(&buffer, Some(&desc), Some(&mut view))
        }
        .map_err(call_error)?;
        made(view)
    }
}

/// The factory that made the adapter of `gpu`'s device: a swap chain is made by that one.
fn factory_of(gpu: &Gpu) -> Result<IDXGIFactory2, RenderError> {
    let dxgi: IDXGIDevice = gpu.device.cast().map_err(call_error)?;
    // SAFETY: getters on live COM objects; each returns a new reference we own.
    let adapter = unsafe { dxgi.GetAdapter() }.map_err(call_error)?;
    // SAFETY: as above.
    unsafe { adapter.GetParent() }.map_err(call_error)
}

/// What a wait on the waitable object returned: signalled, timed out, or failed with the thread's
/// last error.
fn wait_result(event: WAIT_EVENT) -> Result<bool, RenderError> {
    if event == WAIT_OBJECT_0 {
        Ok(true)
    } else if event == WAIT_TIMEOUT {
        Ok(false)
    } else {
        // SAFETY: a read of this thread's last error, set by the failed wait just before.
        let error = unsafe { GetLastError() };
        Err(device_error(HRESULT::from_win32(error.0).0))
    }
}

impl Output for Swapchain {
    fn wait(&mut self) -> Result<bool, RenderError> {
        // SAFETY: the handle is the swap chain's waitable object, open until `self` drops; the wait
        // is not alertable, so no callback runs inside it.
        let event = unsafe { WaitForSingleObjectEx(self.waitable.0, LATENCY_WAIT_MS, BOOL(0)) };
        wait_result(event)
    }

    fn target(&self) -> Option<&ID3D11RenderTargetView> {
        self.target.as_ref()
    }

    fn size(&self) -> Size {
        self.buffers
    }

    /// Presents with sync interval 1. A failed present is `Device` with its `HRESULT`,
    /// `DXGI_ERROR_DEVICE_REMOVED` and `DXGI_ERROR_DEVICE_RESET` among them; a success code
    /// (`DXGI_STATUS_OCCLUDED`) presented.
    fn finish(&mut self, _gpu: &Gpu) -> Result<(), RenderError> {
        // SAFETY: a present of the live swap chain from the thread that renders with it.
        let result = unsafe { self.chain.Present(1, DXGI_PRESENT(0)) };
        if result.is_err() {
            return Err(device_error(result.0));
        }
        Ok(())
    }
}
