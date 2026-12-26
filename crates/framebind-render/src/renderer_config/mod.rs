//! What an app asks of the renderer: which stages are on and whether it measures a frame report. A
//! build with the crate's `lab` feature, which is Framebind's own galleries and tests, can ask for
//! the lab's checks as well (`lab.rs`).
//!
//! A stage is a renderer change that is built behind a choice, so a device can compare it with
//! today's drawing. Each stage is in one state ("Renderer stages" in
//! `docs/reference/framebind-render.md`): in the Lab state [`StageChoice::Default`] means off and
//! only [`StageChoice::On`] turns it on; in the Default state it means on and
//! [`StageChoice::Off`] opts out. A new [`RendererConfig`] turns on the stages in the Default
//! state ([`RendererStage::PositionCoordinates`], [`RendererStage::ClampedClip`],
//! [`RendererStage::OpaquePath`] and [`RendererStage::PresentTiming`]) and measures nothing.
//!
//! On a platform with more than one backend the config also names the one an app prefers
//! ([`BackendPreference`]).

#[cfg(any(test, feature = "lab"))]
mod lab;

#[cfg(any(test, feature = "lab"))]
use self::lab::LabChoices;
#[cfg(any(test, feature = "lab"))]
pub use self::lab::{IdentityCheck, MAX_REPLAY_PASSES, RetentionCheck};

