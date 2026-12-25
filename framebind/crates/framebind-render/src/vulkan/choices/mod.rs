//! What a [`RendererConfig`] turns on in the Vulkan backend, as a pure value the constructor
//! reads, so the mapping is tested without a device.

use super::depth::DepthRequest;
use super::lab::{allowed_identity_check, allowed_replay_passes, allowed_retention_check};
use crate::cost::ClipRouting;
use crate::pipelines::PipelineSet;
use crate::renderer_config::{
    IdentityCheck, OpaquePathPlan, RendererConfig, RendererStage, RetentionCheck, StageChoice,
};
use crate::shaders::PictureForm;

/// What the backend makes of the app's choice for `RendererStage::ClampedClip`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClampedClipChoice {
    /// The stage is off, or it is at its default while stage 0b is opted out (it follows stage 0b
    /// out, with no warning).
    Off,
    /// The app chose the stage `On` and stage 0b is off. The clamped set derives its local
    /// coordinates from the position, so the choice is ignored and counted as one warning.
    WithoutPosition,
    /// The stage is on and stage 0b is on.
    On,
}

/// What the backend does beyond today's drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BackendChoices {
    /// Write the two GPU timestamps of each frame (the frame report).
    pub(super) measure_gpu_time: bool,
    /// Draw with the position-coordinates pipelines (stage 0b).
    pub(super) position_pipelines: bool,
    /// What stage 1 asks for, read against stage 0b.
    pub(super) clamped_clip: ClampedClipChoice,
    /// Make a [`FrameReport`](crate::report::FrameReport) of each drawn frame on request.
    pub(super) frame_report: bool,
    /// Replay passes the lab draws for each frame, 1 to `MAX_REPLAY_PASSES`; 0 is off. Set only
    /// when the config allows the lab override.
    pub(super) replay_passes: u8,
    /// The readback check the lab runs on each frame drawn. Set only when the config allows the
    /// lab override.
    pub(super) identity: Option<IdentityCheck>,
    /// The retention check the backend runs on each swapchain. Set only when the config allows
    /// the lab override.
    pub(super) retain: Option<RetentionCheck>,
    /// Give a present the wanted time of its frame ([`RendererStage::PresentTiming`]): asks for
    /// `VK_GOOGLE_display_timing`, which a device that does not list it leaves off.
    pub(super) present_timing: bool,
    /// The colour form of the picture textures and shaders: form S only under
    /// [`RendererStage::PictureSrgbTexture`] with the lab override allowed, form U otherwise.
    pub(super) picture_form: PictureForm,
}

impl BackendChoices {
    /// The choices `config` makes. `RendererConfig::new()` makes the position pipelines of
    /// stage 0b, the clamped pipelines of stage 1 and the present times of
    /// [`RendererStage::PresentTiming`], all in the Default state, and nothing else.
    pub(super) fn of(config: &RendererConfig) -> BackendChoices {
        let position_pipelines = config.is_stage_on(RendererStage::PositionCoordinates);
        BackendChoices {
            measure_gpu_time: config.wants_frame_report(),
            position_pipelines,
            clamped_clip: clamped_clip_choice(config, position_pipelines),
            frame_report: config.wants_frame_report(),
            replay_passes: allowed_replay_passes(
                config.allows_lab_override(),
                config.replay_passes(),
            ),
            identity: allowed_identity_check(config.allows_lab_override(), config.identity_check()),
            retain: allowed_retention_check(config.allows_lab_override(), config.retention_check()),
            present_timing: config.is_stage_on(RendererStage::PresentTiming),
            picture_form: picture_form(config),
        }
    }
}

/// Form S when the config allows the lab override and turns
/// [`RendererStage::PictureSrgbTexture`] on: a lab stage, which an app alone cannot turn on.
/// Form U otherwise.
fn picture_form(config: &RendererConfig) -> PictureForm {
    if config.allows_lab_override() && config.is_stage_on(RendererStage::PictureSrgbTexture) {
        PictureForm::Srgb
    } else {
        PictureForm::Unorm
    }
}

/// What the backend does about the clamped pipeline set at start, before it tries to make it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ClampedPlan {
    /// Make the set: to draw with, or for the readback check that compares it with the position
    /// set. With neither, no clamped pipeline exists.
    pub(super) make: bool,
    /// Draw with the set once it exists.
    pub(super) draw: bool,
}

