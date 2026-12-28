//! What a [`RendererConfig`] turns on in the Vulkan backend.

use super::depth::DepthRequest;
#[cfg(any(test, feature = "lab"))]
use super::lab::{allowed_identity_check, allowed_replay_passes, allowed_retention_check};
use crate::cost::ClipRouting;
use crate::pipelines::PipelineSet;
#[cfg(any(test, feature = "lab"))]
use crate::renderer_config::{IdentityCheck, RetentionCheck};
use crate::renderer_config::{OpaquePathPlan, RendererConfig, RendererStage, StageChoice};
use crate::shaders::PictureForm;

/// What [`RendererStage::ClampedClip`] comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClampedClipChoice {
    /// Also when the stage is at its default and [`RendererStage::PositionCoordinates`] is off.
    Off,
    /// The app turned the stage on without [`RendererStage::PositionCoordinates`], which it needs.
    /// It is ignored with a warning.
    WithoutPosition,
    On,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BackendChoices {
    /// Write two GPU timestamps in each frame.
    pub(super) measure_gpu_time: bool,
    /// [`RendererStage::PositionCoordinates`].
    pub(super) position_pipelines: bool,
    /// [`RendererStage::ClampedClip`].
    pub(super) clamped_clip: ClampedClipChoice,
    /// Make a [`FrameReport`](crate::report::FrameReport) on request.
    pub(super) frame_report: bool,
    /// How often the lab replays each frame. 0 is off.
    #[cfg(any(test, feature = "lab"))]
    pub(super) replay_passes: u8,
    /// The readback check of the lab.
    #[cfg(any(test, feature = "lab"))]
    pub(super) identity: Option<IdentityCheck>,
    /// The retention check of the lab.
    #[cfg(any(test, feature = "lab"))]
    pub(super) retain: Option<RetentionCheck>,
    /// [`RendererConfig::with_glass_drawn_again`].
    #[cfg(any(test, feature = "lab"))]
    pub(super) glass_again: bool,
    /// [`RendererStage::PresentTiming`].
    pub(super) present_timing: bool,
    /// The colour form of the picture textures and shaders.
    pub(super) picture_form: PictureForm,
}

impl BackendChoices {
    /// The choices of the lab count only with the lab override.
    pub(super) fn of(config: &RendererConfig) -> BackendChoices {
        let position_pipelines = config.is_stage_on(RendererStage::PositionCoordinates);
        BackendChoices {
            measure_gpu_time: config.wants_frame_report(),
            position_pipelines,
            clamped_clip: clamped_clip_choice(config, position_pipelines),
            frame_report: config.wants_frame_report(),
            #[cfg(any(test, feature = "lab"))]
            replay_passes: allowed_replay_passes(
                config.allows_lab_override(),
                config.replay_passes(),
            ),
            #[cfg(any(test, feature = "lab"))]
            identity: allowed_identity_check(config.allows_lab_override(), config.identity_check()),
            #[cfg(any(test, feature = "lab"))]
            retain: allowed_retention_check(config.allows_lab_override(), config.retention_check()),
            #[cfg(any(test, feature = "lab"))]
            glass_again: config.allows_lab_override() && config.glass_drawn_again(),
            present_timing: config.is_stage_on(RendererStage::PresentTiming),
            picture_form: picture_form(config),
        }
    }

    /// Whether the readback check needs the clamped pipelines, also when nothing draws with them.
    pub(super) fn compares_clamp(&self) -> bool {
        #[cfg(any(test, feature = "lab"))]
        return self.identity == Some(IdentityCheck::Clamp);
        #[cfg(not(any(test, feature = "lab")))]
        false
    }
}

fn picture_form(config: &RendererConfig) -> PictureForm {
    #[cfg(any(test, feature = "lab"))]
    if config.allows_lab_override() && config.is_stage_on(RendererStage::PictureSrgbTexture) {
        return PictureForm::Srgb;
    }
    #[cfg(not(any(test, feature = "lab")))]
    let _ = config;
    PictureForm::Unorm
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ClampedPlan {
    /// Make the pipelines, to draw with or for the readback check.
    pub(super) make: bool,
    /// Draw with them once they exist.
    pub(super) draw: bool,
}

/// `position_in_use` is whether the position pipelines could be made. The clamped ones compute
/// their coordinates the same way and are not used without them.
pub(super) fn clamped_plan(
    choice: ClampedClipChoice,
    compares_clamp: bool,
    position_in_use: bool,
) -> ClampedPlan {
    let draw = choice == ClampedClipChoice::On && position_in_use;
    ClampedPlan {
        make: draw || compares_clamp,
        draw,
    }
}

/// Whether to count `ClampedPipelinesFailed`. `made` is whether the pipelines exist now.
pub(super) fn clamped_warning(choice: ClampedClipChoice, plan: ClampedPlan, made: bool) -> bool {
    choice == ClampedClipChoice::On && !(plan.draw && made)
}

/// Whether to count `RendererStageNeeds` for the opaque path. Unlike for
/// [`RendererStage::ClampedClip`], this includes a stage left at its default.
pub(super) fn opaque_stage_needs_clamped_clip(config: &RendererConfig) -> bool {
    config.opaque_path_plan() == OpaquePathPlan::NeedsClampedClip
}

/// The opaque path draws strips with the clamped pipelines, so it needs them in use.
pub(super) fn opaque_path_started(chosen: bool, clamped_in_use: bool) -> bool {
    chosen && clamped_in_use
}

/// The lab's choice of the depth mode. Without one the device decides.
pub(super) fn depth_request(config: &RendererConfig) -> DepthRequest {
    #[cfg(any(test, feature = "lab"))]
    if let Some(depth) = config
        .depth_choice()
        .filter(|_| config.allows_lab_override())
    {
        return if depth {
            DepthRequest::Depth
        } else {
            DepthRequest::ForceRuns
        };
    }
    #[cfg(not(any(test, feature = "lab")))]
    let _ = config;
    DepthRequest::Device
}

/// How the report prices the kept scene. `kept_lines` is the number of lines in the ring, `None`
/// without a scene.
pub(super) fn report_routing(set: PipelineSet, kept_lines: Option<u32>) -> ClipRouting {
    match (set, kept_lines) {
        (PipelineSet::Clamped, Some(kept_lines)) => ClipRouting::Clamped { kept_lines },
        (PipelineSet::Clamped, None) | (PipelineSet::Interpolated | PipelineSet::Position, _) => {
            ClipRouting::FragmentTest
        }
    }
}

/// Reads [`RendererStage::ClampedClip`] against [`RendererStage::PositionCoordinates`].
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
