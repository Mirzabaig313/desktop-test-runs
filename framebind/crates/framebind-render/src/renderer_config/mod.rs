//! What an app asks of the renderer: which stages are on, whether it measures a frame report,
//! and whether the lab property may change the rest.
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

/// The most replay passes the lab draws per frame (see [`RendererConfig::with_replay_passes`]).
/// The lab property's `replay` key checks against it too, so there is one number.
pub const MAX_REPLAY_PASSES: u8 = 64;

/// A renderer change that is built behind a [`StageChoice`].
///
/// The enum is `#[non_exhaustive]`: later stages add variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// Draws pictures from `R8G8B8A8_SRGB` textures, whose sampler decodes each texel before it
    /// filters, with picture shaders that decode nothing, in place of `R8G8B8A8_UNORM` textures
    /// whose shaders divide by alpha, decode and multiply again. The two draw the same opaque
    /// pixels; at partial alpha this form decodes premultiplied channels, so an edge reads a little
    /// darker. It is one of the two colour forms a lab run measures against each other. The stage
    /// needs no other stage. It needs the lab override: the Vulkan backend uses the form only when
    /// the config allows the lab override ([`RendererConfig::with_lab_override`]) and the choice is
    /// `On`; without the override the choice is ignored. Metal has no such form and counts one
    /// `RendererStageNeeds` warning when the stage is chosen `On`. Lab state: off unless chosen.
    PictureSrgbTexture,
}

/// An app's choice for one [`RendererStage`].
///
/// The enum is `#[non_exhaustive]`: it follows the states a stage can be in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

/// A readback check of the lab: it compares two drawings of a frame's scene, copied to host memory
/// and compared on the render thread, and logs numbers, never a pixel. The checks other than
/// [`IdentityCheck::Partial`] and [`IdentityCheck::Opaque`] draw the scene twice into an
/// offscreen image and log
/// `identity stage=<name> differing_pixels=<n> max_channel_delta=<d> pixels=<n> pass=<0|1>`;
/// `Partial` compares the frame as the backend drew it with a full redraw and has its own line.
/// See [`RendererConfig::with_identity_check`].
///
/// The enum is `#[non_exhaustive]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum IdentityCheck {
    /// Today's pipelines against stage 0b's position-coordinates pipelines. It passes when no
    /// channel differs by more than 4 levels and at most 0.15% of the pixels differ (a bound set
    /// from one device, the Poco X8 Pro).
    ///
    /// This check, [`IdentityCheck::SelfCheck`] and [`IdentityCheck::Clamp`] draw frames of the
    /// colour-only pass only. The opaque path is on by default, so on a device with depth every
    /// app frame is a depth frame, which they cannot draw: the backend counts one
    /// `IdentityUnavailable` warning and compares nothing, unless the config opts out of the
    /// opaque path or forces it to runs ([`RendererConfig::with_depth`] with `false`).
    Coordinates,
    /// Today's pipelines against themselves: the harness's own check. It passes only when the
    /// two images are byte for byte equal, which shows the readback adds no difference. On a
    /// device with depth it needs the opaque path opted out (see [`IdentityCheck::Coordinates`]).
    SelfCheck,
    /// Stage 0b's position-coordinates pipelines against the clamped pipelines of
    /// [`RendererStage::ClampedClip`]. It passes only when the two images are byte for byte
    /// equal. The check needs the position and the clamped pipelines; when the device cannot make
    /// either, the backend counts one `IdentityUnavailable` warning and draws without it. On a
    /// device with depth it needs the opaque path opted out (see [`IdentityCheck::Coordinates`]).
    Clamp,
    /// Compares each frame drawn by [`RendererStage::PartialRedraw`] with the same frame drawn
    /// in full into an offscreen image. The check copies the image the backend drew (the
    /// swapchain's, which the lab makes with `TRANSFER_SRC` usage where the surface allows it;
    /// otherwise a copy of the swapchain kept in the backend's own offscreen images, which does
    /// not prove that a device keeps its images between frames) and compares it with the full
    /// redraw. It logs `identity stage=partial differing=<n> pixels=<n> pass=<0|1>` and passes
    /// only when the two are byte for byte equal. It needs `RendererStage::PartialRedraw` on:
    /// without it the backend counts one `IdentityUnavailable` warning and draws without the
    /// check. A depth frame of the opaque path takes the whole surface, so the frame the backend
    /// drew is already a full redraw and the comparison could not fail: the check skips it and
    /// counts one `IdentityUnavailable` warning. The opaque path is on by default, so on a device
    /// with depth the check compares nothing unless the config opts out of the opaque path or
    /// forces it to runs ([`RendererConfig::with_depth`] with `false`). Each check frame holds
    /// three surface-sized offscreen allocations, and the fallback keeps one more image for each
    /// swapchain image, so it is for the lab only.
    Partial,
    /// Stage 1's drawing of a frame against [`RendererStage::OpaquePath`]'s, with depth and
    /// then in runs, byte for byte. It packs the frame three ways of its own and logs one
    /// `identity stage=opaque order=<depth|runs> ...` line for each comparison; a device without
    /// depth, or `depth=0`, compares in runs only. It needs the opaque path started: without it
    /// the backend counts one `IdentityUnavailable` warning and draws without the check. A mode
    /// the check cannot pack as meant gets no line and counts the same warning once.
    Opaque,
}