/// The plan for `choice` and `identity`. `position_in_use` is whether stage 0b's pipelines are
/// the ones in use: stage 1 is compared against stage 0b and derives its coordinates the same
/// way, so it draws only then.
pub(super) fn clamped_plan(
    choice: ClampedClipChoice,
    identity: Option<IdentityCheck>,
    position_in_use: bool,
) -> ClampedPlan {
    let draw = choice == ClampedClipChoice::On && position_in_use;
    ClampedPlan {
        make: draw || identity == Some(IdentityCheck::Clamp),
        draw,
    }
}

/// Whether the backend counts one `ClampedPipelinesFailed` warning: stage 1 is on with stage
/// 0b and the backend does not draw with the clamped set, because 0b's pipelines
/// were not in use or the set could not be made. `made` is whether the set exists after the
/// plan was carried out. It is the only warning of those cases, so it is counted once.
pub(super) fn clamped_warning(choice: ClampedClipChoice, plan: ClampedPlan, made: bool) -> bool {
    choice == ClampedClipChoice::On && !(plan.draw && made)
}

/// Whether the backend counts one `RendererStageNeeds` warning for the opaque path: the stage is
/// on, at its default or chosen `On`, while stage 1 or stage 0b is opted out (the maintainer,
/// 2026-11-30: unlike stage 1, stage 2 always warns).
pub(super) fn opaque_stage_needs_clamped_clip(config: &RendererConfig) -> bool {
    config.opaque_path_plan() == OpaquePathPlan::NeedsClampedClip
}

/// Whether the opaque path starts: the config chose it (`chosen`, [`crate::pack::opaque::opaque_path_choice`]) and
/// the backend draws with the clamped set (`clamped_in_use`), which the strips need. When the
/// device could not make the clamped set, stage 1 does not draw and neither does this path;
/// stage 1's own warning is the one counted.
pub(super) fn opaque_path_started(chosen: bool, clamped_in_use: bool) -> bool {
    chosen && clamped_in_use
}

/// What the config asks of the depth mode: the lab's `depth` choice, read only with the lab
/// override (the lab property is, and a choice an app set without it is not honoured). Without
/// a choice the device decides.
pub(super) fn depth_request(config: &RendererConfig) -> DepthRequest {
    let choice = config
        .depth_choice()
        .filter(|_| config.allows_lab_override());
    match choice {
        Some(false) => DepthRequest::ForceRuns,
        Some(true) => DepthRequest::Depth,
        None => DepthRequest::Device,
    }
}

/// How the frame report prices the kept scene while `set` draws: the clamped routing only for
/// the clamped set, counting the runs of the first `kept_lines` lines, the ones the ring keeps
/// (a line the ring drops is not drawn, so it adds no run). With no kept scene (`None`) there
/// is nothing to route.
pub(super) fn report_routing(set: PipelineSet, kept_lines: Option<u32>) -> ClipRouting {
    match (set, kept_lines) {
        (PipelineSet::Clamped, Some(kept_lines)) => ClipRouting::Clamped { kept_lines },
        (PipelineSet::Clamped, None) | (PipelineSet::Interpolated | PipelineSet::Position, _) => {
            ClipRouting::FragmentTest
        }
    }
}

/// Stage 1 read against stage 0b. Without stage 0b the stage is ignored, and counted as a warning
/// only when the app asked for it (`StageChoice::On`): at its default it follows stage 0b out
/// without a word. Stage 2 is separate: at its default it warns once while stage 0b is out, unless
/// `OpaquePath` is opted out too ([`opaque_stage_needs_clamped_clip`]).
fn clamped_clip_choice(config: &RendererConfig, position_on: bool) -> ClampedClipChoice {
    let stage = RendererStage::ClampedClip;
    if !config.is_stage_on(stage) {
        ClampedClipChoice::Off
    } else if position_on {
        ClampedClipChoice::On
    } else if config.stage_choice(stage) == StageChoice::On {
        ClampedClipChoice::WithoutPosition
    } else {
        ClampedClipChoice::Off
    }
}

#[cfg(test)]
mod tests;
