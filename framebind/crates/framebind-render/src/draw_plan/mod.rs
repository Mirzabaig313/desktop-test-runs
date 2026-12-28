//! Turns a packed frame into the steps that bind, push and draw it, in order ([`plan_draws`]).
//! Backends carry out the steps.
//!
//! In a split frame a batch's range indexes the scene's quads, while the quad array holds pieces.
//! The [`Run`]s map one to the other: a quad batch draws the runs that begin in it.

use std::ops::Range;

use crate::backend::{Atlas, SlotSet, TextureSlot};
use crate::clip::PixelRect;
#[cfg(any(test, feature = "lab"))]
use crate::damage::Damage;
use crate::frame::AtlasUse;
#[cfg(any(test, feature = "lab"))]
use crate::frame::PassPlan;
use crate::geometry::Size;
use crate::lines::{LineRoute, LineRoutes};
use crate::pack::opaque::{FrameOrdering, Run, Sequencer};
use crate::pack::{
    ARRAYS, OPAQUE_ARRAY, PLACED_GLASS_ARRAY, Packed, Ring, SplitFrame, Tracking, pack_instances,
    pack_split, pack_with,
};
use crate::pipelines::{PipelineSet, RenderPassUse};
use crate::scene::{Batch, Clipped, Kind, Picture, Scene, kind_index};

#[cfg(any(test, feature = "glass"))]
pub(crate) mod glass;
#[cfg(not(any(test, feature = "glass")))]
mod no_glass;

#[cfg(any(test, feature = "glass"))]
pub(crate) use self::glass::GlassPlan;
#[cfg(not(any(test, feature = "glass")))]
pub(crate) use self::no_glass::GlassPlan;

#[cfg(any(test, feature = "lab"))]
mod lab;
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        unused_imports,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) use self::lab::{
    LabFeatures, SkippedFrame, lab_users_run, replay_skip_counts_warning, skip_counts_warning,
};

/// How a frame's glass surfaces are drawn.
#[derive(Clone, Copy)]
pub(crate) enum GlassForm<'a> {
    /// Every surface as its fallback quad.
    Fallback,
    /// The surfaces that the plan gives a backdrop as glass, and the others as their fallback.
    #[cfg_attr(
        not(any(test, feature = "glass")),
        expect(dead_code, reason = "a build with no glass pass has no plan to give")
    )]
    Pass(&'a GlassPlan),
}

/// Consecutive glass surfaces that one draw can cover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GlassRun {
    /// The first surface's index in the scene's glass list.
    pub(crate) first: u32,
    /// The glass layer they sample. `None` for fallback quads.
    pub(crate) layer: Option<u8>,
    /// Slots of the placed array, or of the glass array for fallback quads.
    pub(crate) slots: Range<u32>,
}

impl<'a> GlassForm<'a> {
    /// The length of the placed array.
    pub(crate) fn placed_count(self) -> u32 {
        match self {
            GlassForm::Fallback => 0,
            GlassForm::Pass(plan) => plan.placed_count(),
        }
    }

    /// The instances of the placed array.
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

    /// The range of scene quads that the backdrops draw, with gaps included.
    pub(crate) fn backdrop_quads(self) -> Range<u32> {
        match self {
            GlassForm::Fallback => 0..0,
            GlassForm::Pass(plan) => plan.backdrop_quads(),
        }
    }

    /// The slot of `glass` in the placed array, and its glass layer. `None` for a fallback.
    pub(crate) fn placed(self, glass: usize) -> Option<(u32, u8)> {
        match self {
            GlassForm::Fallback => None,
            GlassForm::Pass(plan) => plan.placed(glass),
        }
    }

    /// The reach of the surface in `slot` of the placed array.
    pub(crate) fn placed_reach(self, slot: u32) -> PixelRect {
        match self {
            GlassForm::Fallback => PixelRect::EMPTY,
            GlassForm::Pass(plan) => plan.placed_reach(slot),
        }
    }

    /// Adds the pixels of each glass surface whose reach `damage` meets.
    #[cfg(any(test, feature = "lab"))]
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

    /// How many surfaces draw with the last frame's blur.
    pub(crate) fn reused_surfaces(self) -> usize {
        match self {
            GlassForm::Fallback => 0,
            GlassForm::Pass(plan) => plan.reused_surfaces(),
        }
    }

    /// The draws of a glass batch, in order. A surface whose slot is not among the first `kept`,
    /// because the ring was full, draws its fallback.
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

/// The offset of `sequence_base` in the push constants of `common.wgsl`.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) const SEQUENCE_BASE_OFFSET: u32 = 16;

/// How the instances lie in the ring, which decides how the frame is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameLayout {
    /// One ring instance per scene instance.
    Plain,
    /// Split, without numbers. Each run draws its interiors, then its pieces, in the colour-only
    /// pass.
    Runs,
    /// Split and numbered, in the depth pass. Pass A draws all interiors, nearest first, with depth
    /// write. Pass B draws everything else in scene order with the depth test only.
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
    /// The layout the packer chose.
    pub(crate) fn of(packed: &Packed) -> Self {
        match (packed.split, packed.sequenced) {
            (false, _) => FrameLayout::Plain,
            (true, true) => FrameLayout::Depth,
            (true, false) => FrameLayout::Runs,
        }
    }

