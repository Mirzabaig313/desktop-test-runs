//! Which pipelines belong to which render pass, with their blending and depth state.
//!
//! | Group | Pass | Blend | Depth | Made |
//! | --- | --- | --- | --- | --- |
//! | `Interpolated`, `Position`, `Clamped` | colour only | over | none | by their own stages |
//! | `OpaqueRuns` | colour only | off | none | the opaque path is on |
//! | `OpaqueDepth` | colour plus depth | off | LESS, write | the path and depth mode |
//! | `PassB` | colour plus depth | over | LESS, no write | the path and depth mode |
//!
//! Pass B cannot use the shaders of the clamped set. They write depth 0, which passes the test
//! against every interior.

use ash::vk;

use super::premultiplied_over;
use crate::pipelines::RenderPassUse;

/// Pipelines that share a pass, blending and depth state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) enum PipelineGroup {
    /// [`PipelineSet::Interpolated`](crate::pipelines::PipelineSet::Interpolated).
    Interpolated,
    /// [`PipelineSet::Position`](crate::pipelines::PipelineSet::Position).
    Position,
    /// [`PipelineSet::Clamped`](crate::pipelines::PipelineSet::Clamped).
    Clamped,
    /// The flat pipeline for opaque interiors in the colour-only pass.
    OpaqueRuns,
    /// The flat pipeline for opaque interiors in the depth pass (pass A).
    OpaqueDepth,
    /// Everything but the interiors in the depth pass.
    PassB,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) struct DepthState {
    pub(super) compare: vk::CompareOp,
    pub(super) write: bool,
}

/// The state in which the groups differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) struct FixedState {
    pub(super) blend: bool,
    pub(super) depth: Option<DepthState>,
}

/// When the pipelines of a group exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Made {
    /// Decided by their own stages (`vulkan/choices/mod.rs`).
    Existing,
    /// With the opaque path.
    OpaquePath,
    /// With the opaque path in depth mode.
    OpaquePathInDepthMode,
}

impl Made {
    /// `Existing` always holds, since the opaque path does not decide it.
    pub(super) fn holds(self, opaque_path: bool, depth_mode: bool) -> bool {
        match self {
            Made::Existing => true,
            Made::OpaquePath => opaque_path,
            Made::OpaquePathInDepthMode => opaque_path && depth_mode,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GroupPlan {
    pub(super) group: PipelineGroup,
    /// For assertion messages.
    pub(super) name: &'static str,
    pub(super) pass: RenderPassUse,
    pub(super) state: FixedState,
    pub(super) made: Made,
}

const fn blended_colour_only(group: PipelineGroup, name: &'static str, made: Made) -> GroupPlan {
    GroupPlan {
        group,
        name,
        pass: RenderPassUse::ColourOnly,
        state: FixedState {
            blend: true,
            depth: None,
        },
        made,
    }
}

/// In the order of [`PipelineGroup`].
pub(super) const GROUP_PLANS: [GroupPlan; 6] = [
    blended_colour_only(PipelineGroup::Interpolated, "today", Made::Existing),
    blended_colour_only(PipelineGroup::Position, "position", Made::Existing),
    blended_colour_only(PipelineGroup::Clamped, "clamped", Made::Existing),
    GroupPlan {
        group: PipelineGroup::OpaqueRuns,
        name: "opaque_runs",
        pass: RenderPassUse::ColourOnly,
        state: FixedState {
            blend: false,
            depth: None,
        },
        made: Made::OpaquePath,
    },
    GroupPlan {
        group: PipelineGroup::OpaqueDepth,
        name: "opaque_depth",
        pass: RenderPassUse::ColourDepth,
        state: FixedState {
            blend: false,
            depth: Some(DepthState {
                compare: vk::CompareOp::LESS,
                write: true,
            }),
        },
        made: Made::OpaquePathInDepthMode,
    },
    GroupPlan {
        group: PipelineGroup::PassB,
        name: "pass_b",
        pass: RenderPassUse::ColourDepth,
        state: FixedState {
            blend: true,
            depth: Some(DepthState {
                compare: vk::CompareOp::LESS,
                write: false,
            }),
        },
        made: Made::OpaquePathInDepthMode,
    },
];

pub(super) fn group_plan(group: PipelineGroup) -> GroupPlan {
    GROUP_PLANS[group as usize]
}

/// The state of `group`, for the glass pass's own pipelines.
#[cfg(any(test, feature = "glass"))]
pub(in crate::vulkan) fn state_of(group: PipelineGroup) -> FixedState {
    group_plan(group).state
}

/// Which of the opaque path's groups to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) struct OpaqueMake {
    /// [`PipelineGroup::OpaqueRuns`].
    pub(in crate::vulkan) runs: bool,
    /// [`PipelineGroup::OpaqueDepth`] and [`PipelineGroup::PassB`].
    pub(in crate::vulkan) depth: bool,
}

pub(in crate::vulkan) fn opaque_make(opaque_path: bool, depth_mode: bool) -> OpaqueMake {
    let holds = |group| group_plan(group).made.holds(opaque_path, depth_mode);
    debug_assert_eq!(
        holds(PipelineGroup::OpaqueDepth),
        holds(PipelineGroup::PassB),
        "the two depth groups are made together"
    );
    OpaqueMake {
        runs: holds(PipelineGroup::OpaqueRuns),
        depth: holds(PipelineGroup::OpaqueDepth),
    }
}

/// Whether to make the depth groups. A frame with too many instances for depth draws in the
/// colour-only pass, so they are of no use without its flat pipeline.
pub(in crate::vulkan) fn depth_groups_wanted(make: OpaqueMake, runs_exist: bool) -> bool {
    make.depth && runs_exist
}

/// Premultiplied over, or a plain write of every channel.
fn blend_attachments(blend: bool) -> [vk::PipelineColorBlendAttachmentState; 1] {
    if blend {
        return premultiplied_over();
    }
    [vk::PipelineColorBlendAttachmentState {
        blend_enable: vk::FALSE,
        color_write_mask: vk::ColorComponentFlags::RGBA,
        ..vk::PipelineColorBlendAttachmentState::default()
    }]
}

fn depth_stencil_info(depth: DepthState) -> vk::PipelineDepthStencilStateCreateInfo<'static> {
    vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(depth.write)
        .depth_compare_op(depth.compare)
}

/// The parts of a pipeline's create info that `state` decides.
pub(super) fn fixed_state_parts(
    state: FixedState,
) -> (
    [vk::PipelineColorBlendAttachmentState; 1],
    Option<vk::PipelineDepthStencilStateCreateInfo<'static>>,
) {
    (
        blend_attachments(state.blend),
        state.depth.map(depth_stencil_info),
    )
}

#[cfg(test)]
mod tests;
