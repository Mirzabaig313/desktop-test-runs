//! The window's flip-model swap chain. Its buffers may not have an sRGB format, so the render
//! target view has it, and a shader's linear output is encoded on write.
//!
//! In Direct3D 11 buffer 0 is always the back buffer (`IDXGISwapChain::GetBuffer`), so one view
//! serves every frame of a size.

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
use windows::Win32::System::Threading::WaitForSingleObjectEx;
use windows::core::{BOOL, HRESULT, Interface};

use super::device::Gpu;
use super::flow::BUFFER_COUNT;
use super::output::Output;
use super::{LATENCY_WAIT_MS, call_error, device_error, made};
use crate::backend::RenderError;
use crate::geometry::Size;

const BUFFER_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

/// The render target view's format.
pub(crate) const TARGET_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;

/// How many frames the CPU may queue ahead of the screen.
const MAX_FRAME_LATENCY: u32 = 1;

/// `ResizeBuffers` must be given the flags the swap chain was made with.
const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

/// The swap chain's frame latency waitable object.
struct Waitable(HANDLE);

// SAFETY: any thread of the process may wait on the kernel object and close it, and one thread at a
// time uses the backend that holds it.
unsafe impl Send for Waitable {}

impl Drop for Waitable {
    fn drop(&mut self) {
        // SAFETY: the app must close the handle of `GetFrameLatencyWaitableObject`, and only this
        // drop does.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) struct Swapchain {
    // Before `chain`, so that the view is dropped before the swap chain whose buffer it holds.
    target: Option<ID3D11RenderTargetView>,
    chain: IDXGISwapChain2,
    waitable: Waitable,
    /// The last size with an area the host asked for.
    buffers: Size,
}

impl Swapchain {
    /// The swap chain of the window `hwnd`. A side of 0 makes buffers of 1 px, which the first size
    /// with an area replaces.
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
        // SAFETY: the window is live (this function's contract), and the description outlives the
        // call.
        let chain = unsafe { factory.CreateSwapChainForHwnd(&gpu.device, hwnd, &desc, None, None) }
            .map_err(call_error)?;
        // SAFETY: the window is live.
        unsafe {
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_WINDOW_CHANGES | DXGI_MWA_NO_ALT_ENTER)
        }
        .map_err(call_error)?;
        let chain: IDXGISwapChain2 = chain.cast().map_err(call_error)?;
        // SAFETY: the swap chain has the waitable flag, which this setter needs.
        unsafe { chain.SetMaximumFrameLatency(MAX_FRAME_LATENCY) }.map_err(call_error)?;
        // SAFETY: the swap chain has the waitable flag, so the handle is valid. `Waitable` closes
        // it.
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

    /// Does nothing for a size without area. `ResizeBuffers` needs every reference to the buffers
    /// gone, so the view is dropped and unbound first.
    pub(crate) fn resize(&mut self, gpu: &Gpu, size: Size) -> Result<(), RenderError> {
        if size.w == 0 || size.h == 0 || size == self.buffers {
            return Ok(());
        }
        self.target = None;
        // SAFETY: only the renderer uses the context.
        unsafe { gpu.context.OMSetRenderTargets(None, None) };
        // SAFETY: no reference to a buffer is left. A count of 0 and the unknown format keep what
        // the swap chain has.
        unsafe {
            self.chain
                .ResizeBuffers(0, size.w, size.h, DXGI_FORMAT_UNKNOWN, SWAP_FLAGS)
        }
        .map_err(call_error)?;
        self.buffers = size;
        self.target = Some(self.make_target(gpu)?);
        Ok(())
    }

    fn make_target(&self, gpu: &Gpu) -> Result<ID3D11RenderTargetView, RenderError> {
        // SAFETY: every swap chain has a buffer 0, which is a 2D texture.
        let buffer: ID3D11Texture2D = unsafe { self.chain.GetBuffer(0) }.map_err(call_error)?;
        let desc = D3D11_RENDER_TARGET_VIEW_DESC {
            Format: TARGET_FORMAT,
            ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_RTV { MipSlice: 0 },
            },
        };
        let mut view = None;
        // SAFETY: the buffer is live, and the description and the out pointer outlive the call.
        unsafe {
            gpu.device
                .CreateRenderTargetView(&buffer, Some(&desc), Some(&mut view))
        }
        .map_err(call_error)?;
        made(view)
    }
}

/// The factory that made the device's adapter, which must also make the swap chain.
fn factory_of(gpu: &Gpu) -> Result<IDXGIFactory2, RenderError> {
    let dxgi: IDXGIDevice = gpu.device.cast().map_err(call_error)?;
    // SAFETY: a getter on a live COM object.
    let adapter = unsafe { dxgi.GetAdapter() }.map_err(call_error)?;
    // SAFETY: as above.
    unsafe { adapter.GetParent() }.map_err(call_error)
}

fn wait_result(event: WAIT_EVENT) -> Result<bool, RenderError> {
    if event == WAIT_OBJECT_0 {
        Ok(true)
    } else if event == WAIT_TIMEOUT {
        Ok(false)
    } else {
        // SAFETY: reads this thread's last error, set by the wait just before.
        let error = unsafe { GetLastError() };
        Err(device_error(HRESULT::from_win32(error.0).0))
    }
}

impl Output for Swapchain {
    fn wait(&mut self) -> Result<bool, RenderError> {
        // SAFETY: the handle is open until `self` drops.
        let event = unsafe { WaitForSingleObjectEx(self.waitable.0, LATENCY_WAIT_MS, false) };
        wait_result(event)
    }

    fn target(&self) -> Option<&ID3D11RenderTargetView> {
        self.target.as_ref()
    }

    fn size(&self) -> Size {
        self.buffers
    }

    /// A success code such as `DXGI_STATUS_OCCLUDED` counts as presented.
    fn finish(&mut self, _gpu: &Gpu) -> Result<(), RenderError> {
        // SAFETY: the swap chain is live, and one thread at a time uses it.
        let result = unsafe { self.chain.Present(1, DXGI_PRESENT(0)) };
        if result.is_err() {
            return Err(device_error(result.0));
        }
        Ok(())
    }
}