/// A renderer change that is built behind a [`StageChoice`].
///
/// The enum is `#[non_exhaustive]`: later stages add variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RendererStage {
    /// The quad, shadow, glyph and colour-glyph shaders compute their coordinates in the
    /// fragment stage from the pixel's position and flat values, where today's shaders
    /// interpolate them from the vertices. Default state: on unless the choice is
    /// [`StageChoice::Off`], which keeps today's interpolating shaders.
    PositionCoordinates,
    /// Clamps each quad, shadow, glyph and colour glyph to the clip snapped to whole pixels in
    /// the vertex stage, so their fragment stages need no clip test. The stage needs
    /// [`RendererStage::PositionCoordinates`], which is on by default: with that stage opted
    /// out the stage is ignored, and the backend counts one `RendererStageNeeds` warning only
    /// when the choice is [`StageChoice::On`]; at its default the stage follows stage 0b out
    /// without a warning. If the device cannot make the clamped pipelines, or stage 0b's own
    /// pipelines had failed, the backend keeps the pipelines it had and counts one
    /// `ClampedPipelinesFailed` warning. A line inside its clip draws with the clamped line
    /// shader; a line that crosses it keeps today's pipeline and clip test. Default state: on
    /// unless the choice is [`StageChoice::Off`], which keeps the position-coordinates pipelines
    /// without the clamp.
    ClampedClip,
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised), and part of a
    /// build with the crate's `lab` feature only.
    ///
    /// Redraws only the region that changed since the acquired swapchain image was last drawn,
    /// with a second render pass that loads the image in place of clearing it, and counts the
    /// pixels each frame redraws
    /// ([`FrameReport::damage_pixels`](crate::report::FrameReport::damage_pixels)). The stage
    /// needs no other stage. It needs the lab override: the backend turns the path on only when
    /// the config allows the lab override ([`RendererConfig::with_lab_override`]) and the
    /// choice is `On`, because the path draws over pixels the image kept from an earlier frame
    /// and whether a device keeps them is asked by the retention check
    /// ([`RetentionCheck`]), device by device. Incremental present stays off with this stage on
    /// unless the lab asks for it ([`RendererConfig::with_incremental_present`]).
    ///
    /// A depth frame of [`RendererStage::OpaquePath`] takes the whole surface, because the region
    /// pass has no depth attachment. The opaque path is on by default, so on a device with depth
    /// every app frame is a depth frame and this stage redraws in full (and still hashes the
    /// damage) unless the config opts out of the opaque path or the lab forces it to runs
    /// ([`RendererConfig::with_depth`] with `false`), whose frames keep their region.
    /// Lab state: off unless chosen.
    #[cfg(any(test, feature = "lab"))]
    PartialRedraw,
    /// The opaque path: a quad's opaque interior is kept apart from its edges, which are drawn
    /// as strips by the clamped quad shader, and the interior is drawn flat with blending off,
    /// in an order that keeps paint order (by depth where the device holds a depth image at no
    /// physical cost, else in runs). With the stage on the backend makes the flat pipeline and
    /// chooses the depth mode, and the packer numbers the instances in paint order.
    ///
    /// The strips are clamped quads, so the stage needs [`RendererStage::ClampedClip`], which
    /// in turn needs [`RendererStage::PositionCoordinates`]: with either opted out the stage is
    /// not used and the backend counts one `RendererStageNeeds` warning, at its default and
    /// chosen [`StageChoice::On`] alike (unlike stage 1, which follows an opt-out of stage 0b
    /// without a warning unless it was chosen `On`). If
    /// the device cannot make the clamped pipelines, stage 1 does not draw and neither does this
    /// stage (the `ClampedPipelinesFailed` warning is the one counted). The stage needs no lab
    /// override, as `ClampedClip` needs none: it relies on no property that a device must be
    /// asked for (the depth mode is read from what the device reports: depth where the device has
    /// a lazily allocated memory type and D16 as a depth attachment, runs elsewhere, with no
    /// warning). Default state: on unless the choice is [`StageChoice::Off`], which keeps the
    /// clamped pipelines drawing each quad whole.
    OpaquePath,
    /// Gives each present the time its frame is meant to be shown, when the host passes one
    /// ([`Backend::draw_at`](crate::backend::Backend::draw_at)): a
    /// `VkPresentTimesInfoGOOGLE` chained to the present
    /// (`VK_GOOGLE_display_timing`), so the compositor holds the buffer until that refresh
    /// instead of showing it at the first composition after it is ready. The stage needs no
    /// other stage and no lab override. A device that does not list the extension, and a frame
    /// the host sent no time with, present as without the stage. Default state: on unless the
    /// choice is [`StageChoice::Off`], which keeps every present free of a time.
    PresentTiming,
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised), and part of a
    /// build with the crate's `lab` feature only.
    ///
    /// Draws pictures from `R8G8B8A8_SRGB` textures, whose sampler decodes each texel before it
    /// filters, with picture shaders that decode nothing, in place of `R8G8B8A8_UNORM` textures
    /// whose shaders divide by alpha, decode and multiply again. The two draw the same opaque
    /// pixels; at partial alpha this form decodes premultiplied channels, so an edge reads a little
    /// darker. It is one of the two colour forms a lab run measures against each other. The stage
    /// needs no other stage. It needs the lab override: the Vulkan backend uses the form only when
    /// the config allows the lab override ([`RendererConfig::with_lab_override`]) and the choice is
    /// `On`; without the override the choice is ignored. Metal has no such form and counts one
    /// `RendererStageNeeds` warning when the stage is chosen `On`. Lab state: off unless chosen.
    #[cfg(any(test, feature = "lab"))]
    PictureSrgbTexture,
}

/// An app's choice for one [`RendererStage`].
///
/// The enum is `#[non_exhaustive]`: it follows the states a stage can be in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StageChoice {
    /// Follow the stage's state: off in the Lab state, on in the Default state.
    #[default]
    Default,
    /// Turn the stage on.
    On,
    /// Turn the stage off.
    Off,
}

