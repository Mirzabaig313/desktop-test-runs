//! The Direct3D 11 backend (Windows only). [`D3dBackend`] draws the
//! position-coordinate shader set and presents through a window's flip-model swap chain. An
//! off-screen renderer that reads its frames back serves the tests and `testing::d3d`.
//!
//! - The shaders are naga's HLSL of the WGSL, compiled ahead of time by FXC for Shader Model 4.0,
//!   which every feature level from 10_0 runs. `build.rs` embeds the bytecode.
//! - A texture is cleared before its last reference goes. Direct3D frees a resource only once the
//!   GPU work queued before its release is done, so the clear reaches the memory.
//! - Every glass surface is drawn as its fallback quad, and the Vulkan backend's other stages do
//!   not exist here. A config that asks for one gets a `RendererStageNeeds` warning.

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

/// The longest wait for the swap chain and for the GPU. The twin of `vulkan::WAIT_TIMEOUT_NS` and
/// Metal's `WAIT_TIMEOUT_MS`.
pub(crate) const LATENCY_WAIT_MS: u32 = 1_000;

/// `DXGI_ERROR_WAIT_TIMEOUT`: the `Device` code of a wait for the GPU that timed out.
pub(crate) const WAIT_TIMED_OUT: i32 = 0x887A_0027_u32 as i32;

/// The `Unsupported` text of a build without a `.cso` file for a shader in `shaders/d3d/`.
#[cfg(target_os = "windows")]
pub(crate) const NO_BYTECODE: &str = "d3d shaders not compiled";

/// Only the `HRESULT`: a message can name a path.
pub(crate) fn device_error(code: i32) -> RenderError {
    RenderError::Device(code)
}

#[cfg(target_os = "windows")]
pub(crate) fn call_error(error: windows::core::Error) -> RenderError {
    device_error(error.code().0)
}

/// A call that succeeded but wrote no object is `Device(E_NOTIMPL)`.
#[cfg(target_os = "windows")]
pub(crate) fn made<T>(object: Option<T>) -> Result<T, RenderError> {
    object.ok_or_else(|| device_error(windows::Win32::Foundation::E_NOTIMPL.0))
}

/// Whether `config` turns the position-coordinates shaders off, the only ones this backend has, or
/// turns another stage on. A stage at its default asks for nothing.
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

/// The largest side of a 2D texture at a feature level, from Direct3D's feature level tables.
pub(crate) fn max_texture_side_px(level: i32) -> u32 {
    const LEVEL_11_0: i32 = 0xb000;
    if level >= LEVEL_11_0 { 16_384 } else { 8_192 }
}
