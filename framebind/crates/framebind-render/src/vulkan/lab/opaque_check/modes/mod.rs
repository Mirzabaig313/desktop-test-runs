//! What `identity=opaque` draws and compares, as plain values, and how it packs it. The device
//! half is in the parent module; nothing here touches Vulkan, so the plan and the rules that keep
//! a verdict honest are tested on the host.
//!
//! The check draws the same app frame up to three ways, each from a packing of its own:
//!
//! - [`Mode::StageOne`]: the scene packed unsplit, drawn with the clamped set in the colour-only
//!   pass, which is stage 1's image;
//! - [`Mode::Depth`]: packed split and sequenced, drawn as pass A then pass B in the lab's depth
//!   pass; only where the device has depth;
//! - [`Mode::Runs`]: packed split and not sequenced, drawn run by run in the colour-only pass.
//!
//! Each of the other two is compared with stage 1's image, byte for byte.
//!
//! **A packing is not a verdict.** [`choose_packing`] answers the ordering it can: asked for
//! depth on a frame past `MAX_DEPTH_SEQUENCE`, it gives runs, and a split frame that does not fit
//! its bytes comes back unsplit. A comparison made then would compare an image with another that
//! is not the mode named, and could pass without proving anything. So each packing is checked
//! against the layout its mode means ([`ModePlan::layout`]) and against dropped instances
//! ([`is_meant`]); a mode that fails is left out and counted ([`pack_modes`]), never drawn.
//!
//! **No second packer, no shared state.** The packings go through [`pack_frame`] with a forced
//! [`PackingAsk`] for each mode, never the frame's own choice, and never with the damage tracker:
//! the partial redraw history must not see a frame that is not the app's. The order of the frame
//! is read with the pure `frame_ordering`, never with the backend's counting `numbers_fit`, which
//! would count the app frame's `DepthSequenceFull` a second time. The runs of the two split
//! packings live in the check's own [`RunStore`], not in the backend's `runs`.

use std::ops::Range;

use crate::draw_plan::GlassForm;
use crate::draw_plan::{FrameLayout, PackRequest, PackingAsk, choose_packing, pack_frame};
use crate::geometry::Size;
use crate::pack::opaque::{FrameOrdering, Run, frame_ordering};
use crate::pack::{Packed, Ring, packed_end};
use crate::pipelines::{PipelineSet, RenderPassUse};
use crate::scene::Scene;
use crate::vulkan::lab::WARN_IDENTITY_UNAVAILABLE;
use crate::vulkan::lab::depth::LabPass;

/// One way the check draws the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Stage 1: the frame unsplit, the clamped set, the colour-only pass.
    StageOne,
    /// Stage 2 with depth: split and sequenced, pass A and pass B in the lab's depth pass.
    Depth,
    /// Stage 2 in runs: split, not sequenced, the colour-only pass.
    Runs,
}

/// How many modes the check draws at most: stage 1, depth and runs.
pub(super) const MAX_MODES: usize = 3;

/// What one mode asks of the packer and of the recorder.
#[derive(Clone, Copy, Debug)]
pub(super) struct ModePlan {
    /// The ask handed to [`choose_packing`], independent of the frame's own.
    pub(super) ask: PackingAsk,
    /// The layout [`FrameLayout::of`] must give the packing for it to be this mode's.
    pub(super) layout: FrameLayout,
    /// The pipeline set the colour-only kinds draw with.
    pub(super) set: PipelineSet,
}

impl ModePlan {
    /// The render pass the mode is drawn in: the layout's.
    pub(super) fn pass(&self) -> RenderPassUse {
        self.layout.pass()
    }
}

impl Mode {
    /// The mode's row of the plan.
    pub(super) fn plan(self) -> ModePlan {
        let ask = |split: bool, depth: bool| PackingAsk {
            sequence_numbers: split,
            split,
            depth,
        };
        let (ask, layout) = match self {
            Mode::StageOne => (ask(false, false), FrameLayout::Plain),
            Mode::Depth => (ask(true, true), FrameLayout::Depth),
            Mode::Runs => (ask(true, false), FrameLayout::Runs),
        };
        ModePlan {
            ask,
            layout,
            set: PipelineSet::Clamped,
        }
    }

