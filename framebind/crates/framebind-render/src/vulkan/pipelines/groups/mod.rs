//! Which pipelines belong to which render pass, with what blending and depth state, and when
//! each exists. A pure description: the pipelines are made from it, and the tests read it.
//!
//! | Group | Pass | Blend | Depth | Made |
//! | --- | --- | --- | --- | --- |
//! | `Today`, `Position`, `Clamped` | colour only | over | none | by their own stages |
//! | `OpaqueRuns` | colour only | off | none | the opaque path is on |
//! | `OpaqueDepth` | colour plus depth | off | LESS, write | the path and depth mode |
//! | `PassB` | colour plus depth | over | LESS, no write | the path and depth mode |
//!
//! "Over" is premultiplied over. The colour-only pass is today's, with today's framebuffers.
//! The overflow frame in depth mode draws in it too, so `OpaqueRuns` exists whenever the path is
//! on. The colour-plus-depth pass has its own framebuffers and a depth attachment; a pipeline
//! with depth state is compatible only with it, so no group with depth state exists without
//! depth mode.
//!
//! The `PassB` row is the state of pass B's six pipelines (`pass_b/mod.rs`). They are not the
//! clamped set made again: no shader but `opaque.wgsl` writes a depth (`to_clip` gives `z =
//! 0`), so the clamped set made from this row would draw every pass B fragment at depth 0,
//! which passes LESS against any interior. Pass B draws with depth-writing variants of six
//! shaders (quad, shadow, grey glyph, colour glyph, the clamped line and the clip-tested line),
//! whose vertex stages write the depth of their paint-order number.
//!
//! The overflow frame (a frame whose numbers do not fit) draws in the colour-only pass with
//! `opaque_runs`, so the depth groups are made only when that pipeline exists
//! ([`depth_groups_wanted`]).

use ash::vk;

use super::premultiplied_over;
use crate::pipelines::RenderPassUse;

/// A set of pipelines that share a pass, blending and depth state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) enum PipelineGroup {
    /// The five pipelines of the interpolated set.
    Today,
    /// The position set (stage 0b).
    Position,
    /// The clamped set (stage 1), in today's pass.
    Clamped,
    /// The flat opaque pipeline in the colour-only pass: runs mode, the overflow frame and
    /// `depth=0` draw interiors with it.
    OpaqueRuns,
    /// The flat opaque pipeline in the colour-plus-depth pass: pass A, interiors front to back
    /// with the depth test and write.
    OpaqueDepth,
    /// Pass B's six pipelines in the colour-plus-depth pass: everything but interiors, in paint
    /// order, testing depth and not writing it. They are the depth-writing variants of the quad,
    /// shadow, grey glyph, colour glyph, clamped line and clip-tested line shaders, not the
    /// clamped set, whose vertex stages write depth 0 (see the module doc).
    PassB,
}

/// A depth test: `compare` decides, and `write` stores the fragment's depth on a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) struct DepthState {
    pub(super) compare: vk::CompareOp,
    pub(super) write: bool,
}

/// The state that differs between the groups: whether the colour attachment blends, and the
/// depth test, if the pass has depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) struct FixedState {
    pub(super) blend: bool,
    pub(super) depth: Option<DepthState>,
}

/// When a group's pipelines exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Made {
    /// Decided by the earlier stages' own rules (`vulkan/choices/mod.rs`), not by the opaque path.
    Existing,
    /// When the opaque path is on.
    OpaquePath,
    /// When the opaque path is on and the device uses depth mode.
    OpaquePathInDepthMode,
}

impl Made {
    /// Whether a group made at `self` exists with the path and the mode as given. `Existing`
    /// holds here because the opaque path does not decide it.
    pub(super) fn holds(self, opaque_path: bool, depth_mode: bool) -> bool {
        match self {
            Made::Existing => true,
            Made::OpaquePath => opaque_path,
            Made::OpaquePathInDepthMode => opaque_path && depth_mode,
        }
    }
}

/// One row of the table in the module doc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GroupPlan {
    pub(super) group: PipelineGroup,
    /// The name in logs and docs.
    pub(super) name: &'static str,
    pub(super) pass: RenderPassUse,
    pub(super) state: FixedState,
    pub(super) made: Made,
}

/// Pipelines of a group that blend premultiplied over and test no depth.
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

/// Every group, in the order of [`PipelineGroup`].
pub(super) const GROUP_PLANS: [GroupPlan; 6] = [
    blended_colour_only(PipelineGroup::Today, "today", Made::Existing),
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

/// The row of `group`.
pub(super) fn group_plan(group: PipelineGroup) -> GroupPlan {
    GROUP_PLANS[group as usize]
}

/// The state of `group`'s pipelines, for one another module makes to draw as they do.
#[cfg(any(test, feature = "glass"))]
pub(in crate::vulkan) fn state_of(group: PipelineGroup) -> FixedState {
    group_plan(group).state
}

/// Which opaque groups the backend makes: what [`GroupPlan::made`] says for the path and the mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::vulkan) struct OpaqueMake {
    /// `OpaqueRuns`.
    pub(in crate::vulkan) runs: bool,
    /// `OpaqueDepth` and `PassB`, which are made together.
    pub(in crate::vulkan) depth: bool,
}

/// The opaque groups made with the opaque path `opaque_path` and depth mode `depth_mode`.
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

/// Whether the depth groups are made: `make` asks for them and `opaque_runs` exists. The overflow
/// frame draws in the colour-only pass with `opaque_runs`, so a depth mode without it would have
/// no pipeline for that frame.
pub(in crate::vulkan) fn depth_groups_wanted(make: OpaqueMake, runs_exist: bool) -> bool {
    make.depth && runs_exist
}

/// The colour attachment's blend state for a group: premultiplied over, or off with every
/// channel written (an interior replaces its pixels).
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

/// The depth and stencil state of a pipeline with `depth` state: the depth test on with its
/// comparison and write, no bounds test, no stencil.
fn depth_stencil_info(depth: DepthState) -> vk::PipelineDepthStencilStateCreateInfo<'static> {
    vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(depth.write)
        .depth_compare_op(depth.compare)
}

/// The blend and depth-stencil state `state` gives a pipeline: what `create_pipeline` puts in
/// its create info.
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
