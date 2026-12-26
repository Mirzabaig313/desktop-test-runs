//! How a frame is drawn, as plain values: which layout the packer gave the ring, and the steps
//! that bind, push and draw it, in order. [`plan_draws`] makes the steps without a device, so the
//! order of pass A and pass B, the runs, the glyph numbers and the overflow frame are tested
//! without one; `frame.rs` carries each step out with the matching Vulkan call.
//!
//! **Three layouts.** The recorder branches on [`Packed::split`] first
//! ([`FrameLayout::of`]):
//!
//! - not split (the opaque path is off, or the full-ring rule packed the frame unsplit, the
//!   overflow frame): [`FrameLayout::Plain`], drawn in the colour-only pass, batch by batch, as
//!   every frame was drawn before the opaque path;
//! - split and sequenced: [`FrameLayout::Depth`], one render pass with a depth attachment. Pass A
//!   draws the whole opaque array in one instanced draw, nearest first, with depth test and
//!   write; pass B draws every batch in the scene's order with the depth-testing variants of the
//!   pipelines, which never write depth, so a blended primitive under a later interior fails the
//!   test and is never shaded;
//! - split and not sequenced (the device has no depth, or the frame's numbers pass
//!   `MAX_DEPTH_SEQUENCE`): [`FrameLayout::Runs`], the colour-only pass again. Each run draws its
//!   interiors, then its pieces, which is painter's order because the packer ended the run where
//!   a new interior would overlap a piece.
//!
//! **The lab.** Replay draws a plain or runs frame in the lab's colour-only pass and a depth
//! frame in the lab's depth pass, which exists only in depth mode; the partial check and the
//! readback checks draw plain and runs frames only (a depth frame takes the whole surface, so
//! the partial check would compare a full redraw with a full redraw). The opaque check packs
//! three frames of its own, so it runs on any app frame ([`lab_users_run`], [`LabUser`]).
//!
//! **A split frame's quad batch.** In a split frame `batch.range` indexes the scene's quads, not
//! the quad array, which holds from none to four pieces for each. The plan maps through
//! [`Run::source`] and [`Run::pieces`]: a quad batch draws the runs that begin among its quads,
//! and a run that reaches into the next quad batch (nothing of another kind lies between them)
//! draws once, at the first.
//!
//! **Glass.** How a frame's glass surfaces are drawn is an input ([`GlassForm`]), which a backend
//! chooses for each frame. A surface is drawn as glass, from the ring's placed array with the glass
//! pipeline, reading its glass layer's backdrop target; or as its fallback quad, from the glass array
//! with the quad pipeline of the frame's pass. A glass batch is split where the one turns to the
//! other and where the layer changes, since each layer has a target to bind. The packer never cuts a
//! fallback quad: in a split frame it draws whole, as a quad with no interior does, with depth under
//! its own number, and in runs after a run that the glass batch ended. Glass is never opaque: it has no
//! interior, so nothing under it is hidden by it. In the depth pass it draws with a pipeline of its own,
//! under its number too: its instance feeds the 16 attributes every device takes, so the number is no
//! attribute, and each run of surfaces pushes the number its slot 0 would have ([`Step::GlassBase`]).
//!
//! **Glyph numbers.** A grey glyph instance has no room for its paint-order number, so each glyph
//! batch pushes its own (`sequence_base`) in pass B. The numbers come from the same
//! [`Sequencer`] the packer numbered the instances with, advanced by every batch of the frame,
//! first, before the batch can be skipped for a missing atlas or an empty range: a skipped batch
//! still used its numbers, and every later batch's depends on them.

use std::ops::Range;

use crate::backend::Atlas;
use crate::backend::{SlotSet, TextureSlot};
use crate::clip::PixelRect;
use crate::damage::Damage;
use crate::frame::{AtlasUse, PassPlan};
use crate::geometry::Size;
use crate::lines::{LineRoute, LineRoutes};
use crate::pack::opaque::{FrameOrdering, Run, Sequencer};
use crate::pack::{
    ARRAYS, OPAQUE_ARRAY, PLACED_GLASS_ARRAY, Packed, Ring, SplitFrame, Tracking, pack_instances,
    pack_split, pack_with,
};
use crate::pipelines::{PipelineSet, RenderPassUse};
use crate::scene::{Batch, Kind, Scene, kind_index};
use crate::scene::{Clipped, Picture};

