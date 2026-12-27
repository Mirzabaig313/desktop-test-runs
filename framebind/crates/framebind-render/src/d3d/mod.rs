//! The Direct3D 11 backend of the renderer (Windows only).
//! [`D3dBackend`](crate::d3d::D3dBackend) draws the scenes of the position-coordinate shader set, as
//! the Metal backend does, with the same instance layouts, ring, draw plan, atlases and picture
//! slots, and presents them through a flip-model swap chain of a window. An off-screen renderer that
//! reads its frames back serves tests and the public test handle `testing::d3d`. Design:
//! `docs/specs/2026-12-11-windows-linux-hosts-design.md`, sections 6.3, 6.4 and 6.7.
//!
//! - **The device** ([`D3dDevice`](crate::d3d::D3dDevice)): `Hardware` is the adapter DXGI ranks
//!   first for minimum power (on a machine with no GPU driver, the Basic Render Driver), `Warp` is
//!   WARP, Direct3D 11 on the CPU; both at feature level 11_1 down to 10_0. The constructor never falls back from one to the
//!   other: the host's start order does.
//! - **The shaders** are naga's HLSL of the WGSL (`shaders/hlsl.rs`, `shaders/d3d/*.hlsl`), compiled
//!   ahead of time by FXC for Shader Model 4.0, so that every feature level the device takes runs
//!   them; `build.rs` embeds the bytecode, and no compiler ships in an app.
//! - **The push block** is a 48-byte dynamic constant buffer at `b0`, written when a bind changes it.
//! - **The instances** go into a dynamic vertex buffer of `RING_BYTES`, split in two as the other
//!   backends split their rings: every map is `WRITE_NO_OVERWRITE`, after a wait for the frame that
//!   used the half before, so the buffer keeps one memory and a purge can wipe it (`ring.rs`).
//! - **Atlases and pictures** are textures the shaders read with loads (`shaders/texel_fetch.wgsl`),
//!   written with `UpdateSubresource` and made with their pixels. A texture is zeroed by a clear
//!   before its last reference goes; Direct3D keeps a resource until the GPU work queued before its
//!   release is done, so the clear runs before the memory is freed.
//! - **Frames in flight** are bounded by the swap chain's frame latency waitable object (maximum
//!   latency 1), waited at most `LATENCY_WAIT_MS`: a frame that waits longer is skipped with
//!   `AcquireTimeout`, its uploads kept.
//! - **Errors**: a failed call is `RenderError::Device` with its `HRESULT`, `DXGI_ERROR_DEVICE_REMOVED`
//!   and `DXGI_ERROR_DEVICE_RESET` among them; the host drops the backend and makes a new one.
//!
//! What it does not draw: the glass pass (every glass surface is its fallback quad, as Vulkan draws one without the `glass` feature) and
//! the Vulkan backend's lab stages (clamped clips, the opaque path, partial redraw, the picture sRGB
//! texture), which a config that asks for one counts once as `RendererStageNeeds`.

pub(crate) mod flow;
pub(crate) mod layout;
pub(crate) mod push;
pub(crate) mod shaders;

#[cfg(target_os = "windows")]
mod atlas;
#[cfg(target_os = "windows")]
mod backend;
#[cfg(target_os = "windows")]
mod device;
#[cfg(target_os = "windows")]
mod frame;
#[cfg(target_os = "windows")]
mod gpu_wait;
#[cfg(target_os = "windows")]
pub(crate) mod output;
#[cfg(target_os = "windows")]
mod pictures;
#[cfg(target_os = "windows")]
mod pipelines;
#[cfg(target_os = "windows")]
pub(crate) mod renderer;
#[cfg(target_os = "windows")]
mod report;
#[cfg(target_os = "windows")]
mod ring;
#[cfg(target_os = "windows")]
mod swapchain;
#[cfg(test)]
mod tests;

#[cfg(target_os = "windows")]
pub use self::backend::{D3dBackend, D3dDevice};

use crate::backend::RenderError;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};

/// How long a wait for the swap chain's frame latency waitable object, and for the GPU to finish
/// (the readback's and the purge's), lasts, in milliseconds: the `u32` of `WaitForSingleObjectEx`.
/// The twin of `vulkan::WAIT_TIMEOUT_NS` and Metal's `WAIT_TIMEOUT_MS`.
pub(crate) const LATENCY_WAIT_MS: u32 = 1_000;

/// `DXGI_ERROR_WAIT_TIMEOUT`: the `Device` code of a wait for the GPU that ended before the GPU did
/// (the readback's and the purge's). A test pins it to the bindings' value.
pub(crate) const WAIT_TIMED_OUT: i32 = 0x887A_0027_u32 as i32;

/// The `Unsupported` text of a build whose bytecode is missing: `shaders/d3d/` holds no `.cso` for a
/// shader yet, as before the `shaders` route of `scripts/build-desktop.sh` first ran.
#[cfg(target_os = "windows")]
pub(crate) const NO_BYTECODE: &str = "d3d shaders not compiled";

/// The `Device` error of a failed call whose `HRESULT` is `code`: the code alone, never a message,
/// which can name a path. Every failure of a call is one, `DEVICE_REMOVED` and `DEVICE_RESET`
/// included.
pub(crate) fn device_error(code: i32) -> RenderError {
    RenderError::Device(code)
}

/// The `Device` error of a `windows` call that failed ([`device_error`] of its `HRESULT`).
#[cfg(target_os = "windows")]
pub(crate) fn call_error(error: windows::core::Error) -> RenderError {
    device_error(error.code().0)
}

/// The object a call that succeeded wrote: a success that wrote none is `Device(E_NOTIMPL)`, the
/// code of "not implemented", never a made-up one.
#[cfg(target_os = "windows")]
pub(crate) fn made<T>(object: Option<T>) -> Result<T, RenderError> {
    object.ok_or_else(|| device_error(windows::Win32::Foundation::E_NOTIMPL.0))
}

/// Whether `config` chooses a stage this backend does not have: the position-coordinates shaders
/// turned off (it has only those), or any other stage turned on. A stage left at its default asks for
/// nothing.
pub(crate) fn asks_for_a_stage_d3d_lacks(config: &RendererConfig) -> bool {
    let on = |stage| config.stage_choice(stage) == StageChoice::On;
    #[cfg(any(test, feature = "lab"))]
    let lab_stage = on(RendererStage::PartialRedraw) || on(RendererStage::PictureSrgbTexture);
    #[cfg(not(any(test, feature = "lab")))]
    let lab_stage = false;
    config.stage_choice(RendererStage::PositionCoordinates) == StageChoice::Off
        || on(RendererStage::ClampedClip)
        || on(RendererStage::OpaquePath)
        || lab_stage
}

/// The largest side of a 2D texture at the feature level `level` (`D3D_FEATURE_LEVEL`'s number):
/// 16,384 from 11_0 up, 8,192 at 10_0 and 10_1 (Direct3D's feature level tables). A surface, an atlas
/// and a picture past it are refused.
pub(crate) fn max_texture_side_px(level: i32) -> u32 {
    const LEVEL_11_0: i32 = 0xb000;
    if level >= LEVEL_11_0 { 16_384 } else { 8_192 }
}