    /// The render pass that draws it.
    pub(crate) fn pass(self) -> RenderPassUse {
        match self {
            FrameLayout::Depth => RenderPassUse::ColourDepth,
            FrameLayout::Plain | FrameLayout::Runs => RenderPassUse::ColourOnly,
        }
    }

    /// What to redraw when the damage asks for `plan`. The pass that loads the image has no depth
    /// attachment, so a depth frame is always redrawn in full.
    #[cfg(any(test, feature = "lab"))]
    pub(crate) fn pass_plan(self, plan: PassPlan) -> PassPlan {
        match self {
            FrameLayout::Depth => PassPlan::Clear,
            FrameLayout::Plain | FrameLayout::Runs => plan,
        }
    }
}

/// Whether the backend can draw split frames: numbering is on, the flat pipeline exists, and the
/// clamped shaders, which draw the strips, are in use.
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

/// How to pack a frame.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Packing {
    /// One ring instance per scene instance, without numbers.
    Plain,
    /// Quads cut into interiors and strips.
    Split(FrameOrdering),
}

/// What [`choose_packing`] needs to know.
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
    /// The frame may be split.
    pub(crate) split: bool,
    /// The device can draw a split frame with depth.
    pub(crate) depth: bool,
}

/// The packing for a frame. `numbers_fit` is called only when the frame would be drawn with depth,
/// since it also counts a warning.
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

/// The input of [`pack_frame`].
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) struct PackRequest<'a> {
    pub(crate) ring: &'a Ring,
    /// The index of the frame in flight, which picks its region of the ring.
    pub(crate) frame: u32,
    pub(crate) scene: &'a Scene,
    pub(crate) glass: GlassForm<'a>,
    pub(crate) packing: Packing,
    /// The surface that clips are snapped to.
    pub(crate) surface: Size,
}

/// Packs a frame. `runs` is written only when it is split.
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

/// A pipeline, named by what it draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PipelineRef {
    /// The pipeline of a kind in the colour-only pass.
    Kind(PipelineSet, Kind),
    /// A line pipeline.
    Line(LineRoute, RenderPassUse),
    /// The glass pipeline of the colour-only pass, reading the target of `layer`.
    Glass { layer: u8 },
    /// The glass pipeline of pass B, reading the target of `layer`.
    GlassPassB { layer: u8 },
    /// Another pipeline of pass B. Lines have their own.
    PassB(Kind),
    /// The flat pipeline for interiors. Tests and writes depth in the depth pass.
    Opaque(RenderPassUse),
}

/// `Plain` has no descriptor set, and `Glyph` has one texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BindLayout {
    Plain,
    Glyph,
}

/// What a pipeline needs bound besides the instances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) layout: BindLayout,
    pub(crate) push: Atlas,
    pub(crate) set: Option<Atlas>,
}

impl PipelineRef {
    /// A picture uses the glyph layout but no atlas: [`Step::Texture`] binds its slot. Glass uses
    /// neither: the backend binds the layer's target. A pipeline that samples no atlas ignores the
    /// pushed size.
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

/// One step of recording a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Binds a pipeline with its push constants and descriptor set, and ring array `array`.
    Bind { pipeline: PipelineRef, array: usize },
    /// Pushes the paint-order number of the next grey glyph batch.
    GlyphBase(u32),
    /// Pushes, for pass B's glass, the number to add to a slot to get its paint-order number.
    /// Wraps.
    GlassBase(u32),
    /// Binds a picture slot's texture and pushes its size, for the draws until the next such step.
    Texture(TextureSlot),
    /// Draws `count` instances of the bound array, starting at `first`.
    Draw { first: u32, count: u32 },
}

/// A packed frame, which need not be the backend's own: the lab packs others.
#[cfg_attr(
    target_os = "ios",
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
#[derive(Clone, Copy)]
pub(crate) struct PackedFrame<'a> {
    /// `(byte offset, count)` per ring array.
    pub(crate) offsets: [(u64, u32); ARRAYS],
    pub(crate) layout: FrameLayout,
    /// Empty unless the layout is split.
    pub(crate) runs: &'a [Run],
}

/// The input of [`plan_draws`].
pub(crate) struct DrawPlan<'a> {
    pub(crate) layout: FrameLayout,
    /// The pipelines of the colour-only pass.
    pub(crate) set: PipelineSet,
    /// The atlases that may be sampled.
    pub(crate) atlases: AtlasUse,
    /// As the packer was told.
    pub(crate) glass: GlassForm<'a>,
    /// The instances kept in each ring array.
    pub(crate) counts: [u32; ARRAYS],
    /// Empty unless the layout is split.
    pub(crate) runs: &'a [Run],
    /// The routes of the lines, for the clamped set and the depth pass.
    pub(crate) routes: &'a LineRoutes,
    pub(crate) textures: PictureTextures<'a>,
}