#[cfg(any(test, feature = "glass"))]
pub(crate) mod glass;
#[cfg(not(any(test, feature = "glass")))]
mod no_glass;

#[cfg(any(test, feature = "glass"))]
pub(crate) use self::glass::GlassPlan;
#[cfg(not(any(test, feature = "glass")))]
pub(crate) use self::no_glass::GlassPlan;

/// How a frame's glass surfaces are drawn: an input of the packer, the damage walk, the draw plan and
/// the cost model, which a backend chooses for each frame.
#[derive(Clone, Copy)]
pub(crate) enum GlassForm<'a> {
    /// Each as its fallback quad: a backend that does not run the glass pass.
    Fallback,
    /// As glass each surface that the frame's glass plan gives a backdrop, and every other one as its
    /// fallback quad.
    #[cfg_attr(
        not(any(test, feature = "glass")),
        expect(dead_code, reason = "a build with no glass pass has no plan to give")
    )]
    Pass(&'a GlassPlan),
}

/// Surfaces of one glass batch that one draw draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GlassRun {
    /// The first one's index in the scene's glass list; the others follow it.
    pub(crate) first: u32,
    /// The glass layer whose target they read; `None` when they are fallback quads.
    pub(crate) layer: Option<u8>,
    /// Their slots: in the placed array, or in the glass array for fallback quads.
    pub(crate) slots: Range<u32>,
}

impl<'a> GlassForm<'a> {
    /// How many slots the placed array has.
    pub(crate) fn placed_count(self) -> u32 {
        match self {
            GlassForm::Fallback => 0,
            GlassForm::Pass(plan) => plan.placed_count(),
        }
    }

    /// The placed array's instances of `scene`, in order.
    pub(crate) fn placed_instances(
        self,
        scene: &'a Scene,
    ) -> impl Iterator<Item = crate::instances::GlassInstance> + 'a {
        let plan = match self {
            GlassForm::Fallback => None,
            GlassForm::Pass(plan) => Some(plan),
        };
        plan.into_iter()
            .flat_map(move |plan| plan.placed_instances(scene))
    }

    /// The scene's quads that the frame's backdrops draw, from the first one to the last; empty when it
    /// draws none.
    pub(crate) fn backdrop_quads(self) -> Range<u32> {
        match self {
            GlassForm::Fallback => 0..0,
            GlassForm::Pass(plan) => plan.backdrop_quads(),
        }
    }

    /// Glass surface `glass`'s slot in the placed array and its glass layer; `None` when it is drawn
    /// as its fallback quad.
    pub(crate) fn placed(self, glass: usize) -> Option<(u32, u8)> {
        match self {
            GlassForm::Fallback => None,
            GlassForm::Pass(plan) => plan.placed(glass),
        }
    }

    /// The reach of the surface in slot `slot` of the placed array.
    pub(crate) fn placed_reach(self, slot: u32) -> PixelRect {
        match self {
            GlassForm::Fallback => PixelRect::EMPTY,
            GlassForm::Pass(plan) => plan.placed_reach(slot),
        }
    }

    /// `damage`, a frame's own, with the pixels of each surface drawn as glass whose reach it meets.
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, the one that redraws a part of a frame, is not built"
        )
    )]
    pub(crate) fn grow_damage(self, damage: Damage) -> Damage {
        match self {
            GlassForm::Fallback => damage,
            GlassForm::Pass(plan) => plan.grow_damage(damage),
        }
    }

    /// The surfaces drawn as glass from the last frame's blur.
    pub(crate) fn reused_surfaces(self) -> usize {
        match self {
            GlassForm::Fallback => 0,
            GlassForm::Pass(plan) => plan.reused_surfaces(),
        }
    }

    /// The draws of the glass batch `batch` (a range of the scene's glass list), in order, with the
    /// first `kept` slots of the placed array in the ring. A surface whose slot the ring dropped is
    /// drawn as its fallback.
    pub(crate) fn runs(
        self,
        batch: Range<u32>,
        kept: u32,
    ) -> impl Iterator<Item = GlassRun> + use<'a> {
        let drawn_from = move |glass: u32| {
            let placed = self.placed(glass as usize).filter(|&(slot, _)| slot < kept);
            placed.map_or((glass, None), |(slot, layer)| (slot, Some(layer)))
        };
        let mut next = batch.start;
        std::iter::from_fn(move || {
            if next >= batch.end {
                return None;
            }
            let (slot, layer) = drawn_from(next);
            let mut run = GlassRun {
                first: next,
                layer,
                slots: slot..slot + 1,
            };
            next += 1;
            while next < batch.end && drawn_from(next) == (run.slots.end, layer) {
                run.slots.end += 1;
                next += 1;
            }
            Some(run)
        })
    }
}