/// A check of the lab that asks whether a swapchain image keeps its content from one present to
/// the next acquire on this device, which stage 3 (partial redraw) needs. It draws a marker
/// frame and presents ordinary frames until the marker's image comes back. See
/// [`RendererConfig::with_retention_check`].
///
/// The enum is `#[non_exhaustive]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RetentionCheck {
    /// Copies the returned image to host memory and compares it with the marker, on a swapchain
    /// created with `TRANSFER_SRC` usage where the surface allows it. It logs
    /// `retention images=<n> usage=<flags> kept=<0|1|unknown> differing=<n>`: numbers only,
    /// never a pixel.
    Bytes,
    /// Captures nothing, on the swapchain the app has, without the extra usage: one marker
    /// frame, then frames that load the image (`LOAD`, from `PRESENT_SRC_KHR`) with a render
    /// area of one pixel and draw nothing. The marker colour stays on the screen when the
    /// images keep their content, and the person at the phone looks once. It logs
    /// `retention look images=<n> usage=<flags> frames=<n>` when it ends.
    Look,
}

/// The backend an app would rather draw with, on a platform that has more than one: Windows,
/// with Direct3D 11 and Vulkan. Every other platform has one backend (Vulkan on Android and
/// Linux, Metal on Apple systems) and ignores it.
///
/// On Windows the host tries the backends in an order, and the next one when a backend cannot
/// start; it logs each one it gives up. The preference chooses the order, and the lab override's
/// `backend` key replaces it. Direct3D 11 is not built, so a Windows host starts on Vulkan
/// whatever the preference says.
///
/// The enum is `#[non_exhaustive]`: a later backend adds a variant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
            RendererStage::PartialRedraw => false,
            RendererStage::PictureSrgbTexture => false,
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
/// assert!(!CONFIG.allows_lab_override());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RendererConfig {
    position_coordinates: StageChoice,
    clamped_clip: StageChoice,
    partial_redraw: StageChoice,
    opaque_path: StageChoice,
    present_timing: StageChoice,
    picture_srgb_texture: StageChoice,
    frame_report: bool,
    lab_override: bool,
    /// 0 is off.
    replay_passes: u8,
    identity_check: Option<IdentityCheck>,
    retention_check: Option<RetentionCheck>,
    /// `Some(false)` forces runs, `Some(true)` asks for depth and counts a device without it,
    /// `None` leaves it to the device.
    depth: Option<bool>,
    incremental_present: bool,
    backend_preference: BackendPreference,
}

impl RendererConfig {
    /// A config that makes no choice: every stage follows its state (on in the Default state,
    /// off in the Lab state), no frame report is measured, and the lab property is ignored.
    #[must_use]
    pub const fn new() -> RendererConfig {
        RendererConfig {
            position_coordinates: StageChoice::Default,
            clamped_clip: StageChoice::Default,
            partial_redraw: StageChoice::Default,
            opaque_path: StageChoice::Default,
            present_timing: StageChoice::Default,
            picture_srgb_texture: StageChoice::Default,
            frame_report: false,
            lab_override: false,
            replay_passes: 0,
            identity_check: None,
            retention_check: None,
            depth: None,
            incremental_present: false,
            backend_preference: BackendPreference::Default,
        }
    }

    /// With the choice for `stage` set; a later call for the same stage replaces the earlier.
    #[must_use]
    pub const fn with_stage(mut self, stage: RendererStage, choice: StageChoice) -> RendererConfig {
        match stage {
            RendererStage::PositionCoordinates => self.position_coordinates = choice,
            RendererStage::ClampedClip => self.clamped_clip = choice,
            RendererStage::PartialRedraw => self.partial_redraw = choice,
            RendererStage::OpaquePath => self.opaque_path = choice,
            RendererStage::PresentTiming => self.present_timing = choice,
            RendererStage::PictureSrgbTexture => self.picture_srgb_texture = choice,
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

    /// With the lab override allowed or not. Allowed, the host reads its lab channel and lets it
    /// change this config: the system property `debug.framebind.renderer` on Android, the launch
    /// argument `--lab` on the iPhone and the Mac, the variable `FRAMEBIND_RENDERER` on Windows
    /// and Linux. Not allowed, the channel is never read.
    ///
    /// Others can use the channel. On a Mac any unsandboxed process of the user can pass `--lab`.
    /// A lab root (`AppConfig::with_lab_root` of `framebind-host`) replaces the app's normal
    /// root, so an unlock screen there is skipped unless the lab root builds it too. An app that
    /// ships to users leaves the override off.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub const fn with_lab_override(mut self, allowed: bool) -> RendererConfig {
        self.lab_override = allowed;
        self
    }

    /// With the lab's replay mode asking for `passes` passes per frame: the backend also draws
    /// each frame's scene `passes` times into an offscreen image, times each pass with GPU
    /// timestamps, and reports the median of the last 20 frames
    /// ([`FrameReport::replay_median_ns`](crate::report::FrameReport::replay_median_ns)). The
    /// lab property's `replay` key sets this.
    ///
    /// It is honoured only when the config also allows the lab override
    /// ([`RendererConfig::with_lab_override`]) and the device can give GPU time. 0 is off, and
    /// so is a number above [`MAX_REPLAY_PASSES`]. The frame the user sees is drawn as before.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub const fn with_replay_passes(mut self, passes: u8) -> RendererConfig {
        self.replay_passes = passes;
        self
    }

