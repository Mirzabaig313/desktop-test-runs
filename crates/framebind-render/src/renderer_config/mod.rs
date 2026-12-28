//! What an app asks of the renderer: which stages are on, which backend it prefers, and whether
//! frames are measured. With the `lab` feature a config can also ask for the lab's checks.

#[cfg(any(test, feature = "lab"))]
mod lab;

#[cfg(any(test, feature = "lab"))]
use self::lab::LabChoices;
#[cfg(any(test, feature = "lab"))]
pub use self::lab::{IdentityCheck, MAX_REPLAY_PASSES, RetentionCheck};

/// A part of the renderer that can be turned on or off with a [`StageChoice`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RendererStage {
    /// The quad, shadow and glyph shaders compute their coordinates from the pixel's position and
    /// not by interpolation. On by default.
    PositionCoordinates,
    /// Quads, shadows and glyphs are cut to their clip in the vertex shader, so the fragment shader
    /// needs no clip test. Lines that lie inside their clip skip the test too. On by default.
    ///
    /// Needs [`RendererStage::PositionCoordinates`] and is ignored without it. That counts a
    /// `RendererStageNeeds` warning only when this stage was set to [`StageChoice::On`]. A device
    /// that cannot make the pipelines draws without them and counts `ClampedPipelinesFailed`.
    ClampedClip,
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs the
    /// `lab` feature.
    ///
    /// Redraws only the region that changed since the swapchain image was last drawn. Off by
    /// default, and only honoured with [`RendererConfig::with_lab_override`], because it relies on
    /// the device keeping an image's content between frames ([`RetentionCheck`] tests that).
    ///
    /// A frame that [`RendererStage::OpaquePath`] draws with depth is always redrawn in full.
    #[cfg(any(test, feature = "lab"))]
    PartialRedraw,
    /// The interiors of opaque quads are drawn apart from their edges, without blending. Where the
    /// device has a depth attachment that costs no memory, they also hide what lies under them. On
    /// by default.
    ///
    /// Needs [`RendererStage::ClampedClip`] and [`RendererStage::PositionCoordinates`]. Without
    /// them it is ignored and counts a `RendererStageNeeds` warning, also when it was left at its
    /// default.
    OpaquePath,
    /// Each present carries the time its frame should be shown, when the host gives one
    /// ([`Backend::draw_at`](crate::backend::Backend::draw_at)), so the compositor does not show it
    /// early. Uses `VK_GOOGLE_display_timing` and does nothing on a device without it. On by
    /// default.
    PresentTiming,
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs the
    /// `lab` feature.
    ///
    /// Pictures are kept in sRGB textures, which the sampler decodes, and not decoded in the
    /// shader. Opaque pixels are the same, but translucent edges come out slightly darker. Off by
    /// default, and only honoured with [`RendererConfig::with_lab_override`]. Vulkan only: Metal
    /// counts a `RendererStageNeeds` warning.
    #[cfg(any(test, feature = "lab"))]
    PictureSrgbTexture,
}

/// An app's choice for one [`RendererStage`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StageChoice {
    /// On or off, as the stage's documentation says.
    #[default]
    Default,
    /// On.
    On,
    /// Off.
    Off,
}

/// The backend an app prefers on Windows, which has Direct3D 11 and Vulkan. Other platforms have a
/// single backend and ignore it.
///
/// The host tries the backends in order until one starts, and logs each one that does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BackendPreference {
    /// The platform's own order, which may change. Now the same as [`BackendPreference::Direct3D`].
    #[default]
    Default,
    /// Direct3D 11 first, then Vulkan, then Direct3D 11 on the CPU (WARP).
    Direct3D,
    /// Vulkan first, then Direct3D 11, then Direct3D 11 on the CPU (WARP).
    Vulkan,
}

impl RendererStage {
    /// What [`StageChoice::Default`] means for this stage.
    const fn on_by_default(self) -> bool {
        match self {
            RendererStage::PositionCoordinates
            | RendererStage::ClampedClip
            | RendererStage::OpaquePath
            | RendererStage::PresentTiming => true,
            #[cfg(any(test, feature = "lab"))]
            RendererStage::PartialRedraw | RendererStage::PictureSrgbTexture => false,
        }
    }
}

/// Whether to use the opaque path. The pipelines, the numbering and the splitting all follow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpaquePathPlan {
    Off,
    /// The stage is on, but a stage it needs is off. The backend counts a warning.
    NeedsClampedClip,
    /// The stage is on, with the stages it needs.
    On,
}

