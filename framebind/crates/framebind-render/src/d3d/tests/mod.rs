//! The tests of `device.rs` need Windows. The others run on every system.

mod layout;
mod push;
mod shaders;

#[cfg(target_os = "windows")]
mod device;

use std::path::Path;

use super::shaders::ShaderGroup;
use super::shaders::hlsl::HLSL_FOLDER;
use super::{
    D3dStages, LATENCY_WAIT_MS, WAIT_TIMED_OUT, asks_for_a_stage_d3d_lacks, max_texture_side_px,
    stages_of, started_stages,
};
use crate::backend::RenderError;
use crate::pipelines::PipelineSet;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::warnings::{WARN_CLAMPED_UNAVAILABLE, WARN_OPAQUE_UNAVAILABLE};

const POSITION: RendererStage = RendererStage::PositionCoordinates;
const CLAMPED: RendererStage = RendererStage::ClampedClip;
const OPAQUE: RendererStage = RendererStage::OpaquePath;

/// `device.rs` holds these two to the bindings' values.
pub(super) const DEVICE_REMOVED: i32 = 0x887A_0005_u32 as i32;

pub(super) const DEVICE_RESET: i32 = 0x887A_0007_u32 as i32;

/// The checked-in HLSL of shader `name`.
fn checked_in_hlsl(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(HLSL_FOLDER)
        .join(format!("{name}.hlsl"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[cfg(target_os = "windows")]
thread_local! {
    /// The `HRESULT` the next frame fails with in place of its present or readback copy.
    static TOLD_FINISH: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    /// Picture creates fail as Direct3D's would.
    static REFUSE_CREATES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(target_os = "windows")]
pub(super) fn told_finish() -> Option<i32> {
    TOLD_FINISH.with(std::cell::Cell::take)
}

#[cfg(target_os = "windows")]
pub(super) fn fail_next_finish(code: i32) {
    TOLD_FINISH.with(|told| told.set(Some(code)));
}

#[cfg(target_os = "windows")]
pub(super) fn refuses_picture_creates() -> bool {
    REFUSE_CREATES.with(std::cell::Cell::get)
}

#[cfg(target_os = "windows")]
pub(super) fn refuse_picture_creates(refuse: bool) {
    REFUSE_CREATES.with(|told| told.set(refuse));
}

/// A build for the iPhone has no Vulkan backend, so the number itself stands there.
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
    // `winerror.h`: `MAKE_DXGI_HRESULT` of 5, 7 and 0x27.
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
    let (on, off) = (StageChoice::On, StageChoice::Off);
    assert!(!asks_for_a_stage_d3d_lacks(&RendererConfig::new()));
    assert!(!asks_for_a_stage_d3d_lacks(&with(POSITION, on)));
    assert!(asks_for_a_stage_d3d_lacks(&with(POSITION, off)));
    for stage in [CLAMPED, OPAQUE] {
        assert!(!asks_for_a_stage_d3d_lacks(&with(stage, on)), "{stage:?}");
    }
    assert!(!asks_for_a_stage_d3d_lacks(&with(OPAQUE, off)));
    // The opaque path at its default needs the clamped set, as on Vulkan.
    assert!(asks_for_a_stage_d3d_lacks(&with(CLAMPED, off)));
    let neither = with(CLAMPED, off).with_stage(OPAQUE, off);
    assert!(!asks_for_a_stage_d3d_lacks(&neither));
    for stage in [
        RendererStage::PartialRedraw,
        RendererStage::PictureSrgbTexture,
    ] {
        assert!(asks_for_a_stage_d3d_lacks(&with(stage, on)), "{stage:?}");
        assert!(!asks_for_a_stage_d3d_lacks(&with(stage, off)), "{stage:?}");
    }
}

#[test]
fn the_stages_follow_the_config() {
    let stages = |config: RendererConfig| stages_of(&config);
    let all = D3dStages {
        clamped: true,
        opaque: true,
        depth: true,
    };
    let none = D3dStages {
        clamped: false,
        opaque: false,
        depth: false,
    };
    assert_eq!(stages(RendererConfig::new()), all);
    let off = |stage| RendererConfig::new().with_stage(stage, StageChoice::Off);
    assert_eq!(stages(off(POSITION)), none);
    assert_eq!(stages(off(CLAMPED)), none);
    let clamped_only = D3dStages {
        clamped: true,
        ..none
    };
    assert_eq!(stages(off(OPAQUE)), clamped_only);
    assert_eq!(all.set(), PipelineSet::Clamped);
    assert_eq!(none.set(), PipelineSet::Position);
    // The lab's depth choice counts with its override only.
    let runs = RendererConfig::new().with_depth(false);
    assert_eq!(stages(runs), all);
    let runs = D3dStages {
        depth: false,
        ..all
    };
    assert_eq!(
        stages(
            RendererConfig::new()
                .with_depth(false)
                .with_lab_override(true)
        ),
        runs
    );
}

#[test]
fn a_refused_group_turns_its_stage_off_with_a_warning() {
    let all = stages_of(&RendererConfig::new());
    let start = |refused: Option<ShaderGroup>| {
        let mut warnings = Vec::new();
        let stages = started_stages(all, |group| Some(group) != refused, |w| warnings.push(w));
        (stages, warnings)
    };
    assert_eq!(start(None), (all, Vec::new()));
    let none = D3dStages {
        clamped: false,
        opaque: false,
        depth: false,
    };
    let both = vec![WARN_CLAMPED_UNAVAILABLE, WARN_OPAQUE_UNAVAILABLE];
    assert_eq!(start(Some(ShaderGroup::Clamped)), (none, both));
    let clamped_only = D3dStages {
        clamped: true,
        ..none
    };
    let opaque = vec![WARN_OPAQUE_UNAVAILABLE];
    assert_eq!(start(Some(ShaderGroup::Opaque)), (clamped_only, opaque));
    // A stage not wanted is not made, so nothing warns.
    let stages = started_stages(none, |_| panic!("not made"), |_| panic!("no warning"));
    assert_eq!(stages, none);
}

#[test]
fn feature_level_10_halves_the_largest_texture() {
    assert_eq!(max_texture_side_px(0xb100), 16_384);
    assert_eq!(max_texture_side_px(0xb000), 16_384);
    assert_eq!(max_texture_side_px(0xa100), 8_192);
    assert_eq!(max_texture_side_px(0xa000), 8_192);
}