    /// The ordering a comparison with stage 1 names in its line; `None` for stage 1 itself.
    pub(super) fn ordering(self) -> Option<FrameOrdering> {
        match self {
            Mode::StageOne => None,
            Mode::Depth => Some(FrameOrdering::Depth),
            Mode::Runs => Some(FrameOrdering::Runs),
        }
    }
}

/// The modes the check draws, in order: stage 1 first, and the depth mode only when the check
/// has the depth comparison ([`depth_comparison`]).
pub(super) fn wanted_modes(depth_comparison: bool) -> &'static [Mode] {
    if depth_comparison {
        &[Mode::StageOne, Mode::Depth, Mode::Runs]
    } else {
        &[Mode::StageOne, Mode::Runs]
    }
}

/// Whether the frame gets the depth comparison: the lab has a depth pass, and the backend draws
/// with depth now (its depth mode is on and its depth pipelines exist). Read for each frame: the
/// mode can fall back to runs after the lab is made.
pub(super) fn depth_comparison(lab_has_depth_pass: bool, backend_uses_depth: bool) -> bool {
    lab_has_depth_pass && backend_uses_depth
}

/// Whether `mode` is worth packing for a scene ordered as `ordering`: depth cannot order a frame
/// past `MAX_DEPTH_SEQUENCE`, so the packer would give it the runs packing. The verdict does not
/// depend on this ([`is_meant`] refuses that packing); skipping it saves the packing's work and
/// its bytes of the free room, which the runs packing then uses.
fn can_pack(mode: Mode, ordering: FrameOrdering) -> bool {
    mode != Mode::Depth || ordering == FrameOrdering::Depth
}

/// Whether `packed` is the packing `mode` means: the layout the mode names, and nothing dropped.
/// Anything else (a split frame that fell back to unsplit, a frame that lost instances) is
/// another image than the mode's, and gets no verdict.
pub(super) fn is_meant(mode: Mode, packed: &Packed) -> bool {
    FrameLayout::of(packed) == mode.plan().layout && !packed.dropped
}

/// The pass a mode draws into a target: the colour-only pass (`colour`) or the depth half's pass
/// (`depth`, which the target has only when it was made with one). Not the target's own choice:
/// a target with a depth half still draws stage 1 and runs in the colour-only pass. `None` when
/// the mode needs a depth pass and the target has none.
pub(super) fn pass_for(
    pass: RenderPassUse,
    colour: LabPass,
    depth: Option<LabPass>,
) -> Option<LabPass> {
    match pass {
        RenderPassUse::ColourOnly => Some(colour),
        RenderPassUse::ColourDepth => depth,
    }
}

/// The runs of the two split packings, kept with the lab and reused by each check frame, so the
/// backend's own `runs` (the app frame's) are never written or swapped.
#[derive(Default)]
pub(super) struct RunStore {
    depth: Vec<Run>,
    runs: Vec<Run>,
}

impl RunStore {
    /// Where `mode`'s packing writes its runs; a scratch `Vec` for stage 1, whose packing writes
    /// none.
    fn for_packing<'a>(&'a mut self, mode: Mode, scratch: &'a mut Vec<Run>) -> &'a mut Vec<Run> {
        match mode {
            Mode::StageOne => scratch,
            Mode::Depth => &mut self.depth,
            Mode::Runs => &mut self.runs,
        }
    }

    /// The runs `mode` was packed with; none for stage 1.
    pub(super) fn of(&self, mode: Mode) -> &[Run] {
        match mode {
            Mode::StageOne => &[],
            Mode::Depth => &self.depth,
            Mode::Runs => &self.runs,
        }
    }
}

/// What the packings are made from.
pub(super) struct ModesRequest<'a> {
    pub(super) scene: &'a Scene,
    /// The surface the split packings are cut for.
    pub(super) surface: Size,
    /// The free bytes of the instance ring the packings go in, one after the other; their start
    /// is on the instance alignment.
    pub(super) free: Range<u64>,
    /// Whether the depth comparison runs ([`depth_comparison`]).
    pub(super) depth_comparison: bool,
}

/// One packing the check draws: its mode, and where the packer put it, as offsets into the whole
/// ring.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    pub(super) mode: Mode,
    pub(super) packed: Packed,
}