/// The backend an app would rather draw with, on a platform that has more than one: Windows,
/// with Direct3D 11 and Vulkan. Every other platform has one backend (Vulkan on Android and
/// Linux, Metal on Apple systems) and ignores it.
///
/// On Windows the host tries the backends in an order, and the next one when a backend cannot
/// start; it logs each one it gives up. The preference chooses the order. Direct3D 11 is not built, so a Windows host starts on Vulkan
/// whatever the preference says.
///
/// The enum is `#[non_exhaustive]`: a later backend adds a variant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BackendPreference {
    /// The platform's own order. On Windows: Direct3D 11 on the GPU, then Vulkan, then
    /// Direct3D 11 on WARP, the software renderer of Windows. The platform's order is not part of
    /// this API: `Direct3D` and `Vulkan` fix one.
    #[default]
    Default,
    /// Direct3D 11 first, then Vulkan, then WARP, whatever the platform's order is.
    Direct3D,
    /// Vulkan first, then Direct3D 11 on the GPU, then WARP.
    Vulkan,
}

impl RendererStage {
    /// Whether `StageChoice::Default` turns this stage on, by the stage's state.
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

/// What the config asks of the opaque path, read against the stages it needs. The one rule
/// behind the backend's three choices (the pipelines, the numbering and the splitting), so they
/// cannot disagree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpaquePathPlan {
    /// The stage is off.
    Off,
    /// The stage is on, at its default or chosen `On`, and [`RendererConfig::clamps_clip`] is
    /// off: the strips need the clamped quad shader, so the stage is not used and the backend
    /// counts one warning.
    NeedsClampedClip,
    /// The stage is on and stage 1 is on with stage 0b.
    On,
}

/// What an app asks of the renderer. Build it with [`RendererConfig::new`] and the `with_`
/// builders; it is `#[non_exhaustive]`, so fields can be added without a break, and `Copy`.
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
    /// A config that makes no choice: every stage follows its state (on in the Default state,
    /// off in the Lab state), and no frame report is measured.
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

    /// With the choice for `stage` set; a later call for the same stage replaces the earlier.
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

    /// With the frame report on or off. On, the backend measures the GPU time of each frame
    /// where the device can give one.
    #[must_use]
    pub const fn with_frame_report(mut self, on: bool) -> RendererConfig {
        self.frame_report = on;
        self
    }

    /// With `preference` as the backend the app would rather draw with, on a platform that has
    /// more than one ([`BackendPreference`]). A later call replaces it. It changes no stage.
    #[must_use]
    pub const fn with_backend_preference(
        mut self,
        preference: BackendPreference,
    ) -> RendererConfig {
        self.backend_preference = preference;
        self
    }

    /// The backend the app would rather draw with ([`RendererConfig::with_backend_preference`]).
    pub const fn backend_preference(&self) -> BackendPreference {
        self.backend_preference
    }

    /// The choice recorded for `stage`, before it is read against the stage's state.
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

    /// Whether `stage` is on: its choice read against the stage's state, so `Default` is on
    /// only for a stage that is on by default.
    pub const fn is_stage_on(&self, stage: RendererStage) -> bool {
        match self.stage_choice(stage) {
            StageChoice::On => true,
            StageChoice::Off => false,
            StageChoice::Default => stage.on_by_default(),
        }
    }

    /// Whether this config asks for the clamped pipelines to draw: stage 1 on and stage 0b on,
    /// as the backend's `ClampedClipChoice::On`. The cost model reads it; a device that cannot
    /// make stage 0b's pipelines or the clamped set draws without the clamped one whatever
    /// this says.
    pub(crate) const fn clamps_clip(&self) -> bool {
        self.is_stage_on(RendererStage::ClampedClip)
            && self.is_stage_on(RendererStage::PositionCoordinates)
    }

    /// What this config asks of the opaque path: the stage read against stage 1 and stage 0b
    /// ([`RendererConfig::clamps_clip`]). Without them the stage is not used and asks for a
    /// warning, at its default and chosen `On` alike (the maintainer, 2026-11-30); stage 1's own
    /// rule, to follow an opt-out of stage 0b silently, is not this stage's. The lab override is
    /// not a condition. The backend's pipelines, the packer's numbering and its splitting all
    /// read this one answer.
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