/// The byte offset of `sequence_base` in the push constant block of `common.wgsl`: after the
/// viewport and the atlas size, 2 `f32` each.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const SEQUENCE_BASE_OFFSET: u32 = 16;

/// How the packer laid out a frame's instances in the ring, which decides how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameLayout {
    /// Each scene instance is one ring instance and the opaque array is empty.
    Plain,
    /// Split, with no numbers: interiors and pieces drawn run by run in the colour-only pass.
    Runs,
    /// Split and numbered: pass A and pass B in the depth pass.
    Depth,
}

#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
impl FrameLayout {
    /// The layout of a packed frame. `split` decides first: a frame that is not split is plain
    /// whatever else the packer says, which keeps the overflow frame (`split_skipped`) in the
    /// colour-only pass.
    pub(crate) fn of(packed: &Packed) -> Self {
        match (packed.split, packed.sequenced) {
            (false, _) => FrameLayout::Plain,
            (true, true) => FrameLayout::Depth,
            (true, false) => FrameLayout::Runs,
        }
    }

    /// The render pass the layout is drawn in.
    pub(crate) fn pass(self) -> RenderPassUse {
        match self {
            FrameLayout::Depth => RenderPassUse::ColourDepth,
            FrameLayout::Plain | FrameLayout::Runs => RenderPassUse::ColourOnly,
        }
    }

    /// What a frame of this layout redraws, given what its image's damage asks for. A depth frame
    /// takes the whole surface: the region pass loads the image and has no depth attachment, so
    /// it cannot draw the depth pipelines, and a pass of its own would have to clear depth over
    /// the render area and keep pass A's order inside it. The frame's damage hashes are those of
    /// the unsplit frame (the packer hashes the scene's instances, not the pieces), so the history
    /// stays sound only if a split frame's pixels equal the unsplit frame's: the device readback
    /// checks that.
    pub(crate) fn pass_plan(self, plan: PassPlan) -> PassPlan {
        match self {
            FrameLayout::Depth => PassPlan::Clear,
            FrameLayout::Plain | FrameLayout::Runs => plan,
        }
    }

