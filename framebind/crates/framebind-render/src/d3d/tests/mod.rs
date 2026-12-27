//! The Direct3D 11 backend's tests. The pure ones run on any machine: the input layouts
//! (`layout.rs`) and the push block (`push.rs`) against the checked-in HLSL, the loop
//! (`../flow/tests.rs`) and the constants below; the HLSL itself and its manifest are checked by the
//! integration test `tests/d3d_shaders/`. The device ones need Windows (`device.rs`): GitHub's Windows
//! machine runs them on WARP and on its Basic Render Driver.

mod layout;
mod push;

#[cfg(target_os = "windows")]
mod device;

use std::path::Path;

use super::shaders::hlsl::HLSL_FOLDER;
use super::{LATENCY_WAIT_MS, WAIT_TIMED_OUT, asks_for_a_stage_d3d_lacks, max_texture_side_px};
use crate::backend::RenderError;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};

/// `DXGI_ERROR_DEVICE_REMOVED`: the GPU was taken away, or its driver updated or crashed.
/// `device.rs` pins it to the bindings' value.
pub(super) const DEVICE_REMOVED: i32 = 0x887A_0005_u32 as i32;

/// `DXGI_ERROR_DEVICE_RESET`: the device failed and was reset. `device.rs` pins it to the bindings'
/// value.
pub(super) const DEVICE_RESET: i32 = 0x887A_0007_u32 as i32;

/// The checked-in HLSL of shader `name` (`shaders/d3d/<name>.hlsl`), which the integration test
/// `every_hlsl_source_matches_its_manifest_hash` holds to naga's output of its WGSL.
fn checked_in_hlsl(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(HLSL_FOLDER)
        .join(format!("{name}.hlsl"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[cfg(target_os = "windows")]
thread_local! {
    /// Tests: the `HRESULT` the next frame fails with in place of its present or readback copy.
    static TOLD_FINISH: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    /// Tests: picture creates fail as Direct3D's would.
    static REFUSE_CREATES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The `HRESULT` a test told the next frame to fail with, taken.
#[cfg(target_os = "windows")]
pub(super) fn told_finish() -> Option<i32> {
    TOLD_FINISH.with(std::cell::Cell::take)
}

/// Makes the next frame of this thread fail with `code` where it presents or copies.
#[cfg(target_os = "windows")]
pub(super) fn fail_next_finish(code: i32) {
    TOLD_FINISH.with(|told| told.set(Some(code)));
}

/// Whether a test told picture creates to fail.
#[cfg(target_os = "windows")]
pub(super) fn refuses_picture_creates() -> bool {
    REFUSE_CREATES.with(std::cell::Cell::get)
}

/// Makes picture creates on this thread fail, or work again.
#[cfg(target_os = "windows")]
pub(super) fn refuse_picture_creates(refuse: bool) {
    REFUSE_CREATES.with(|told| told.set(refuse));
}

/// A build for the iPhone has no Vulkan backend to compare with, so the number itself stands there.
#[test]
fn the_d3d_timeout_equals_the_vulkan_timeout() {
    #[cfg(not(target_os = "ios"))]
    let vulkan_ms = crate::vulkan::WAIT_TIMEOUT_NS / 1_000_000;
    #[cfg(target_os = "ios")]
    let vulkan_ms = 1_000;
    assert_eq!(u64::from(LATENCY_WAIT_MS), vulkan_ms);
}

#[test]
fn the_dxgi_codes_are_the_documented_values() {
    // winerror.h: MAKE_DXGI_HRESULT(5), (7) and (0x27), facility 0x87a with the error bit.
    assert_eq!(DEVICE_REMOVED as u32, 0x887A_0005);
    assert_eq!(DEVICE_RESET as u32, 0x887A_0007);
    assert_eq!(WAIT_TIMED_OUT as u32, 0x887A_0027);
}

#[test]
fn a_device_error_keeps_its_code() {
    let error = super::device_error(DEVICE_REMOVED);
    assert!(matches!(error, RenderError::Device(code) if code == DEVICE_REMOVED));
    assert_eq!(error.to_string(), "device error -2005270523");
}

#[test]
fn only_a_stage_the_backend_lacks_asks_for_one() {
    let with = |stage, choice| RendererConfig::new().with_stage(stage, choice);
    assert!(!asks_for_a_stage_d3d_lacks(&RendererConfig::new()));
    let position = RendererStage::PositionCoordinates;
    assert!(!asks_for_a_stage_d3d_lacks(&with(
        position,
        StageChoice::On
    )));
    assert!(asks_for_a_stage_d3d_lacks(&with(
        position,
        StageChoice::Off
    )));
    for stage in [
        RendererStage::ClampedClip,
        RendererStage::OpaquePath,
        RendererStage::PartialRedraw,
        RendererStage::PictureSrgbTexture,
    ] {
        assert!(
            asks_for_a_stage_d3d_lacks(&with(stage, StageChoice::On)),
            "{stage:?}"
        );
        assert!(
            !asks_for_a_stage_d3d_lacks(&with(stage, StageChoice::Off)),
            "{stage:?}"
        );
    }
}

#[test]
fn feature_level_10_halves_the_largest_texture() {
    assert_eq!(max_texture_side_px(0xb100), 16_384);
    assert_eq!(max_texture_side_px(0xb000), 16_384);
    assert_eq!(max_texture_side_px(0xa100), 8_192);
    assert_eq!(max_texture_side_px(0xa000), 8_192);
}