/// A picture was not drawn because its slot has no texture. Counted once per frame.
pub(crate) const WARN_PICTURE_MISSING: &str = "PictureMissing";

/// The pictures of a frame and their textures.
#[derive(Clone, Copy)]
pub(crate) struct PictureTextures<'a> {
    /// The scene's pictures, in push order.
    pub(crate) pictures: &'a [Clipped<Picture>],
    /// The slots that have a texture.
    pub(crate) held: SlotSet,
}

/// The pictures that [`plan_draws`] left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlannedFrame {
    /// Slots that a picture used but that have no texture.
    pub(crate) missing_pictures: SlotSet,
    /// Also set for a slot that is out of range and so not in the set.
    pub(crate) any_missing: bool,
}

impl PlannedFrame {
    /// The warning to count for the frame, if any.
    pub(crate) fn warning(self) -> Option<&'static str> {
        self.any_missing.then_some(WARN_PICTURE_MISSING)
    }
}

/// Splits a picture batch into runs that share a slot.
pub(crate) fn picture_runs(
    pictures: &[Clipped<Picture>],
    range: Range<u32>,
) -> impl Iterator<Item = (TextureSlot, Range<u32>)> + '_ {
    let end = range
        .end
        .min(u32::try_from(pictures.len()).unwrap_or(u32::MAX));
    runs_by(range.start..end, |i| pictures[i as usize].item.texture)
}

/// Splits `range` into runs for which `key` returns the same value, in order.
pub(crate) fn runs_by<K: Copy + PartialEq>(
    range: Range<u32>,
    key: impl Fn(u32) -> K,
) -> impl Iterator<Item = (K, Range<u32>)> {
    let end = range.end;
    let mut next = range.start;
    std::iter::from_fn(move || {
        if next >= end {
            return None;
        }
        let start = next;
        let this = key(start);
        next += 1;
        while next < end && key(next) == this {
            next += 1;
        }
        Some((this, start..next))
    })
}

/// Gives `emit` the steps that draw the frame: pass A for a depth frame, then every batch.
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

struct Walk<'a, F> {
    plan: &'a DrawPlan<'a>,
    emit: &'a mut F,
    /// The pipeline and array bound last, so that they are not bound again.
    bound: Option<(PipelineRef, usize)>,
    /// `Some` for a depth frame.
    sequencer: Option<Sequencer>,
    /// The first run not drawn yet.
    next_run: usize,
    missing: SlotSet,
    /// Also set for a slot that is out of range and so not in `missing`.
    any_missing: bool,
}

impl<F: FnMut(Step)> Walk<'_, F> {
    /// Draws every interior at once, nearest first.
    fn pass_a(&mut self) {
        if self.plan.layout != FrameLayout::Depth {
            return;
        }
        let opaque = PipelineRef::Opaque(RenderPassUse::ColourDepth);
        self.draw_slots(opaque, OPAQUE_ARRAY, 0..self.plan.counts[OPAQUE_ARRAY]);
    }

    fn batch(&mut self, batch: &Batch) {
        // First of all, since a skipped batch uses up its numbers too.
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

    /// Whether the atlas of `kind` is ready, if it needs one.
    fn has_atlas(&self, kind: Kind) -> bool {
        match kind {
            Kind::Glyph => self.plan.atlases.grey,
            Kind::ColorGlyph => self.plan.atlases.color,
            // Pictures check their slot's texture later.
            Kind::Shadow | Kind::Glass | Kind::Quad | Kind::Picture | Kind::Line => true,
        }
    }

    /// Glass uses the quad pipeline: its array holds the fallback quads.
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

    /// The part of `batch` that the ring kept.
    fn kept(&self, batch: &Batch) -> Option<Range<u32>> {
        let count = self.plan.counts[kind_index(batch.kind)];
        let end = batch.range.end.min(count);
        (end > batch.range.start).then_some(batch.range.start..end)
    }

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

    /// One draw per run of one slot.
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

    /// One draw per run of surfaces that share a target, or that are all fallback quads.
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
                    // `runs` only gives slots that the ring kept.
                    self.draw(run.slots);
                }
                (None, _) => {
                    let quads = self.pipeline_of(Kind::Glass);
                    self.draw_slots(quads, kind_index(Kind::Glass), run.slots);
                }
            }
        }
    }

    /// One draw per run of one route, or one in all when lines are not routed.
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

    /// Draws the runs that begin in `batch`.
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

    /// A depth frame has drawn the interiors in pass A.
    fn run(&mut self, run: &Run) {
        if self.plan.layout == FrameLayout::Runs {
            let opaque = PipelineRef::Opaque(RenderPassUse::ColourOnly);
            self.draw_slots(opaque, OPAQUE_ARRAY, run.interiors.clone());
        }
        let quads = self.pipeline_of(Kind::Quad);
        self.draw_slots(quads, kind_index(Kind::Quad), run.pieces.clone());
    }

    /// Draws `slots`, cut to what the ring kept.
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