    /// Whether the lab's `user` can draw a frame of this layout when the lab has (`lab_depth`) or
    /// lacks a depth pass. A plain or runs frame is drawn by the colour-only pass, as the backend
    /// draws it, through [`plan_draws`] and the frame's runs. A depth frame needs the lab's depth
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
enum LabUser {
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
fn lab_passes_run(user: LabUser, app_frame: bool, layout: FrameLayout, lab_depth: bool) -> bool {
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

/// Whether the opaque path is started on this device: the config's numbering is on
/// (`sequence_numbers`, which the path's start sets and a failed flat pipeline clears), the flat
/// pipeline exists, and stage 1's clamped set draws (a strip is a quad drawn by its clamped
/// shader). It is what lets a frame be cut (`VulkanBackend::split_surface`) and what the opaque
/// check needs before it can compare stage 2's own packings.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn opaque_path_ready(
    sequence_numbers: bool,
    has_opaque_runs: bool,
    pipeline_set: PipelineSet,
) -> bool {
    sequence_numbers && has_opaque_runs && pipeline_set == PipelineSet::Clamped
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
fn skipped_for_layout(frame: SkippedFrame, user: LabUser) -> bool {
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

/// How the frame about to be packed is to be packed.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Packing {
    /// As before the opaque path: one ring instance for each scene instance, no numbers.
    Plain,
    /// Cut into interiors and pieces, in the given ordering.
    Split(FrameOrdering),
}

/// What the backend knows when it picks the packing.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct PackingAsk {
    /// The config asked for paint-order numbers.
    pub(crate) sequence_numbers: bool,
    /// The frame may be cut: the opaque path is on, this is the app's own frame, and the pipelines
    /// and the swapchain the cut needs exist.
    pub(crate) split: bool,
    /// A split frame is drawn with depth on this device.
    pub(crate) depth: bool,
}

/// The packing for a frame. Numbers are wanted only for a split frame drawn with depth: a split
/// frame drawn in runs has no use for them, and a frame that is not split (the retention check's
/// marker, held and copy frames, or the path not in use) draws plain, which reads none. `numbers_fit`
/// says whether the frame's numbers are within the depth convention (and counts the frame's
/// warning when they are not), so it runs at most once, and only when numbers are wanted.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn choose_packing(ask: PackingAsk, numbers_fit: impl FnOnce() -> bool) -> Packing {
    if !ask.split {
        return Packing::Plain;
    }
    let fits = ask.sequence_numbers && ask.depth && numbers_fit();
    Packing::Split(if fits {
        FrameOrdering::Depth
    } else {
        FrameOrdering::Runs
    })
}

/// What [`pack_frame`] packs, and how.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) struct PackRequest<'a> {
    pub(crate) ring: &'a Ring,
    /// The frame in flight whose ring slice is written.
    pub(crate) frame: u32,
    pub(crate) scene: &'a Scene,
    /// How its glass surfaces are drawn.
    pub(crate) glass: GlassForm<'a>,
    pub(crate) packing: Packing,
    /// The surface a split frame is cut for.
    pub(crate) surface: Size,
}

/// Packs the frame the way `request.packing` says, with the damage `tracking` when there is one.
/// A split frame writes its runs into `runs`; every other packing leaves `runs` as it is, and the
/// plan reads it only for a split layout.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn pack_frame(
    request: PackRequest<'_>,
    tracking: Option<Tracking<'_>>,
    write: impl FnMut(u64, &[u8]),
    runs: &mut Vec<Run>,
) -> Packed {
    let PackRequest {
        ring,
        frame,
        scene,
        glass,
        packing,
        surface,
    } = request;
    match (packing, tracking) {
        (Packing::Split(ordering), tracking) => {
            let split = SplitFrame {
                scene,
                glass,
                surface,
                ordering,
            };
            pack_split(ring, frame, split, tracking, write, runs)
        }
        (Packing::Plain, Some(tracking)) => {
            pack_with(ring, frame, (scene, glass), Some(tracking), write)
        }
        (Packing::Plain, None) => pack_instances(ring, frame, scene, glass, write),
    }
}

/// A pipeline a step binds, named by what it draws and where, not by its handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PipelineRef {
    /// The pipeline of `kind` in the colour-only pass, from the set the frame draws with.
    Kind(PipelineSet, Kind),
    /// The pipeline of a line of `route` in the given pass.
    Line(LineRoute, RenderPassUse),
    /// The glass pipeline in the colour-only pass, reading the backdrop target of glass layer `layer`.
    Glass { layer: u8 },
    /// Pass B's depth-testing glass pipeline, reading the backdrop target of glass layer `layer`.
    GlassPassB { layer: u8 },
    /// Pass B's depth-testing pipeline of `kind` (not a line).
    PassB(Kind),
    /// The flat opaque pipeline of the pass: depth test and write in the depth pass (pass A), no
    /// depth in the colour-only pass (runs).
    Opaque(RenderPassUse),
}