    /// With the lab's readback check `check`: on each frame drawn, the backend draws the scene
    /// twice into an offscreen image (for [`IdentityCheck::Partial`]: draws the scene in full and
    /// compares it with the frame as the backend drew it), copies both to host memory, compares
    /// them and logs the counts ([`IdentityCheck`]). The lab property's `identity` key sets this.
    ///
    /// It is honoured only when the config also allows the lab override
    /// ([`RendererConfig::with_lab_override`]). The frame the user sees is drawn as before.
    /// Each check frame also makes three offscreen allocations of the surface's size (the
    /// image and two buffers, 41.9 MB on a 1268 by 2756 surface), so it is for the lab only.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub const fn with_identity_check(mut self, check: IdentityCheck) -> RendererConfig {
        self.identity_check = Some(check);
        self
    }

    /// With the lab's retention check `check`: after the first frame of each swapchain the
    /// backend draws a marker and presents ordinary frames until the marker's image comes back
    /// ([`RetentionCheck`]). The lab property's `retain` key sets this.
    ///
    /// It is honoured only when the config also allows the lab override
    /// ([`RendererConfig::with_lab_override`]). `RetentionCheck::Bytes` makes the swapchain with
    /// `TRANSFER_SRC` usage where the surface allows it; without this call the swapchain is
    /// made as before. The check replaces the app's frame with the marker for one frame and
    /// draws at most about ten frames in a row, so it is for the lab only.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub const fn with_retention_check(mut self, check: RetentionCheck) -> RendererConfig {
        self.retention_check = Some(check);
        self
    }

    /// With the lab's depth choice for [`RendererStage::OpaquePath`]: `false` forces runs on a
    /// device that has depth, and `true` asks for depth, which a device without it ignores and
    /// the backend counts as one `DepthModeFailed` warning. Without this call the device
    /// decides, and counts nothing. The lab property's `depth` key sets this.
    ///
    /// It is honoured only when the config also allows the lab override
    /// ([`RendererConfig::with_lab_override`]), and only with the stage in use.
    #[must_use]
    pub const fn with_depth(mut self, on: bool) -> RendererConfig {
        self.depth = Some(on);
        self
    }

    /// With incremental present asked for or not: `true` lets the Vulkan backend chain the
    /// frame's own rectangles into each present (`VK_KHR_incremental_present`), which is for a
    /// lab check of the damage Android's compositor receives. The lab property's `present` key
    /// sets this.
    ///
    /// It is honoured only when the config also allows the lab override
    /// ([`RendererConfig::with_lab_override`]), [`RendererStage::PartialRedraw`] is on, and the
    /// device lists the extension. Otherwise every present carries no region, as without this
    /// call, and with the lab override and the key but without the stage the backend counts one
    /// `RendererStageNeeds` warning.
    #[must_use]
    pub const fn with_incremental_present(mut self, on: bool) -> RendererConfig {
        self.incremental_present = on;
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

    /// Whether incremental present was asked for. Not checked against the lab override.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn incremental_present_asked(&self) -> bool {
        self.incremental_present
    }

    /// The depth choice asked for. Not checked against the lab override.
    pub(crate) const fn depth_choice(&self) -> Option<bool> {
        self.depth
    }

    /// The retention check asked for. Not checked against the lab override.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn retention_check(&self) -> Option<RetentionCheck> {
        self.retention_check
    }

    /// The readback check asked for. Not checked against the lab override.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn identity_check(&self) -> Option<IdentityCheck> {
        self.identity_check
    }

    /// The replay passes asked for; 0 is off. Not checked against the lab override.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn replay_passes(&self) -> u8 {
        self.replay_passes
    }

    /// The choice recorded for `stage`, before it is read against the stage's state.
    pub const fn stage_choice(&self, stage: RendererStage) -> StageChoice {
        match stage {
            RendererStage::PositionCoordinates => self.position_coordinates,
            RendererStage::ClampedClip => self.clamped_clip,
            RendererStage::PartialRedraw => self.partial_redraw,
            RendererStage::OpaquePath => self.opaque_path,
            RendererStage::PresentTiming => self.present_timing,
            RendererStage::PictureSrgbTexture => self.picture_srgb_texture,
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

    /// Whether the lab property may change this config.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    pub const fn allows_lab_override(&self) -> bool {
        self.lab_override
    }
}

impl Default for RendererConfig {
    fn default() -> RendererConfig {
        RendererConfig::new()
    }
}

#[cfg(test)]
mod tests;
