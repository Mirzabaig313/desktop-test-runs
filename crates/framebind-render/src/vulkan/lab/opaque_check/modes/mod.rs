//! What the opaque check draws, and how it packs it.
//!
//! Each mode has a packing of its own. The packer may choose another layout than the one asked for,
//! for example runs when a frame has too many instances for depth. A comparison would then pass
//! without testing the mode, so such a packing is left out and counted ([`is_meant`]).
//!
//! The packings do not touch the backend's own state: not its runs, its damage tracker or its
//! warnings.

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

/// A way to draw the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Without a split, with the clamped pipelines. The other modes are compared with it.
    StageOne,
    /// Split, with depth.
    Depth,
    /// Split, in runs.
    Runs,
}

pub(super) const MAX_MODES: usize = 3;

/// What a mode needs of the packer and the recorder.
#[derive(Clone, Copy, Debug)]
pub(super) struct ModePlan {
    /// The packing to ask for.
    pub(super) ask: PackingAsk,
    /// The layout the packing must have.
    pub(super) layout: FrameLayout,
    /// The pipelines for the kinds that are not split.
    pub(super) set: PipelineSet,
}

impl ModePlan {
    pub(super) fn pass(&self) -> RenderPassUse {
        self.layout.pass()
    }
}

impl Mode {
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

    /// The ordering that the line of a comparison names. `None` for [`Mode::StageOne`].
    pub(super) fn ordering(self) -> Option<FrameOrdering> {
        match self {
            Mode::StageOne => None,
            Mode::Depth => Some(FrameOrdering::Depth),
            Mode::Runs => Some(FrameOrdering::Runs),
        }
    }
}

/// The modes to draw, in order.
pub(super) fn wanted_modes(depth_comparison: bool) -> &'static [Mode] {
    if depth_comparison {
        &[Mode::StageOne, Mode::Depth, Mode::Runs]
    } else {
        &[Mode::StageOne, Mode::Runs]
    }
}

/// Asked for each frame, since the backend can fall back to runs.
pub(super) fn depth_comparison(lab_has_depth_pass: bool, backend_uses_depth: bool) -> bool {
    lab_has_depth_pass && backend_uses_depth
}

/// Saves the work and the bytes for a frame with too many instances for depth, whose packing
/// [`is_meant`] would refuse.
fn can_pack(mode: Mode, ordering: FrameOrdering) -> bool {
    mode != Mode::Depth || ordering == FrameOrdering::Depth
}

/// Whether `packed` has the layout of `mode` and dropped nothing.
pub(super) fn is_meant(mode: Mode, packed: &Packed) -> bool {
    FrameLayout::of(packed) == mode.plan().layout && !packed.dropped
}

/// The render pass for a mode, `None` when it needs depth and there is none.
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

/// The runs of the split packings. Reused by every check frame.
#[derive(Default)]
pub(super) struct RunStore {
    depth: Vec<Run>,
    runs: Vec<Run>,
}

impl RunStore {
    /// `scratch` is for [`Mode::StageOne`], which has no runs.
    fn for_packing<'a>(&'a mut self, mode: Mode, scratch: &'a mut Vec<Run>) -> &'a mut Vec<Run> {
        match mode {
            Mode::StageOne => scratch,
            Mode::Depth => &mut self.depth,
            Mode::Runs => &mut self.runs,
        }
    }

    /// Empty for [`Mode::StageOne`].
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
    /// The surface to split for.
    pub(super) surface: Size,
    /// The free bytes of the ring. They start on the instance alignment.
    pub(super) free: Range<u64>,
    /// Whether to pack [`Mode::Depth`].
    pub(super) depth_comparison: bool,
}

/// A packing and its mode. The offsets are into the whole ring.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    pub(super) mode: Mode,
    pub(super) packed: Packed,
}

/// The packings of a check frame.
#[derive(Debug)]
pub(super) struct Packings {
    /// In the order of [`wanted_modes`], without those left out.
    slots: [Option<Placed>; MAX_MODES],
    len: usize,
    /// The end of what was written into the ring. The caller wipes the bytes up to here.
    pub(super) end: u64,
    /// Whether a mode was left out.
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

    /// The packings to draw. None when there is nothing to compare.
    pub(super) fn to_draw(&self) -> impl Iterator<Item = &Placed> {
        let draws = self.compares();
        self.slots.iter().flatten().filter(move |_| draws)
    }

    /// Whether the first mode and at least one other were packed.
    fn compares(&self) -> bool {
        let has_stage_one = self.slots[0].is_some_and(|p| p.mode == Mode::StageOne);
        has_stage_one && self.len > 1
    }
}

/// Packs each wanted mode into `request.free`, one after the other. A mode that cannot be packed as
/// meant is left out and calls `warn`. Without [`Mode::StageOne`] nothing else is packed. `write`
/// gets offsets into the whole ring.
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
            // Also for a packing that is left out, since its bytes are in the ring.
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

/// Packs `mode` into the free bytes from `from` on.
fn place(
    mode: Mode,
    ordering: FrameOrdering,
    request: &ModesRequest<'_>,
    from: u64,
    (runs, write): (&mut RunStore, &mut impl FnMut(u64, &[u8])),
) -> Packed {
    // A ring over just these bytes. The packer starts at 0, so its offsets are shifted by `from`.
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