/// The pipeline layout a bind uses: the plain one has no descriptor set, the glyph one has the
/// set of one atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BindLayout {
    Plain,
    Glyph,
}

/// What binding a pipeline carries besides the pipeline: which layout it was made with, whose
/// atlas size its push constants hold, and which atlas's descriptor set it binds. The glass pipeline
/// samples no atlas: the backend that draws it binds its layer's target and pushes that target's size
/// in their place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) layout: BindLayout,
    pub(crate) push: Atlas,
    pub(crate) set: Option<Atlas>,
}

impl PipelineRef {
    /// The layout, push constants and descriptor set of this pipeline's bind. They follow the
    /// scene kind the pipeline draws: a glyph kind samples its own atlas through the glyph
    /// layout; every other pipeline, the flat opaque ones included, samples nothing, uses the
    /// plain layout and pushes the viewport only (its atlas size is the grey one, unread). A
    /// picture samples its slot's texture through the glyph layout with no atlas set: each
    /// [`Step::Texture`] binds the slot's set and pushes the texture's size, so the grey atlas
    /// size the bind pushes is unread.
    pub(crate) fn binding(self) -> Binding {
        let kind = match self {
            PipelineRef::Kind(_, kind) | PipelineRef::PassB(kind) => Some(kind),
            PipelineRef::Line(..) => Some(Kind::Line),
            PipelineRef::Glass { .. } | PipelineRef::GlassPassB { .. } => Some(Kind::Glass),
            PipelineRef::Opaque(_) => None,
        };
        let sampled = match kind {
            Some(Kind::Glyph) => Some(Atlas::Grey),
            Some(Kind::ColorGlyph) => Some(Atlas::Color),
            Some(Kind::Shadow | Kind::Glass | Kind::Quad | Kind::Picture | Kind::Line) | None => {
                None
            }
        };
        let textured = sampled.is_some() || kind == Some(Kind::Picture);
        Binding {
            layout: if textured {
                BindLayout::Glyph
            } else {
                BindLayout::Plain
            },
            push: sampled.unwrap_or(Atlas::Grey),
            set: sampled,
        }
    }
}

/// One thing a frame's recording does with the ring, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Bind `pipeline` with its push constants and descriptor set, and ring array `array` as the
    /// instance buffer.
    Bind { pipeline: PipelineRef, array: usize },
    /// Push the paint-order number of the grey glyph batch about to be drawn.
    GlyphBase(u32),
    /// Push, for the bound pass B glass pipeline, what the slot of each surface of the next draw adds to
    /// for its paint-order number, wrapping: the number stamped into it at `PLACED_GLASS_SEQUENCE`.
    GlassBase(u32),
    /// Bind the texture of picture slot `slot` for the bound picture pipeline, and push its width
    /// and height as the atlas size, for the draws that follow until the next step of this kind.
    /// It comes after the bind and before each run of pictures of one slot.
    Texture(TextureSlot),
    /// Draw `count` instances of the bound array from instance `first`.
    Draw { first: u32, count: u32 },
}

/// What the packer made of the frame a draw walk draws: the ring offsets and counts of its
/// arrays, the layout it gave them, and its runs (empty unless the layout is split). The walk
/// reads no backend state for these, so a caller may draw a packing that is not the backend's
/// own frame. The walk does read the backend's `line_routes`, filled for the app frame's kept lines, which
/// every packing of the same scene shares.
#[cfg_attr(
    target_os = "ios",
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy)]
pub(crate) struct PackedFrame<'a> {
    /// Where each ring array starts and how many instances it holds.
    pub(crate) offsets: [(u64, u32); ARRAYS],
    /// How the packer laid out the ring.
    pub(crate) layout: FrameLayout,
    /// The frame's runs; empty unless the layout is split.
    pub(crate) runs: &'a [Run],
}

