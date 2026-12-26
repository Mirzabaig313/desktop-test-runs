//! What Framebind's own lab asks of the renderer: the checks and measures that no app needs. It is
//! part of a build with the crate's `lab` feature only, so without the feature a config cannot ask
//! for any of it. With the feature a config still has to allow the lab override
//! ([`RendererConfig::with_lab_override`]) before the backend honours one of these choices.

#[cfg(doc)]
use super::RendererStage;
use super::{RendererConfig, StageChoice};

/// The most replay passes the lab draws per frame (see [`RendererConfig::with_replay_passes`]).
/// The lab property's `replay` key checks against it too, so there is one number.
pub const MAX_REPLAY_PASSES: u8 = 64;

/// A readback check of the lab: it compares two drawings of a frame's scene, copied to host memory
/// and compared on the render thread, and logs numbers, never a pixel. The checks other than
/// [`IdentityCheck::Partial`] and [`IdentityCheck::Opaque`] draw the scene twice into an
/// offscreen image and log
/// `identity stage=<name> differing_pixels=<n> max_channel_delta=<d> pixels=<n> pass=<0|1>`;
/// `Partial` compares the frame as the backend drew it with a full redraw and has its own line.
/// See [`RendererConfig::with_identity_check`].
///
/// The enum is `#[non_exhaustive]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// The lab's part of a [`RendererConfig`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct LabChoices {
    pub(super) partial_redraw: StageChoice,
    pub(super) picture_srgb_texture: StageChoice,
    allowed: bool,
    /// 0 is off.
    replay_passes: u8,
    identity_check: Option<IdentityCheck>,
    retention_check: Option<RetentionCheck>,
    /// `Some(false)` forces runs, `Some(true)` asks for depth and counts a device without it,
    /// `None` leaves it to the device.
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
        self.lab.allowed = allowed;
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
        self.lab.replay_passes = passes;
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
        self.lab.identity_check = Some(check);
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
        self.lab.retention_check = Some(check);
        self
    }

    /// With the lab's depth choice for [`RendererStage::OpaquePath`]: `false` forces runs on a
    /// device that has depth, and `true` asks for depth, which a device without it ignores and
    /// the backend counts as one `DepthModeFailed` warning. Without this call the device
    /// decides, and counts nothing. The lab property's `depth` key sets this.
    ///
    /// It is honoured only when the config also allows the lab override
    /// ([`RendererConfig::with_lab_override`]), and only with the stage in use.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub const fn with_depth(mut self, on: bool) -> RendererConfig {
        self.lab.depth = Some(on);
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
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub const fn with_incremental_present(mut self, on: bool) -> RendererConfig {
        self.lab.incremental_present = on;
        self
    }

    /// With every glass backdrop drawn and blurred again in every frame or not, as when what lies under
    /// it changes: a scene that stands still then costs what a moving one does, and
    /// [`FrameReport::glass_gpu_ns`](crate::report::FrameReport::glass_gpu_ns) is new in each frame. With
    /// replay asked for too ([`RendererConfig::with_replay_passes`]) the passes run once the frame was
    /// submitted and not before it, so they draw its glass as glass, from the backdrops that frame drew
    /// (without this call each surface is its solid fallback under replay), and the replay line gets the
    /// glass pass's own times. The lab property's `glass` key sets this.
    ///
    /// It is honoured only when the config also allows the lab override
    /// ([`RendererConfig::with_lab_override`]), and by the Vulkan backend only, as replay is. A surface
    /// over a secret stays its solid fallback, and the budget of the glass pass still holds.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    #[must_use]
    pub const fn with_glass_drawn_again(mut self, on: bool) -> RendererConfig {
        self.lab.glass_drawn_again = on;
        self
    }

    /// Whether every glass backdrop is to be drawn again in every frame. Not checked against the lab
    /// override.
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

    /// Whether incremental present was asked for. Not checked against the lab override.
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

    /// The depth choice asked for. Not checked against the lab override.
    pub(crate) const fn depth_choice(&self) -> Option<bool> {
        self.lab.depth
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
        self.lab.retention_check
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
        self.lab.identity_check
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
        self.lab.replay_passes
    }

    /// Whether the lab property may change this config.
    ///
    /// For Framebind's own lab, [outside the version promise](crate#what-is-promised).
    pub const fn allows_lab_override(&self) -> bool {
        self.lab.allowed
    }
}
