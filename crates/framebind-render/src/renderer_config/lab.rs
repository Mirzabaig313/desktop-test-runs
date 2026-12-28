//! What Framebind's own lab asks of the renderer. A backend honours these choices only when the
//! config allows the lab override ([`RendererConfig::with_lab_override`]).

#[cfg(doc)]
use super::RendererStage;
use super::{RendererConfig, StageChoice};

/// The most passes of [`RendererConfig::with_replay_passes`].
pub const MAX_REPLAY_PASSES: u8 = 64;

/// A check that draws a frame in two ways, compares the images and logs how many pixels differ,
/// never a pixel. See [`RendererConfig::with_identity_check`].
///
/// The log line is `identity stage=<name> differing_pixels=<n> max_channel_delta=<d> pixels=<n>
/// pass=<0|1>`. `Coordinates`, `SelfCheck`, `Clamp` and `Partial` cannot read a frame drawn with
/// depth. They then count one `IdentityUnavailable` warning, unless [`RendererStage::OpaquePath`]
/// is off or [`RendererConfig::with_depth`] is set to `false`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum IdentityCheck {
    /// The interpolating shaders against those of [`RendererStage::PositionCoordinates`]. Passes
    /// when at most 0.15 % of the pixels differ, by at most 4 levels.
    Coordinates,
    /// The interpolating shaders against themselves, to test the check. Passes when the images are
    /// equal.
    SelfCheck,
    /// The shaders of [`RendererStage::PositionCoordinates`] against those of
    /// [`RendererStage::ClampedClip`]. Passes when the images are equal.
    Clamp,
    /// A frame drawn by [`RendererStage::PartialRedraw`], which must be on, against the same frame
    /// drawn in full. Passes when the images are equal. Logs `identity stage=partial differing=<n>
    /// pixels=<n> pass=<0|1>`.
    ///
    /// It reads the swapchain image where the surface allows `TRANSFER_SRC`. Otherwise it reads a
    /// copy, which does not prove that the device keeps its images.
    Partial,
    /// The clamped pipelines against [`RendererStage::OpaquePath`], which must be on, once with
    /// depth and once in runs. Passes when the images are equal. Logs one line per comparison, with
    /// `order=<depth|runs>`.
    Opaque,
}

/// A check whether the device keeps a swapchain image's content from one present to the next, which
/// [`RendererStage::PartialRedraw`] needs. It draws a marker and presents frames until that image
/// comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RetentionCheck {
    /// Reads the image back and compares it with the marker. Needs `TRANSFER_SRC` on the surface.
    /// Logs `retention images=<n> usage=<flags> kept=<0|1|unknown> differing=<n>`.
    Bytes,
    /// Leaves it to a person: the marker's colour stays on the screen when the images are kept.
    /// Logs `retention look images=<n> usage=<flags> frames=<n>` at the end.
    Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct LabChoices {
    pub(super) partial_redraw: StageChoice,
    pub(super) picture_srgb_texture: StageChoice,
    allowed: bool,
    /// 0 is off.
    replay_passes: u8,
    identity_check: Option<IdentityCheck>,
    retention_check: Option<RetentionCheck>,
    /// `Some(false)` forces runs. `Some(true)` asks for depth, with a warning when there is none.
    depth: Option<bool>,
    incremental_present: bool,
    glass_drawn_again: bool,
}

impl LabChoices {
    pub(super) const fn new() -> LabChoices {
        LabChoices {
            partial_redraw: StageChoice::Default,
            picture_srgb_texture: StageChoice::Default,
            allowed: false,
            replay_passes: 0,
            identity_check: None,
            retention_check: None,
            depth: None,
            incremental_present: false,
            glass_drawn_again: false,
        }
    }
}

impl RendererConfig {
    /// Lets the host change this config from outside: with the system property
    /// `debug.framebind.renderer` on Android, the launch argument `--lab` on iPhone and Mac, and
    /// the variable `FRAMEBIND_RENDERER` on Windows and Linux.
    ///
    /// **Leave it off in an app that ships.** Others can use the channel: on a Mac, any unsandboxed
    /// process of the user can pass `--lab`. A lab root (`AppConfig::with_lab_root` of
    /// `framebind-host`) replaces the app's normal root, and with it an unlock screen.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub const fn with_lab_override(mut self, allowed: bool) -> RendererConfig {
        self.lab.allowed = allowed;
        self
    }

    /// Draws each frame's scene `passes` more times into an image that is not shown, and reports
    /// the median GPU time of a pass
    /// ([`FrameReport::replay_median_ns`](crate::report::FrameReport::replay_median_ns)). 0 and
    /// anything above [`MAX_REPLAY_PASSES`] turn it off.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs
    /// [`RendererConfig::with_lab_override`].
    #[must_use]
    pub const fn with_replay_passes(mut self, passes: u8) -> RendererConfig {
        self.lab.replay_passes = passes;
        self
    }

    /// Runs `check` on every frame, besides drawing it as usual. Each one allocates an image and
    /// two buffers of the surface's size.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs
    /// [`RendererConfig::with_lab_override`].
    #[must_use]
    pub const fn with_identity_check(mut self, check: IdentityCheck) -> RendererConfig {
        self.lab.identity_check = Some(check);
        self
    }

    /// Runs `check` after the first frame of each swapchain. The marker replaces the app's content
    /// for a moment.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs
    /// [`RendererConfig::with_lab_override`].
    #[must_use]
    pub const fn with_retention_check(mut self, check: RetentionCheck) -> RendererConfig {
        self.lab.retention_check = Some(check);
        self
    }

    /// Chooses how [`RendererStage::OpaquePath`] keeps paint order: with depth, or in runs. By
    /// default the device decides. Asking for depth on a device without it counts one
    /// `DepthModeFailed` warning.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs
    /// [`RendererConfig::with_lab_override`].
    #[must_use]
    pub const fn with_depth(mut self, on: bool) -> RendererConfig {
        self.lab.depth = Some(on);
        self
    }

    /// Passes each frame's changed rectangles to the compositor (`VK_KHR_incremental_present`).
    /// Needs [`RendererStage::PartialRedraw`], and counts one `RendererStageNeeds` warning without
    /// it.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs
    /// [`RendererConfig::with_lab_override`].
    #[must_use]
    pub const fn with_incremental_present(mut self, on: bool) -> RendererConfig {
        self.lab.incremental_present = on;
        self
    }

    /// Draws and blurs every glass backdrop again in every frame, so a still scene costs what a
    /// moving one does. Replay passes then draw glass too, and not its fallback. Vulkan only.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised). Needs
    /// [`RendererConfig::with_lab_override`].
    #[must_use]
    pub const fn with_glass_drawn_again(mut self, on: bool) -> RendererConfig {
        self.lab.glass_drawn_again = on;
        self
    }

    /// Does not check the lab override, and nor do the getters below.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn glass_drawn_again(&self) -> bool {
        self.lab.glass_drawn_again
    }

    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn incremental_present_asked(&self) -> bool {
        self.lab.incremental_present
    }

    pub(crate) const fn depth_choice(&self) -> Option<bool> {
        self.lab.depth
    }

    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn retention_check(&self) -> Option<RetentionCheck> {
        self.lab.retention_check
    }

    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn identity_check(&self) -> Option<IdentityCheck> {
        self.lab.identity_check
    }

    /// 0 is off.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn replay_passes(&self) -> u8 {
        self.lab.replay_passes
    }

    /// Whether the host may change this config from outside.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    pub const fn allows_lab_override(&self) -> bool {
        self.lab.allowed
    }
}