/// The packings of one check frame that are the modes meant, in order, and where they end.
#[derive(Debug)]
pub(super) struct Packings {
    /// The packings that are meant, from the first slot on: stage 1, then depth, then runs.
    slots: [Option<Placed>; MAX_MODES],
    /// How many slots are filled.
    len: usize,
    /// The ring byte past the last packing: the bytes from the request's `free.start` to here may
    /// hold the frame's instances, so the caller wipes them.
    pub(super) end: u64,
    /// Some wanted mode was not packed as meant: it gets no verdict.
    pub(super) missing: bool,
}

impl Packings {
    fn new(start: u64) -> Self {
        Self {
            slots: [None; MAX_MODES],
            len: 0,
            end: start,
            missing: false,
        }
    }

    fn push(&mut self, placed: Placed) {
        self.slots[self.len] = Some(placed);
        self.len += 1;
    }

    /// The packings to draw, in order: stage 1 and each mode compared with it, or nothing when
    /// there is no comparison to make.
    pub(super) fn to_draw(&self) -> impl Iterator<Item = &Placed> {
        let draws = self.compares();
        self.slots.iter().flatten().filter(move |_| draws)
    }

    /// Whether there is anything to compare: stage 1 was packed as meant, and so was at least one
    /// other mode.
    fn compares(&self) -> bool {
        let has_stage_one = self.slots[0].is_some_and(|p| p.mode == Mode::StageOne);
        has_stage_one && self.len > 1
    }
}

/// Packs each wanted mode into `request.free`, one after the other, and keeps the ones that are
/// the mode meant ([`is_meant`]). A mode that cannot be packed (depth on a frame depth cannot
/// order) or is not packed as meant calls `warn` once with `IdentityUnavailable` and is left out;
/// when stage 1 is the one left out nothing else is packed. Nothing is hashed for the damage
/// tracker, and the scene's order is read without counting. `write` receives offsets into the
/// whole ring. The runs go to `runs`.
pub(super) fn pack_modes(
    request: ModesRequest<'_>,
    runs: &mut RunStore,
    mut write: impl FnMut(u64, &[u8]),
    warn: &mut impl FnMut(&'static str),
) -> Packings {
    let ordering = frame_ordering(request.scene);
    let mut packings = Packings::new(request.free.start);
    for &mode in wanted_modes(request.depth_comparison) {
        let from = packings.end;
        let placed = can_pack(mode, ordering).then(|| {
            let packed = place(mode, ordering, &request, from, (&mut *runs, &mut write));
            // The bytes it wrote stay in the ring whether or not it is kept.
            packings.end = packed_end(&packed.arrays).max(from);
            packed
        });
        match placed.filter(|packed| is_meant(mode, packed)) {
            Some(packed) => packings.push(Placed { mode, packed }),
            None => {
                packings.missing = true;
                warn(WARN_IDENTITY_UNAVAILABLE);
                if mode == Mode::StageOne {
                    break;
                }
            }
        }
    }
    packings
}

/// Packs `mode` into the ring bytes from `from` to the end of the free bytes, through the one
/// packer ([`pack_frame`]) with the mode's own ask. The offsets of the result are into the whole
/// ring.
fn place(
    mode: Mode,
    ordering: FrameOrdering,
    request: &ModesRequest<'_>,
    from: u64,
    (runs, write): (&mut RunStore, &mut impl FnMut(u64, &[u8])),
) -> Packed {
    // The ring over these bytes alone, as frame 0 of one: the packer writes from the start of a
    // slice, so its offsets are shifted by `from` on the way out and back.
    let ring = Ring::new(request.free.end.saturating_sub(from), 1);
    let packing = choose_packing(mode.plan().ask, || ordering == FrameOrdering::Depth);
    let pack = PackRequest {
        ring: &ring,
        frame: 0,
        scene: request.scene,
        glass: GlassForm::Fallback,
        packing,
        surface: request.surface,
    };
    let mut scratch = Vec::new();
    let mut packed = pack_frame(
        pack,
        None,
        |offset, bytes| write(from + offset, bytes),
        runs.for_packing(mode, &mut scratch),
    );
    packed.arrays = packed
        .arrays
        .map(|(start, count): (u64, u32)| (from + start, count));
    packed
}

#[cfg(test)]
mod tests;