/// What a frame's steps are made from.
pub(crate) struct DrawPlan<'a> {
    /// How the packer laid out the ring.
    pub(crate) layout: FrameLayout,
    /// The pipeline set the colour-only kinds draw with.
    pub(crate) set: PipelineSet,
    /// The atlases a glyph batch may sample.
    pub(crate) atlases: AtlasUse,
    /// How the frame's glass surfaces are drawn, as the packer was told.
    pub(crate) glass: GlassForm<'a>,
    /// How many instances each ring array kept.
    pub(crate) counts: [u32; ARRAYS],
    /// The frame's runs; empty unless the layout is split.
    pub(crate) runs: &'a [Run],
    /// The routes of the frame's lines, when the clamped set routes them.
    pub(crate) routes: &'a LineRoutes,
    /// The slots of the frame's pictures, and which of them hold a texture.
    pub(crate) textures: PictureTextures<'a>,
}

/// Counted once for a frame in which a picture's slot holds no texture: nothing is drawn for that
/// picture, and its slot is one of [`PlannedFrame::missing_pictures`].
pub(crate) const WARN_PICTURE_MISSING: &str = "PictureMissing";

/// Where a frame's pictures take their texels from, as the draw plan reads it.
#[derive(Clone, Copy)]
pub(crate) struct PictureTextures<'a> {
    /// The scene's pictures in push order: a picture batch's range indexes them. A picture past
    /// the list draws nothing.
    pub(crate) pictures: &'a [Clipped<Picture>],
    /// The slots that hold a texture the backend can bind. A picture of any other slot draws
    /// nothing.
    pub(crate) held: SlotSet,
}

/// What [`plan_draws`] found besides the steps it gave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlannedFrame {
    /// The slots of the pictures that drew nothing because their slot holds no texture: the slots
    /// the frame marks failed. A slot at or past [`crate::backend::MAX_PICTURE_TEXTURES`] has no
    /// place in the set; [`Self::any_missing`] still counts it.
    pub(crate) missing_pictures: SlotSet,
    /// Whether any picture drew nothing for want of a texture, its slot in the set or not.
    pub(crate) any_missing: bool,
}

impl PlannedFrame {
    /// The frame's one warning for its missing pictures, however many pictures and slots it
    /// has; `None` when every picture found its texture.
    pub(crate) fn warning(self) -> Option<&'static str> {
        self.any_missing.then_some(WARN_PICTURE_MISSING)
    }
}

/// The runs of `range` (a picture batch's range of `pictures`) whose pictures share one slot, each
/// with that slot, in order. A picture past `pictures` ends the runs.
pub(crate) fn picture_runs(
    pictures: &[Clipped<Picture>],
    range: Range<u32>,
) -> impl Iterator<Item = (TextureSlot, Range<u32>)> + '_ {
    let end = range
        .end
        .min(u32::try_from(pictures.len()).unwrap_or(u32::MAX));
    let slot_of = move |i: u32| pictures[i as usize].item.texture;
    let mut next = range.start;
    std::iter::from_fn(move || {
        if next >= end {
            return None;
        }
        let (slot, first) = (slot_of(next), next);
        next += 1;
        while next < end && slot_of(next) == slot {
            next += 1;
        }
        Some((slot, first..next))
    })
}

/// Gives each step of the frame to `emit`, in order: pass A for a depth frame, then every batch
/// of `batches`. It allocates nothing. It returns the slots of the pictures it drew nothing for.
pub(crate) fn plan_draws(
    plan: &DrawPlan<'_>,
    batches: &[Batch],
    emit: &mut impl FnMut(Step),
) -> PlannedFrame {
    let sequencer = (plan.layout == FrameLayout::Depth).then(Sequencer::new);
    let mut walk = Walk {
        plan,
        emit,
        bound: None,
        sequencer,
        next_run: 0,
        missing: SlotSet::new(),
        any_missing: false,
    };
    walk.pass_a();
    for batch in batches {
        walk.batch(batch);
    }
    PlannedFrame {
        missing_pictures: walk.missing,
        any_missing: walk.any_missing,
    }
}

