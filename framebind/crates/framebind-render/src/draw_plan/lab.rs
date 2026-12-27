//! Which frames the lab's passes run for, as plain values: each user of them ([`LabUser`]) by the
//! layout it can draw, and the warnings of a frame they skip.

use super::FrameLayout;

#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
impl FrameLayout {
    /// Whether the lab's `user` can draw a frame of this layout when the lab has (`lab_depth`) or
    /// lacks a depth pass. A plain or runs frame is drawn by the colour-only pass, as the backend
    /// draws it, through [`plan_draws`](super::plan_draws) and the frame's runs. A depth frame needs the lab's depth
    /// pass; the readback checks, which compare two colour-only pipeline sets that have no depth
    /// variants, never draw one; and the partial check never does either, because a depth frame
    /// takes the whole surface ([`FrameLayout::pass_plan`]), so the frame the backend drew is
    /// already a full redraw and comparing it with one would always pass. Only replay draws a
    /// depth frame. The opaque check packs its own frames, so the layout of the backend's own
    /// frame is none of its concern: it runs on any layout, and a lab without a depth pass leaves
    /// it only the comparison in runs.
    fn lab_can_draw(self, user: LabUser, lab_depth: bool) -> bool {
        match (self, user) {
            (_, LabUser::Opaque) | (FrameLayout::Plain | FrameLayout::Runs, _) => true,
            (FrameLayout::Depth, user) => lab_depth && user == LabUser::Replay,
        }
    }
}

/// The lab's users of its passes.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LabUser {
    /// Replay mode.
    Replay,
    /// The readback checks `identity=coordinates|self|clamp`.
    Readback,
    /// `identity=partial`.
    Partial,
    /// `identity=opaque`.
    Opaque,
}

/// Whether the lab's passes run for a frame, for `user`: only the app's own frame, and only a
/// layout `user` can draw ([`FrameLayout::lab_can_draw`]). The partial check is never armed for a
/// depth frame.
///
/// This is the one place that decides. The lab is made after the depth mode is chosen, so a lab
/// in depth mode always has its depth pass and `lab_depth` is true for every depth frame; the
/// refusal of a depth frame by replay without a lab depth pass is a defensive fallback that keeps
/// a depth frame from being drawn with a pass that has no depth attachment. The checks' refusal of
/// a depth frame is live.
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

/// Which of the lab's users run for a frame ([`lab_users_run`]).
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LabUsers {
    /// Replay mode draws the frame.
    pub(crate) replay: bool,
    /// The readback checks draw the frame.
    pub(crate) readback: bool,
    /// The partial check records the frame.
    pub(crate) partial: bool,
    /// The opaque check packs and draws the scene its own ways.
    pub(crate) opaque: bool,
}

/// The lab's users that run for a frame, each by its own gate ([`lab_passes_run`]).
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

/// What the lab is made of, as the skip warnings read it.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LabFeatures {
    /// A readback check (`coordinates`, `self` or `clamp`) is live.
    pub(crate) readback: bool,
    /// The partial check is live.
    pub(crate) partial: bool,
    /// The lab draws replay passes.
    pub(crate) replay: bool,
    /// The lab has a depth pass.
    pub(crate) depth: bool,
}

/// What the lab knows when a frame is skipped.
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
    /// `IdentityUnavailable` was counted already.
    pub(crate) noted: bool,
    /// `ReplayUnavailable` was counted already.
    pub(crate) replay_noted: bool,
}

/// Whether an app frame is skipped by `user` of the lab's passes for its layout.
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

/// Whether a frame the lab's passes skip counts `IdentityUnavailable`: the first app frame that a
/// live check cannot read for its layout, once. Neither a readback check nor the partial check
/// reads a depth frame, which is the live case on a device with depth under the opaque path's
/// default: the check is skipped and counted, never silently trivial. A lab that only replays has
/// no check to refuse, and counts [`replay_skip_counts_warning`] instead.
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

/// Whether a frame the lab's passes skip counts `ReplayUnavailable`: the first app frame that is
/// skipped for its layout while the lab replays, once. It is the defensive fallback of
/// [`lab_passes_run`] for a lab with no depth pass, counted so that a skipped replay is never
/// silent.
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