/// What an app asks of the renderer.
///
/// ```
/// use framebind_render::renderer_config::{RendererConfig, RendererStage, StageChoice};
///
/// const CONFIG: RendererConfig = RendererConfig::new()
///     .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
///     .with_frame_report(true);
/// assert!(CONFIG.is_stage_on(RendererStage::PositionCoordinates));
/// assert!(CONFIG.wants_frame_report());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct RendererConfig {
    position_coordinates: StageChoice,
    clamped_clip: StageChoice,
    opaque_path: StageChoice,
    present_timing: StageChoice,
    frame_report: bool,
    backend_preference: BackendPreference,
    #[cfg(any(test, feature = "lab"))]
    lab: LabChoices,
}

impl RendererConfig {
    /// A config with every stage at its default and no frame report.
    #[must_use]
    pub const fn new() -> RendererConfig {
        RendererConfig {
            position_coordinates: StageChoice::Default,
            clamped_clip: StageChoice::Default,
            opaque_path: StageChoice::Default,
            present_timing: StageChoice::Default,
            frame_report: false,
            backend_preference: BackendPreference::Default,
            #[cfg(any(test, feature = "lab"))]
            lab: LabChoices::new(),
        }
    }

    /// Sets the choice for `stage`.
    #[must_use]
    pub const fn with_stage(mut self, stage: RendererStage, choice: StageChoice) -> RendererConfig {
        match stage {
            RendererStage::PositionCoordinates => self.position_coordinates = choice,
            RendererStage::ClampedClip => self.clamped_clip = choice,
            #[cfg(any(test, feature = "lab"))]
            RendererStage::PartialRedraw => self.lab.partial_redraw = choice,
            RendererStage::OpaquePath => self.opaque_path = choice,
            RendererStage::PresentTiming => self.present_timing = choice,
            #[cfg(any(test, feature = "lab"))]
            RendererStage::PictureSrgbTexture => self.lab.picture_srgb_texture = choice,
        }
        self
    }

    /// Turns the frame report on or off. When on, the backend also measures GPU time.
    #[must_use]
    pub const fn with_frame_report(mut self, on: bool) -> RendererConfig {
        self.frame_report = on;
        self
    }

    /// Sets the backend the app prefers.
    #[must_use]
    pub const fn with_backend_preference(
        mut self,
        preference: BackendPreference,
    ) -> RendererConfig {
        self.backend_preference = preference;
        self
    }

    /// The backend the app prefers.
    pub const fn backend_preference(&self) -> BackendPreference {
        self.backend_preference
    }

    /// The choice made for `stage`, which can be [`StageChoice::Default`].
    pub const fn stage_choice(&self, stage: RendererStage) -> StageChoice {
        match stage {
            RendererStage::PositionCoordinates => self.position_coordinates,
            RendererStage::ClampedClip => self.clamped_clip,
            #[cfg(any(test, feature = "lab"))]
            RendererStage::PartialRedraw => self.lab.partial_redraw,
            RendererStage::OpaquePath => self.opaque_path,
            RendererStage::PresentTiming => self.present_timing,
            #[cfg(any(test, feature = "lab"))]
            RendererStage::PictureSrgbTexture => self.lab.picture_srgb_texture,
        }
    }

    /// Whether `stage` is on, with its default applied.
    pub const fn is_stage_on(&self, stage: RendererStage) -> bool {
        match self.stage_choice(stage) {
            StageChoice::On => true,
            StageChoice::Off => false,
            StageChoice::Default => stage.on_by_default(),
        }
    }

    /// Whether the clamped pipelines are asked for. They need both stages. A device may still not
    /// be able to make them.
    pub(crate) const fn clamps_clip(&self) -> bool {
        self.is_stage_on(RendererStage::ClampedClip)
            && self.is_stage_on(RendererStage::PositionCoordinates)
    }

    /// Whether to use the opaque path, which needs the clamped pipelines.
    pub(crate) const fn opaque_path_plan(&self) -> OpaquePathPlan {
        if !self.is_stage_on(RendererStage::OpaquePath) {
            OpaquePathPlan::Off
        } else if self.clamps_clip() {
            OpaquePathPlan::On
        } else {
            OpaquePathPlan::NeedsClampedClip
        }
    }

    /// Whether the backend measures the frame report.
    pub const fn wants_frame_report(&self) -> bool {
        self.frame_report
    }
}

impl Default for RendererConfig {
    fn default() -> RendererConfig {
        RendererConfig::new()
    }
}

#[cfg(test)]
mod tests;