/// The state of one walk over a frame's batches.
struct Walk<'a, F> {
    plan: &'a DrawPlan<'a>,
    emit: &'a mut F,
    /// The pipeline and array bound last: a step binds only when they change.
    bound: Option<(PipelineRef, usize)>,
    /// The frame's numbers, for a depth frame.
    sequencer: Option<Sequencer>,
    /// The first run no quad batch has drawn.
    next_run: usize,
    /// The slots of the pictures drawn as nothing, for want of a texture.
    missing: SlotSet,
    /// Whether any picture was drawn as nothing, a slot past the set's bound included.
    any_missing: bool,
}

impl<F: FnMut(Step)> Walk<'_, F> {
    /// Pass A: every interior in one instanced draw, nearest first.
    fn pass_a(&mut self) {
        if self.plan.layout != FrameLayout::Depth {
            return;
        }
        let opaque = PipelineRef::Opaque(RenderPassUse::ColourDepth);
        self.draw_slots(opaque, OPAQUE_ARRAY, 0..self.plan.counts[OPAQUE_ARRAY]);
    }

    /// One batch of the scene, in draw order.
    fn batch(&mut self, batch: &Batch) {
        // First, before any return below: a skipped batch still used its numbers, and the
        // numbers of every later batch count from them.
        let base = self.sequencer.as_mut().map(|s| s.batch(batch));
        if !self.has_atlas(batch.kind) {
            return;
        }
        let split = self.plan.layout != FrameLayout::Plain;
        match batch.kind {
            Kind::Quad if split => self.quad_runs(batch),
            Kind::Line => self.lines(batch),
            Kind::Picture => self.pictures(batch),
            Kind::Glass => self.glass(batch, base),
            _ => self.instances(batch, base),
        }
    }

    /// Whether a batch of `kind` has an atlas to sample, or needs none.
    fn has_atlas(&self, kind: Kind) -> bool {
        match kind {
            Kind::Glyph => self.plan.atlases.grey,
            Kind::ColorGlyph => self.plan.atlases.color,
            // A picture's texture is its slot's, which each run checks for itself.
            Kind::Shadow | Kind::Glass | Kind::Quad | Kind::Picture | Kind::Line => true,
        }
    }

    /// The pipeline that draws the ring array of `kind`: pass B's in a depth frame, else the set's.
    /// Glass takes the quad's: its array holds its fallback quads.
    fn pipeline_of(&self, kind: Kind) -> PipelineRef {
        let kind = match kind {
            Kind::Glass => Kind::Quad,
            kind => kind,
        };
        match self.plan.layout {
            FrameLayout::Depth => PipelineRef::PassB(kind),
            FrameLayout::Plain | FrameLayout::Runs => PipelineRef::Kind(self.plan.set, kind),
        }
    }

    /// The part of `batch` the ring kept: instances past the ring's budget were dropped.
    fn kept(&self, batch: &Batch) -> Option<Range<u32>> {
        let count = self.plan.counts[kind_index(batch.kind)];
        let end = batch.range.end.min(count);
        (end > batch.range.start).then_some(batch.range.start..end)
    }

    /// A batch of shadows, glyphs or colour glyphs, or of quads in a plain frame: one draw. A grey glyph batch of a depth frame pushes its number first, whether or not its
    /// pipeline was already bound.
    fn instances(&mut self, batch: &Batch, base: Option<u32>) {
        let Some(range) = self.kept(batch) else {
            return;
        };
        let array = kind_index(batch.kind);
        self.bind(self.pipeline_of(batch.kind), array);
        if let (Kind::Glyph, Some(base)) = (batch.kind, base) {
            (self.emit)(Step::GlyphBase(base));
        }
        self.draw(range);
    }

    /// A batch of pictures: for each run of one slot, the slot's texture, then one draw. A run
    /// whose slot holds no texture draws nothing and its slot is marked missing.
    fn pictures(&mut self, batch: &Batch) {
        let Some(range) = self.kept(batch) else {
            return;
        };
        let textures = self.plan.textures;
        for (slot, run) in picture_runs(textures.pictures, range) {
            if !textures.held.contains(slot) {
                self.missing.insert(slot);
                self.any_missing = true;
                continue;
            }
            self.bind(self.pipeline_of(Kind::Picture), kind_index(Kind::Picture));
            (self.emit)(Step::Texture(slot));
            self.draw(run);
        }
    }

    /// A batch of glass: one draw for each run of surfaces drawn as glass from one layer's target, and
    /// one for each run of fallback quads. `base` is the number of the batch's first surface in a depth
    /// frame, in which each run of the first sort pushes its own.
    fn glass(&mut self, batch: &Batch, base: Option<u32>) {
        let kept = self.plan.counts[PLACED_GLASS_ARRAY];
        for run in self.plan.glass.runs(batch.range.clone(), kept) {
            match (run.layer, base) {
                (Some(layer), None) => {
                    self.draw_slots(PipelineRef::Glass { layer }, PLACED_GLASS_ARRAY, run.slots);
                }
                (Some(layer), Some(base)) => {
                    let number = base + (run.first - batch.range.start);
                    self.bind(PipelineRef::GlassPassB { layer }, PLACED_GLASS_ARRAY);
                    (self.emit)(Step::GlassBase(number.wrapping_sub(run.slots.start)));
                    // Every slot is one the ring kept: a surface of one it dropped is in no such run.
                    self.draw(run.slots);
                }
                (None, _) => {
                    let quads = self.pipeline_of(Kind::Glass);
                    self.draw_slots(quads, kind_index(Kind::Glass), run.slots);
                }
            }
        }
    }

    /// A batch of lines. Under the clamped set, and in the depth pass, each run of lines with one
    /// route is one draw with its route's pipeline; otherwise the batch is one draw.
    fn lines(&mut self, batch: &Batch) {
        let Some(range) = self.kept(batch) else {
            return;
        };
        let array = kind_index(Kind::Line);
        let layout = self.plan.layout;
        if layout != FrameLayout::Depth && self.plan.set != PipelineSet::Clamped {
            self.bind(self.pipeline_of(Kind::Line), array);
            self.draw(range);
            return;
        }
        let routes = self.plan.routes;
        for (route, run) in routes.runs(range) {
            self.bind(PipelineRef::Line(route, layout.pass()), array);
            self.draw(run);
        }
    }

    /// A quad batch of a split frame: the runs that begin among its quads.
    fn quad_runs(&mut self, batch: &Batch) {
        if batch.range.end <= batch.range.start {
            return;
        }
        let runs = self.plan.runs;
        while let Some(run) = runs.get(self.next_run) {
            if run.source.start >= batch.range.end {
                break;
            }
            self.next_run += 1;
            self.run(run);
        }
    }

    /// One run: its interiors, in paint order, when the frame is drawn in runs (a depth frame
    /// drew them all in pass A), then its pieces.
    fn run(&mut self, run: &Run) {
        if self.plan.layout == FrameLayout::Runs {
            let opaque = PipelineRef::Opaque(RenderPassUse::ColourOnly);
            self.draw_slots(opaque, OPAQUE_ARRAY, run.interiors.clone());
        }
        let quads = self.pipeline_of(Kind::Quad);
        self.draw_slots(quads, kind_index(Kind::Quad), run.pieces.clone());
    }

    /// `slots` of ring array `array` with `pipeline`, held to the instances the ring kept, as
    /// [`Self::kept`] holds a batch: a step never draws past `counts`, whatever the runs say.
    /// Nothing for no slot.
    fn draw_slots(&mut self, pipeline: PipelineRef, array: usize, slots: Range<u32>) {
        let end = slots.end.min(self.plan.counts[array]);
        if end <= slots.start {
            return;
        }
        self.bind(pipeline, array);
        self.draw(slots.start..end);
    }

    fn bind(&mut self, pipeline: PipelineRef, array: usize) {
        if self.bound != Some((pipeline, array)) {
            self.bound = Some((pipeline, array));
            (self.emit)(Step::Bind { pipeline, array });
        }
    }

    fn draw(&mut self, range: Range<u32>) {
        (self.emit)(Step::Draw {
            first: range.start,
            count: range.end - range.start,
        });
    }
}

#[cfg(test)]
mod tests;
