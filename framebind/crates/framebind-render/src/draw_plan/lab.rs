//! Which frames the lab's passes can draw, and the warnings for those they cannot.

use super::FrameLayout;

#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
impl FrameLayout {
    /// Only replay draws a depth frame, and only with a depth pass (`lab_depth`). The readback
    /// checks compare colour-only pipelines, and the partial check would compare two full redraws.
    /// The opaque check packs its own frames, so any layout will do.
    fn lab_can_draw(self, user: LabUser, lab_depth: bool) -> bool {
        match (self, user) {
            (_, LabUser::Opaque) | (FrameLayout::Plain | FrameLayout::Runs, _) => true,
            (FrameLayout::Depth, user) => lab_depth && user == LabUser::Replay,
        }
    }
}

/// What the lab's passes are used for.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LabUser {
    Replay,
    /// `identity=coordinates`, `self` or `clamp`.
    Readback,
    /// `identity=partial`.
    Partial,
    /// `identity=opaque`.
    Opaque,
}

/// Whether `user` runs for a frame. The lab only looks at the app's own frames.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(super) fn lab_passes_run(
    user: LabUser,
    app_frame: bool,
    layout: FrameLayout,
    lab_depth: bool,
) -> bool {
    app_frame && layout.lab_can_draw(user, lab_depth)
}

/// The result of [`lab_users_run`].
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LabUsers {
    pub(crate) replay: bool,
    pub(crate) readback: bool,
    pub(crate) partial: bool,
    pub(crate) opaque: bool,
}

/// Which users run for a frame.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn lab_users_run(app_frame: bool, layout: FrameLayout, lab_depth: bool) -> LabUsers {
    LabUsers {
        replay: lab_passes_run(LabUser::Replay, app_frame, layout, lab_depth),
        readback: lab_passes_run(LabUser::Readback, app_frame, layout, lab_depth),
        partial: lab_passes_run(LabUser::Partial, app_frame, layout, lab_depth),
        opaque: lab_passes_run(LabUser::Opaque, app_frame, layout, lab_depth),
    }
}

/// What the lab was made with.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LabFeatures {
    /// A readback check (`coordinates`, `self` or `clamp`) is on.
    pub(crate) readback: bool,
    /// The partial check is on.
    pub(crate) partial: bool,
    /// Replay is on.
    pub(crate) replay: bool,
    /// The lab has a depth pass.
    pub(crate) depth: bool,
}

/// A frame that some user skipped.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct SkippedFrame {
    /// The frame is the app's own.
    pub(crate) app_frame: bool,
    pub(crate) layout: FrameLayout,
    pub(crate) lab: LabFeatures,
    /// `IdentityUnavailable` was already counted.
    pub(crate) noted: bool,
    /// `ReplayUnavailable` was already counted.
    pub(crate) replay_noted: bool,
}

/// Whether `user` skips an app frame because of its layout.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(super) fn skipped_for_layout(frame: SkippedFrame, user: LabUser) -> bool {
    frame.app_frame && !frame.layout.lab_can_draw(user, frame.lab.depth)
}

/// Whether to count `IdentityUnavailable`: once, when a check that is on cannot read the frame's
/// layout. Otherwise a check that never runs would look like one that passes.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn skip_counts_warning(frame: SkippedFrame) -> bool {
    let refused = (frame.lab.readback && skipped_for_layout(frame, LabUser::Readback))
        || (frame.lab.partial && skipped_for_layout(frame, LabUser::Partial));
    refused && !frame.noted
}

/// Whether to count `ReplayUnavailable`: once, when replay is on but cannot draw the frame's
/// layout.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn replay_skip_counts_warning(frame: SkippedFrame) -> bool {
    frame.lab.replay && skipped_for_layout(frame, LabUser::Replay) && !frame.replay_noted
}
