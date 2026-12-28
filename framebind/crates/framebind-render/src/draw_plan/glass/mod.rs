//! Plans the glass pass of a frame: what each glass surface samples, and the steps that draw and
//! blur it before the main pass. It uses no device, and allocates only in [`GlassPlan::new`].
//!
//! Surfaces that can share a backdrop form a [`GlassLayer`] with one half-size target. A later
//! surface joins the open layer when nothing drawn since the layer began meets its reach. Earlier
//! glass is in a backdrop as its fallback quad, so glass never samples glass. The shadows of the
//! first surface's scene layer are in no backdrop of the glass layer.
//!
//! A layer whose backdrop did not change keeps the last frame's blur, recognised by a 64-bit key
//! over everything its surfaces read ([`BackdropKeys`]). A surface that exceeds a limit, or that
//! would show a secret picture, draws its fallback.

use std::ops::Range;

use bytemuck::{Pod, bytes_of};

use crate::backend::{MAX_PICTURE_TEXTURES, TextureSlot};
use crate::clip::PixelRect;
#[cfg(any(test, feature = "lab"))]
use crate::damage::Damage;
use crate::damage::{self, FrameFacts, Region, clipped_extent, hash_instance, rect_reach};
use crate::geometry::Size;
use crate::glass::{DEEPEST_LEVEL, Pass, deepest_level, least_place_side};
use crate::hash::fnv1a_64;
use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, ShadowInstance,
    glass_fallback_of, glass_instance_of, pack_origin, picture_instance_of, quad_instance_of,
};
use crate::picture_plan::PictureStamps;
use crate::scene::{Clipped, Glass, Kind, NO_CLIP, Scene, glass_reach, glass_reads};
use crate::warnings::WarningLog;

mod blur_params;
mod marked;
mod page;
mod sizes;

pub(crate) use self::blur_params::BlurParams;
pub(crate) use self::marked::MarkedSurfaces;
use self::page::PageCut;
pub(crate) use self::page::PageStrip;
#[cfg(all(test, any(target_vendor = "apple", target_os = "linux")))]
pub(crate) use self::sizes::GLASS_TARGET_IDLE_NS;
pub(crate) use self::sizes::{
    TARGET_IDLE, WARN_GLASS_PASS_FAILED, grown, holds, is_filled, is_usable,
};

/// The most glass layers of a frame, each with its own target.
pub(crate) const MAX_GLASS_LAYERS: usize = 4;

/// The most glass surfaces of a frame that get a backdrop.
pub(crate) const MAX_GLASS_SURFACES: usize = 64;

/// The longest side of a layer's target, in half-size texels.
pub(crate) const MAX_BACKDROP_SIDE_PX: u32 = 4096;

/// The most instances in a layer's backdrops, counted once per surface they meet.
pub(crate) const MAX_BACKDROP_INSTANCES: usize = 2048;

/// The most pictures among them. Each run binds a texture, which costs more than another instance.
pub(crate) const MAX_BACKDROP_PICTURES: usize = 256;

/// The most runs of a plan: every instance may be a run of its own.
pub(crate) const MAX_BACKDROP_RUNS: usize = MAX_GLASS_LAYERS * MAX_BACKDROP_INSTANCES;

/// Every allocation in a target starts at a multiple of this and is a multiple of it in size, in
/// half-size texels. It is one texel of the deepest level, so regions share no texel on any level.
pub(crate) const ALIGN_PX: u32 = 1 << DEEPEST_LEVEL;

/// Texture sides are multiples of this, so a surface that grows slowly rarely needs a new texture.
/// Also a multiple of [`ALIGN_PX`], so each level is exactly half the one above.
pub(crate) const TARGET_STEP_PX: u32 = 128;

const _: () = assert!(TARGET_STEP_PX.is_multiple_of(ALIGN_PX));

/// A frame needs more than [`MAX_GLASS_LAYERS`] layers.
pub(crate) const WARN_GLASS_LAYERS: &str = "GlassLayersFull";

/// A frame has more than [`MAX_GLASS_SURFACES`] surfaces.
pub(crate) const WARN_GLASS_SURFACES: &str = "GlassSurfacesFull";

/// A surface does not fit a target of [`MAX_BACKDROP_SIDE_PX`].
pub(crate) const WARN_GLASS_TARGET: &str = "GlassTargetFull";

/// A layer holds more than [`MAX_BACKDROP_INSTANCES`] or [`MAX_BACKDROP_PICTURES`].
pub(crate) const WARN_GLASS_BACKDROP: &str = "GlassBackdropFull";

/// The warnings for the plan's limits.
#[cfg(target_vendor = "apple")]
pub(crate) const BOUND_WARNINGS: [&str; 4] = [
    WARN_GLASS_LAYERS,
    WARN_GLASS_SURFACES,
    WARN_GLASS_TARGET,
    WARN_GLASS_BACKDROP,
];

const NO_RUN: u32 = u32::MAX;

/// Goes into a layer's key for a surface that turned to its fallback over a secret picture.
const TURNED_SOLID: u64 = u64::MAX;

// The surfaces of a frame are bits of a `u64` (see `GlassPlan::members`).
const _: () = assert!(MAX_GLASS_SURFACES <= 64);

/// A glass surface that belongs to a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassSurface {
    /// Its index in the scene's glass list.
    pub(crate) glass: u32,
    pub(crate) layer: u8,
    /// The rungs of the blur ladder it reads, as bits.
    pub(crate) rungs: u8,
    /// Where a change can show in it, in surface px.
    pub(crate) reach: PixelRect,
    /// The pixels it draws, in surface px.
    pub(crate) visible: PixelRect,
    /// Its share of the layer's target, in half-size texels.
    pub(crate) alloc: PixelRect,
    /// Its reach at half size, at the corner of `alloc`. The blur's taps are clamped to it.
    pub(crate) region: PixelRect,
    /// The half-size texel of the surface at the region's corner: target texel `region.x + i` holds
    /// the surface pixels `2 * (origin_half[0] + i)` and the next.
    pub(crate) origin_half: [u32; 2],
    /// Set when the allocation did not fit or a secret picture lies under it.
    fallback: bool,
    /// A secret picture would be in its backdrop.
    over_secret: bool,
    /// The run the next instance may extend, or [`NO_RUN`].
    open_run: u32,
}

impl GlassSurface {
    /// The deepest blur level it needs. 0 when it reads the unblurred backdrop only.
    pub(crate) fn deepest(&self) -> u8 {
        deepest_level(self.rungs)
    }

    /// Whether it reads this rung of the ladder.
    pub(crate) fn reads(&self, rung: u8) -> bool {
        self.rungs & (1 << rung) != 0
    }

    /// What its region covers in surface px. It can pass the reach by a pixel per side, where the
    /// reach ends inside a half-size texel.
    pub(crate) fn page(&self) -> PixelRect {
        PixelRect {
            x: 2 * self.origin_half[0],
            y: 2 * self.origin_half[1],
            w: 2 * self.region.w,
            h: 2 * self.region.h,
        }
    }

    /// The rows of its page that `extent` meets, end excluded. `extent` must meet its reach.
    fn rows_on_page(&self, extent: PixelRect) -> [u16; 2] {
        let page = self.page();
        let row = |y: u32| y.clamp(page.y, page.y + page.h) - page.y;
        [row(extent.y), row(extent.y + extent.h)].map(|y| y as u16)
    }
}

/// Surfaces that share one backdrop target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GlassLayer {
    /// `first..end` in the plan's surface list.
    first: u16,
    end: u16,
    /// In half-size texels.
    target: Size,
    /// A surface reads rung 1, which has a texture of its own.
    light_blur: bool,
    /// The draw position of its first surface. The backdrop is what is drawn before.
    start: u32,
    /// The scene layer of its first surface.
    scene_layer: u32,
    /// The instances in its backdrops, and the pictures among them.
    instances: usize,
    pictures: usize,
    key: u64,
    /// The last frame's blur still holds.
    reused: bool,
    /// Its backdrops hold too much, so its surfaces draw their fallback.
    full: bool,
}

impl GlassLayer {
    const EMPTY: Self = Self {
        first: 0,
        end: 0,
        target: Size { w: 0, h: 0 },
        light_blur: false,
        start: 0,
        scene_layer: 0,
        instances: 0,
        pictures: 0,
        key: 0,
        reused: false,
        full: false,
    };

    /// The size of its target, in half-size texels.
    pub(crate) fn target(&self) -> Size {
        self.target
    }

    /// Whether a surface reads rung 1, which has a texture of its own.
    pub(crate) fn has_light_blur(&self) -> bool {
        self.light_blur
    }

    /// How many instances its backdrops hold.
    #[cfg(test)]
    pub(crate) fn instances(&self) -> usize {
        self.instances
    }

    #[cfg(test)]
    pub(crate) fn key(&self) -> u64 {
        self.key
    }

    /// Whether the last frame's blur still holds.
    pub(crate) fn reused(&self) -> bool {
        self.reused
    }

    /// Whether any of its surfaces draws as glass.
    pub(crate) fn is_live(&self) -> bool {
        !self.full && self.target.w > 0
    }

    /// Whether it must be drawn and blurred in this frame.
    fn has_steps(&self) -> bool {
        self.is_live() && !self.reused
    }
}

/// Consecutive instances of one kind in the backdrop of one surface. A run of pictures uses one
/// slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BackdropRun {
    pub(crate) surface: u16,
    pub(crate) kind: Kind,
    /// The pictures' slot, or [`NO_SLOT`].
    slot: u8,
    pub(crate) first: u32,
    pub(crate) count: u32,
    /// The rows of the page they draw on, end excluded.
    rows: [u16; 2],
}

// The plan reserves [`MAX_BACKDROP_RUNS`] of them.
const _: () = assert!(size_of::<BackdropRun>() == 16);

const NO_SLOT: u8 = u8::MAX;

const _: () = assert!(MAX_PICTURE_TEXTURES <= NO_SLOT as u32);

/// The scene has dropped pictures whose slot is out of range, so the index fits.
fn slot_of_run(texture: Option<TextureSlot>) -> u8 {
    texture.map_or(NO_SLOT, |slot| slot.index() as u8)
}

impl BackdropRun {
    /// The pictures' slot. `None` for another kind.
    pub(crate) fn texture(&self) -> Option<TextureSlot> {
        (self.slot != NO_SLOT).then(|| TextureSlot::new(u32::from(self.slot)))
    }
}

/// One step of the backdrop passes, which run before the main pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassStep {
    /// Begins the backdrop of `layer`. `target` is in half-size texels.
    BackdropBegin { layer: u8, target: Size },
    /// Begins a pass on the page target for one row of strips of `surface`. It clears and uses only
    /// the first `extent` pixels.
    PageBegin { surface: u16, extent: Size },
    /// Draws instances of `kind` on strip `strip` ([`GlassPlan::strip`]) as the main pass would.
    /// Glass draws as its fallback, and pictures use `texture`.
    BackdropDraw {
        surface: u16,
        strip: u16,
        kind: Kind,
        texture: Option<TextureSlot>,
        first: u32,
        count: u32,
    },
    /// Begins the shrink of the strips just drawn into level 0 of the layer's target. `keep` is set
    /// when the target already holds other texels of this frame.
    ShrinkBegin { surface: u16, keep: bool },
    /// Shrinks one strip into its part of the surface's region.
    ShrinkStrip { surface: u16, strip: u16 },
    /// Begins a blur pass from level `source`: down to `source + 1`, or up to rung `source`
    /// ([`rung_level`](crate::glass::rung_level)).
    Blur { layer: u8, pass: Pass, source: u8 },
    /// Blurs the region of `surface` in the current pass.
    BlurRegion { surface: u16 },
    /// Ends the backdrop of `layer`.
    BackdropEnd { layer: u8 },
}

/// The key of the blur that each layer's target holds.
///
/// The caller runs [`GlassPlan::make`] for every frame, also one without glass, then calls
/// [`Self::commit`] when the frame was drawn and [`Self::frame_failed`] when it was not. It calls
/// [`Self::clear`] on a purge, on a new surface and when it releases or replaces a target.
/// Otherwise a layer could show a blur that its target does not hold.
#[derive(Debug)]
pub(crate) struct BackdropKeys {
    kept: [Option<u64>; MAX_GLASS_LAYERS],
    /// The keys of the planned frame, until it is committed or fails.
    pending: Option<[Option<u64>; MAX_GLASS_LAYERS]>,
}

impl BackdropKeys {
    pub(crate) fn new() -> Self {
        Self {
            kept: [None; MAX_GLASS_LAYERS],
            pending: None,
        }
    }

    /// Forgets every key, so every layer is blurred again.
    pub(crate) fn clear(&mut self) {
        self.kept = [None; MAX_GLASS_LAYERS];
        self.pending = None;
    }

    /// The planned frame was drawn, so its keys hold.
    pub(crate) fn commit(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.kept = pending;
        }
    }

    /// The planned frame was not drawn. Its passes may have written the targets, so every key goes.
    pub(crate) fn frame_failed(&mut self) {
        self.clear();
    }

    /// An uncommitted frame may have written the targets, and an atlas upload changes glyphs
    /// without changing an instance. Both make the kept keys useless.
    fn begin(&mut self, atlas_uploaded: bool) {
        if self.pending.is_some() || atlas_uploaded {
            self.kept = [None; MAX_GLASS_LAYERS];
        }
        self.pending = Some(self.kept);
    }

    /// Sets the pending key of `layer` and returns whether the target already holds it. `None` when
    /// the target holds no blur.
    fn reuse(&mut self, layer: usize, key: Option<u64>) -> bool {
        let same = key.is_some() && self.kept[layer] == key;
        if let Some(pending) = &mut self.pending {
            pending[layer] = key;
        }
        same
    }
}

/// The limits the frame exceeded.
#[derive(Clone, Copy, Debug, Default)]
struct Reached {
    layers: bool,
    surfaces: bool,
    target: bool,
    backdrop: bool,
}

#[derive(Clone, Copy, Debug)]
struct Drawn {
    kind: Kind,
    /// In the scene's list of `kind`.
    index: u32,
    /// In draw order.
    position: u32,
    scene_layer: u32,
    texture: Option<TextureSlot>,
}

/// The glass plan of a frame, reused from frame to frame.
pub(crate) struct GlassPlan {
    layers: [GlassLayer; MAX_GLASS_LAYERS],
    layer_count: usize,
    surfaces: Vec<GlassSurface>,
    runs: Vec<BackdropRun>,
    /// The size of the page target.
    page: Size,
    reached: Reached,
    /// Draws every page in one piece, to compare the strips with.
    #[cfg(test)]
    pub(crate) whole_pages: bool,
}

impl GlassPlan {
    /// Allocates the lists at their maximum size.
    pub(crate) fn new() -> Self {
        Self {
            layers: [GlassLayer::EMPTY; MAX_GLASS_LAYERS],
            layer_count: 0,
            surfaces: Vec::with_capacity(MAX_GLASS_SURFACES),
            runs: Vec::with_capacity(MAX_BACKDROP_RUNS),
            page: Size { w: 0, h: 0 },
            reached: Reached::default(),
            #[cfg(test)]
            whole_pages: false,
        }
    }

    /// Plans the glass of `scene`. `pictures` says what the picture slots hold when the passes run.
    /// The keys in `keys` decide which layers are reused, and are pending afterwards.
    pub(crate) fn make(
        &mut self,
        (scene, pictures): (&Scene, &PictureStamps),
        facts: FrameFacts,
        keys: &mut BackdropKeys,
    ) {
        keys.begin(facts.atlas_uploaded);
        self.layer_count = 0;
        self.surfaces.clear();
        self.runs.clear();
        self.page = Size { w: 0, h: 0 };
        self.reached = Reached::default();
        if scene.glass.is_empty() {
            return;
        }
        self.group(scene, facts.surface);
        if self.layer_count == 0 {
            return;
        }
        self.pack();
        self.fill((scene, pictures), facts);
        for (i, layer) in self.layers[..self.layer_count].iter_mut().enumerate() {
            layer.reused = keys.reuse(i, layer.is_live().then_some(layer.key));
        }
        let drawn =
            |s: &&GlassSurface| !s.fallback && self.layers[usize::from(s.layer)].has_steps();
        let pages = self.surfaces.iter().filter(drawn).map(GlassSurface::page);
        #[cfg(test)]
        if self.whole_pages {
            self.page = pages.fold(Size { w: 0, h: 0 }, |target, page| Size {
                w: target.w.max(page.w),
                h: target.h.max(page.h),
            });
            return;
        }
        self.page = page::target_size(pages);
    }

    /// In draw order.
    pub(crate) fn layers(&self) -> &[GlassLayer] {
        &self.layers[..self.layer_count]
    }

    /// In draw order. Includes surfaces that turned to their fallback after they joined a layer.
    pub(crate) fn surfaces(&self) -> &[GlassSurface] {
        &self.surfaces
    }

    /// The runs of one surface's backdrop, in draw order.
    #[cfg(test)]
    pub(crate) fn backdrop(&self, surface: usize) -> impl Iterator<Item = BackdropRun> + '_ {
        self.runs
            .iter()
            .filter(move |run| usize::from(run.surface) == surface)
            .copied()
    }

    /// The range of scene quads that the steps draw, with gaps included. A packer that cuts quads
    /// also writes these whole.
    pub(crate) fn backdrop_quads(&self) -> Range<u32> {
        let drawn = |run: &&BackdropRun| {
            let surface = &self.surfaces[usize::from(run.surface)];
            let layer = &self.layers[usize::from(surface.layer)];
            run.kind == Kind::Quad && !surface.fallback && layer.has_steps()
        };
        let runs = self.runs.iter().filter(drawn);
        runs.map(|run| run.first..run.first + run.count)
            .reduce(|all, run| all.start.min(run.start)..all.end.max(run.end))
            .unwrap_or(0..0)
    }

    /// The index of `glass` in the surface list.
    fn index_of(&self, glass: usize) -> Option<usize> {
        self.surfaces
            .binary_search_by_key(&glass, |s| s.glass as usize)
            .ok()
    }

    /// The surface of `glass`, when it draws as glass.
    fn live_surface(&self, glass: usize) -> Option<&GlassSurface> {
        let surface = &self.surfaces[self.index_of(glass)?];
        let full = self.layers[usize::from(surface.layer)].full;
        (!surface.fallback && !full).then_some(surface)
    }

    /// Whether `glass` draws its fallback because of a secret picture.
    pub(crate) fn is_over_secret(&self, glass: usize) -> bool {
        self.index_of(glass)
            .is_some_and(|i| self.surfaces[i].over_secret)
    }

    /// The layer of `glass`, or `None` when it draws its fallback.
    pub(crate) fn layer_of(&self, glass: usize) -> Option<usize> {
        self.live_surface(glass).map(|s| usize::from(s.layer))
    }

    /// Whether `glass` draws its fallback.
    pub(crate) fn draws_fallback(&self, glass: usize) -> bool {
        self.layer_of(glass).is_none()
    }

    /// The region of `glass` in its layer's target, as x, y, w and h in texels. `None` when it
    /// draws its fallback.
    pub(crate) fn backdrop_of(&self, glass: usize) -> Option<[f32; 4]> {
        let r = self.live_surface(glass)?.region;
        Some([r.x, r.y, r.w, r.h].map(|v| v as f32))
    }

    /// The slots of the ring's placed array: one per entry of [`Self::surfaces`].
    pub(crate) fn placed_count(&self) -> u32 {
        self.surfaces.len() as u32
    }

    /// The slot of `glass` in the placed array, and its layer. `None` when it draws its fallback.
    pub(crate) fn placed(&self, glass: usize) -> Option<(u32, u8)> {
        let surface = self.live_surface(glass)?;
        Some((self.index_of(glass)? as u32, surface.layer))
    }

    /// The instances of the placed array. The slot of a fallback is filled but never drawn.
    pub(crate) fn placed_instances(&self, scene: &Scene) -> impl Iterator<Item = GlassInstance> {
        self.surfaces.iter().map(|s| {
            let glass = s.glass as usize;
            let mut instance = glass_instance_of(&scene.glass[glass]);
            self.place(glass, &mut instance);
            instance
        })
    }

    /// The reach of the surface in `slot`, which its instance does not hold.
    pub(crate) fn placed_reach(&self, slot: u32) -> PixelRect {
        let surface = self.surfaces.get(slot as usize);
        surface.map_or(PixelRect::EMPTY, |surface| surface.reach)
    }

    /// How many surfaces draw with the last frame's blur.
    pub(crate) fn reused_surfaces(&self) -> usize {
        let reused = |s: &&GlassSurface| self.layers[usize::from(s.layer)].reused;
        let live = |s: &&GlassSurface| self.live_surface(s.glass as usize).is_some();
        self.surfaces.iter().filter(live).filter(reused).count()
    }

    /// The size of the page target the steps need, or zero when there are none.
    pub(crate) fn page_target(&self) -> Size {
        self.page
    }

    /// Strip `strip` of `surface`'s page, or `None` when there is no such strip.
    pub(crate) fn strip(&self, surface: u16, strip: u16) -> Option<PageStrip> {
        PageStrip::of(self.surfaces.get(usize::from(surface))?, self.page, strip)
    }

    /// Whether [`Self::steps`] gives any step.
    pub(crate) fn has_steps(&self) -> bool {
        self.layers().iter().any(GlassLayer::has_steps)
    }

    /// Writes the place of `glass` in its target into `instance`, or zeros when it draws its
    /// fallback. It must run before the damage walk hashes the instance.
    pub(crate) fn place(&self, glass: usize, instance: &mut GlassInstance) {
        instance.backdrop = self.backdrop_of(glass).unwrap_or([0.0; 4]);
        let live = self.live_surface(glass);
        instance.backdrop_origin = live.map_or(0, |surface| pack_origin(surface.origin_half));
    }

    /// Notes each limit the frame exceeded, once.
    pub(crate) fn note_warnings(&self, log: &mut WarningLog) {
        let reached = [
            (self.reached.layers, WARN_GLASS_LAYERS),
            (self.reached.surfaces, WARN_GLASS_SURFACES),
            (self.reached.target, WARN_GLASS_TARGET),
            (self.reached.backdrop, WARN_GLASS_BACKDROP),
        ];
        for (hit, kind) in reached {
            if hit {
                log.note(kind);
            }
        }
    }

    /// Gives `emit` the steps of every layer that is not reused: for each surface the strips and
    /// their shrink, then the blur passes down and up.
    pub(crate) fn steps(&self, emit: &mut impl FnMut(GlassStep)) {
        for (i, layer) in self.layers().iter().enumerate() {
            if !layer.has_steps() {
                continue;
            }
            let id = i as u8;
            emit(GlassStep::BackdropBegin {
                layer: id,
                target: layer.target,
            });
            let mut keep = false;
            for surface in layer.first..layer.end {
                if self.surfaces[usize::from(surface)].fallback {
                    continue;
                }
                self.page_steps(surface, keep, emit);
                keep = true;
            }
            self.blur_steps(layer, id, emit);
            emit(GlassStep::BackdropEnd { layer: id });
        }
    }

    /// Draws and shrinks each row of strips. `keep` is as in [`GlassStep::ShrinkBegin`].
    fn page_steps(&self, surface: u16, mut keep: bool, emit: &mut impl FnMut(GlassStep)) {
        let page = self.surfaces[usize::from(surface)].page();
        let cut = PageCut::of(page, self.page);
        for first in (0..cut.strips).step_by(usize::from(cut.in_a_row)) {
            let row = first..cut.strips.min(first + cut.in_a_row);
            let strips = row.filter_map(|strip| Some((strip, self.strip(surface, strip)?)));
            let mut extent = Size { w: 0, h: 0 };
            for (_, PageStrip { place, .. }) in strips.clone() {
                extent.w = extent.w.max(place.x + place.w);
                extent.h = extent.h.max(place.h);
            }
            emit(GlassStep::PageBegin { surface, extent });
            for (strip, on_page) in strips.clone() {
                let runs = self.runs.iter().filter(|run| run.surface == surface);
                for run in runs.filter(|run| on_page.meets(run.rows, page)) {
                    emit(GlassStep::BackdropDraw {
                        surface,
                        strip,
                        kind: run.kind,
                        texture: run.texture(),
                        first: run.first,
                        count: run.count,
                    });
                }
            }
            emit(GlassStep::ShrinkBegin { surface, keep });
            for (strip, _) in strips {
                emit(GlassStep::ShrinkStrip { surface, strip });
            }
            keep = true;
        }
    }

    /// Blurs down to the deepest level a surface needs, then up to each rung that is read. Going up
    /// from rung 1, each level is read before the next pass overwrites it.
    fn blur_steps(&self, layer: &GlassLayer, id: u8, emit: &mut impl FnMut(GlassStep)) {
        let live = || (layer.first..layer.end).filter(|&s| !self.surfaces[usize::from(s)].fallback);
        let mut pass = |pass: Pass, source: u8, takes: &dyn Fn(&GlassSurface) -> bool| {
            let takes = |s: &u16| takes(&self.surfaces[usize::from(*s)]);
            if !live().any(|s| takes(&s)) {
                return;
            }
            emit(GlassStep::Blur {
                layer: id,
                pass,
                source,
            });
            for surface in live().filter(takes) {
                emit(GlassStep::BlurRegion { surface });
            }
        };
        for source in 0..DEEPEST_LEVEL {
            pass(Pass::Down, source, &|s| s.deepest() > source);
        }
        for rung in 1..=DEEPEST_LEVEL {
            pass(Pass::Up, rung, &|s| s.reads(rung));
        }
    }

    /// Adds the pixels of each glass surface whose reach `damage` meets. The result can exceed
    /// [`MAX_DAMAGE_PERCENT`](crate::damage::MAX_DAMAGE_PERCENT), so the caller checks it again.
    #[cfg(any(test, feature = "lab"))]
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, the one that redraws a part of a frame, is not built"
        )
    )]
    pub(crate) fn grow_damage(&self, damage: Damage) -> Damage {
        let Damage::Region(mut region) = damage else {
            return Damage::Full;
        };
        for s in &self.surfaces {
            if self.live_surface(s.glass as usize).is_some() && meets(&region, s.reach) {
                region.add(s.visible);
            }
        }
        Damage::Region(region)
    }

    /// Groups the surfaces into layers.
    fn group(&mut self, scene: &Scene, surface: Size) {
        let mut grouping = Grouping {
            between: Region::EMPTY,
            shadows: Region::EMPTY,
            scene_layer: 0,
            open: false,
        };
        for_each_drawn(scene, |d| {
            if d.scene_layer != grouping.scene_layer {
                grouping.next_scene_layer(d.scene_layer);
            }
            let extent = extent_of(scene, d, surface);
            match d.kind {
                Kind::Shadow => grouping.shadows.add(extent),
                Kind::Glass => self.glass(scene, d, surface, extent, &mut grouping),
                _ => grouping.drawn(extent),
            }
        });
    }

    /// Adds glass `d` to the open layer or a new one, or counts it as a fallback drawn in between.
    fn glass(
        &mut self,
        scene: &Scene,
        d: Drawn,
        surface: Size,
        visible: PixelRect,
        grouping: &mut Grouping,
    ) {
        let c = &scene.glass[d.index as usize];
        if c.item.fallback_only || visible.is_empty() {
            grouping.drawn(visible);
            return;
        }
        let reach = reach_on(c, surface);
        let region = half_size(reach);
        let rungs = glass_reads(&c.item).rungs();
        let too_small = region.w.min(region.h) < least_place_side(rungs);
        if too_small {
            grouping.drawn(visible);
            return;
        }
        let joins = grouping.open && !meets(&grouping.between, reach);
        let surfaces_full = self.surfaces.len() == MAX_GLASS_SURFACES;
        let layers_full = !joins && self.layer_count == MAX_GLASS_LAYERS;
        if surfaces_full || layers_full {
            self.reached.surfaces |= surfaces_full;
            self.reached.layers |= layers_full && !surfaces_full;
            grouping.drawn(visible);
            return;
        }
        if !joins {
            let first = self.surfaces.len() as u16;
            self.layers[self.layer_count] = GlassLayer {
                first,
                end: first,
                start: d.position,
                scene_layer: d.scene_layer,
                ..GlassLayer::EMPTY
            };
            self.layer_count += 1;
            grouping.between = Region::EMPTY;
            grouping.open = true;
        }
        let layer = self.layer_count - 1;
        self.surfaces.push(GlassSurface {
            glass: d.index,
            layer: layer as u8,
            rungs,
            reach,
            visible,
            alloc: PixelRect::EMPTY,
            region,
            origin_half: [reach.x / 2, reach.y / 2],
            fallback: false,
            over_secret: false,
            open_run: NO_RUN,
        });
        self.layers[layer].end += 1;
        grouping.drawn(visible);
    }

    /// Places the surfaces in their layer's target.
    fn pack(&mut self) {
        for layer in &mut self.layers[..self.layer_count] {
            let mut shelf = Shelf::new(MAX_BACKDROP_SIDE_PX);
            for s in &mut self.surfaces[usize::from(layer.first)..usize::from(layer.end)] {
                let w = s.region.w.next_multiple_of(ALIGN_PX);
                let h = s.region.h.next_multiple_of(ALIGN_PX);
                let Some((x, y)) = shelf.place(w, h) else {
                    s.fallback = true;
                    self.reached.target = true;
                    continue;
                };
                s.alloc = PixelRect { x, y, w, h };
                s.region.x = x;
                s.region.y = y;
                layer.light_blur |= s.reads(1);
            }
            layer.target = shelf.size();
        }
    }

    /// Collects each surface's backdrop and each layer's key.
    fn fill(&mut self, (scene, pictures): (&Scene, &PictureStamps), facts: FrameFacts) {
        for i in 0..self.layer_count {
            self.layers[i].key = self.header_key(i, facts);
        }
        let last = self.layers[self.layer_count - 1].start;
        let mut cursors = Cursors {
            shadows: scene.shadow_instances(),
            lines: scene.line_instances(),
            glyphs: scene.glyph_instances(),
            color_glyphs: scene.color_glyph_instances(),
        };
        let mut open = 0;
        for_each_drawn(scene, |d| {
            // Nothing after the last layer's start is in a backdrop.
            if d.position >= last {
                return;
            }
            // A picture without a texture is not on the screen either.
            let number = match d.texture.map(|slot| pictures.of(slot)) {
                Some(None) => return,
                number => number.flatten(),
            };
            let built = cursors.take(d.kind);
            while self.layers[open].start <= d.position {
                open += 1;
            }
            let extent = extent_of(scene, d, facts.surface);
            let members = self.members(d, extent, open);
            if members != 0 {
                if d.kind == Kind::Picture && scene.pictures[d.index as usize].item.secret {
                    self.turn_solid(members);
                    return;
                }
                let hash = match d.texture.zip(number) {
                    Some((slot, number)) => {
                        let from = fold(u64::from(slot.index()), number.get());
                        fold(from, built.hash(scene, d))
                    }
                    None => built.hash(scene, d),
                };
                self.add_draws((d, extent), members, hash);
            }
        });
        for layer in &self.layers[..self.layer_count] {
            self.reached.backdrop |= layer.full;
        }
    }

    /// The part of a layer's key that does not depend on its draws. Two reaches can round to the
    /// same region and still read different pixels, so the reach is hashed.
    fn header_key(&self, i: usize, facts: FrameFacts) -> u64 {
        let layer = &self.layers[i];
        let clear = facts.clear;
        let colour = u32::from_le_bytes([clear.0, clear.1, clear.2, clear.3]);
        let mut key = fold(0, pair(facts.surface.w, facts.surface.h));
        key = fold(key, u64::from(colour));
        let first = usize::from(layer.first);
        for (offset, surface) in self.surfaces[first..usize::from(layer.end)]
            .iter()
            .enumerate()
        {
            let s = first + offset;
            key = fold(key, s as u64);
            key = fold(key, u64::from(surface.rungs));
            key = fold_rect(key, surface.reach);
        }
        key
    }

    /// The surfaces whose backdrop holds `d`, as bits. `open` is the first layer that starts after
    /// `d`.
    fn members(&self, d: Drawn, extent: PixelRect, open: usize) -> u64 {
        let mut members = 0;
        for layer in &self.layers[open..self.layer_count] {
            let own_shadow = d.kind == Kind::Shadow && d.scene_layer == layer.scene_layer;
            if layer.full || own_shadow {
                continue;
            }
            let first = usize::from(layer.first);
            let surfaces = &self.surfaces[first..usize::from(layer.end)];
            for (offset, surface) in surfaces.iter().enumerate() {
                if !surface.fallback && overlaps(extent, surface.reach) {
                    members |= 1 << (first + offset);
                }
            }
        }
        members
    }

    /// Turns `members` to their fallback. A layer without a surface left needs no target.
    fn turn_solid(&mut self, members: u64) {
        for s in set_bits(members) {
            let surface = &mut self.surfaces[s];
            surface.fallback = true;
            surface.over_secret = true;
            let layer = &mut self.layers[usize::from(surface.layer)];
            layer.key = fold(fold(layer.key, s as u64), TURNED_SOLID);
            let surfaces = &self.surfaces[usize::from(layer.first)..usize::from(layer.end)];
            let mut left = surfaces.iter().filter(|surface| !surface.fallback);
            layer.light_blur = left.clone().any(|surface| surface.reads(1));
            if left.next().is_none() {
                layer.target = Size { w: 0, h: 0 };
            }
        }
    }

    /// Adds `d` to the backdrop of each of `members`, and its hash to the key of their layers.
    fn add_draws(&mut self, (d, extent): (Drawn, PixelRect), members: u64, hash: u64) {
        for s in set_bits(members) {
            let layer = &mut self.layers[usize::from(self.surfaces[s].layer)];
            if layer.full {
                continue;
            }
            let picture = usize::from(d.kind == Kind::Picture);
            if layer.instances == MAX_BACKDROP_INSTANCES
                || layer.pictures + picture > MAX_BACKDROP_PICTURES
            {
                layer.full = true;
                continue;
            }
            layer.instances += 1;
            layer.pictures += picture;
            layer.key = fold(fold(layer.key, s as u64), hash);
            self.extend_run(s, d, extent);
        }
    }

    /// Adds `d` to the open run of surface `s`, or starts a new run.
    fn extend_run(&mut self, s: usize, d: Drawn, extent: PixelRect) {
        let surface = &mut self.surfaces[s];
        let (rows, slot) = (surface.rows_on_page(extent), slot_of_run(d.texture));
        if let Some(run) = self.runs.get_mut(surface.open_run as usize)
            && (run.kind, run.slot) == (d.kind, slot)
            && run.first + run.count == d.index
        {
            run.count += 1;
            run.rows = [run.rows[0].min(rows[0]), run.rows[1].max(rows[1])];
            return;
        }
        // Never past [`MAX_BACKDROP_RUNS`]: a layer holds at most [`MAX_BACKDROP_INSTANCES`].
        surface.open_run = self.runs.len() as u32;
        self.runs.push(BackdropRun {
            surface: s as u16,
            kind: d.kind,
            slot,
            first: d.index,
            count: 1,
            rows,
        });
    }

    /// Of the surface list and the run list.
    #[cfg(test)]
    pub(crate) fn capacities(&self) -> (usize, usize) {
        (self.surfaces.capacity(), self.runs.capacity())
    }
}

/// The state of [`GlassPlan::group`].
struct Grouping {
    /// What was drawn since the open layer began, without the shadows of the current scene layer.
    between: Region,
    /// The shadows of the current scene layer.
    shadows: Region,
    scene_layer: u32,
    /// Whether there is an open layer.
    open: bool,
}

impl Grouping {
    /// From now on the shadows of the last scene layer count as drawn in between.
    fn next_scene_layer(&mut self, layer: u32) {
        if self.open {
            for rect in self.shadows.rects() {
                self.between.add(*rect);
            }
        }
        self.shadows = Region::EMPTY;
        self.scene_layer = layer;
    }

    /// Records an instance that is not a shadow.
    fn drawn(&mut self, extent: PixelRect) {
        if self.open {
            self.between.add(extent);
        }
    }
}

/// Packs rectangles in rows into a square of `side`.
struct Shelf {
    side: u32,
    x: u32,
    y: u32,
    row: u32,
    width: u32,
}

impl Shelf {
    fn new(side: u32) -> Shelf {
        Shelf {
            side,
            x: 0,
            y: 0,
            row: 0,
            width: 0,
        }
    }

    /// The corner of a rectangle of `w` by `h`, or `None` when it does not fit.
    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if self.x + w > self.side {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        if w > self.side || self.y + h > self.side {
            return None;
        }
        let place = (self.x, self.y);
        self.x += w;
        self.row = self.row.max(h);
        self.width = self.width.max(self.x);
        Some(place)
    }

    /// The size that holds everything placed.
    fn size(&self) -> Size {
        Size {
            w: self.width,
            h: self.y + self.row,
        }
    }
}

/// Iterators over the instances of the kinds that the scene builds in order.
struct Cursors<S, L, G, C> {
    shadows: S,
    lines: L,
    glyphs: G,
    color_glyphs: C,
}

/// An instance taken from [`Cursors`]. `Indexed` kinds are built from their index.
enum Built {
    Shadow(Option<ShadowInstance>),
    Line(Option<LineInstance>),
    Glyph(Option<GlyphInstance>),
    ColorGlyph(Option<ColorGlyphInstance>),
    Indexed,
}

impl<S, L, G, C> Cursors<S, L, G, C>
where
    S: Iterator<Item = ShadowInstance>,
    L: Iterator<Item = LineInstance>,
    G: Iterator<Item = GlyphInstance>,
    C: Iterator<Item = ColorGlyphInstance>,
{
    /// The next instance of `kind`. Every instance must be taken, in draw order.
    fn take(&mut self, kind: Kind) -> Built {
        match kind {
            Kind::Shadow => Built::Shadow(self.shadows.next()),
            Kind::Line => Built::Line(self.lines.next()),
            Kind::Glyph => Built::Glyph(self.glyphs.next()),
            Kind::ColorGlyph => Built::ColorGlyph(self.color_glyphs.next()),
            Kind::Glass | Kind::Quad | Kind::Picture => Built::Indexed,
        }
    }
}

impl Built {
    /// The hash of `d` as a backdrop draws it.
    fn hash(&self, scene: &Scene, d: Drawn) -> u64 {
        let i = d.index as usize;
        match self {
            Built::Shadow(instance) => hash_of(Kind::Shadow, instance.as_ref()),
            Built::Line(instance) => hash_of(Kind::Line, instance.as_ref()),
            Built::Glyph(instance) => hash_of(Kind::Glyph, instance.as_ref()),
            Built::ColorGlyph(instance) => hash_of(Kind::ColorGlyph, instance.as_ref()),
            Built::Indexed => match d.kind {
                Kind::Glass => hash_of(Kind::Glass, Some(&glass_fallback_of(&scene.glass[i]))),
                Kind::Picture => hash_of(
                    Kind::Picture,
                    Some(&picture_instance_of(&scene.pictures[i])),
                ),
                _ => hash_of(Kind::Quad, Some(&quad_instance_of(&scene.quads[i]))),
            },
        }
    }
}

/// 0 when an iterator ran out, which does not happen.
fn hash_of<T: Pod>(kind: Kind, instance: Option<&T>) -> u64 {
    instance.map_or(0, |i| hash_instance(kind, bytes_of(i)))
}

fn for_each_drawn(scene: &Scene, mut f: impl FnMut(Drawn)) {
    let mut position = 0;
    scene.for_each_layer_batch(|scene_layer, batch| {
        for index in batch.range {
            let texture = match batch.kind {
                Kind::Picture => Some(scene.pictures[index as usize].item.texture),
                _ => None,
            };
            f(Drawn {
                kind: batch.kind,
                index,
                position,
                scene_layer: scene_layer as u32,
                texture,
            });
            position += 1;
        }
    });
}

/// The pixels `d` can change.
fn extent_of(scene: &Scene, d: Drawn, surface: Size) -> PixelRect {
    let i = d.index as usize;
    let (clip, reach) = match d.kind {
        Kind::Shadow => {
            let c = &scene.shadows[i];
            (c.clip, damage::shadow_reach(&c.item))
        }
        Kind::Glass => {
            let c = &scene.glass[i];
            (c.clip, rect_reach(c.item.bounds))
        }
        Kind::Quad => {
            let c = &scene.quads[i];
            (c.clip, rect_reach(c.item.bounds))
        }
        Kind::Line => {
            let c = &scene.lines[i];
            (c.clip, damage::line_reach(&c.item))
        }
        Kind::Glyph => {
            let c = &scene.glyphs[i];
            (c.clip, rect_reach(c.item.bounds))
        }
        Kind::ColorGlyph => {
            let c = &scene.color_glyphs[i];
            (c.clip, rect_reach(c.item.bounds))
        }
        Kind::Picture => {
            let c = &scene.pictures[i];
            (c.clip, rect_reach(c.item.bounds))
        }
    };
    clipped_extent(clip, reach, surface)
}

/// The part of the surface where a change can show in `c`.
fn reach_on(c: &Clipped<Glass>, surface: Size) -> PixelRect {
    clipped_extent(NO_CLIP, Some(glass_reach(c)), surface)
}

/// The size of `reach` in half-size texels, rounded out, with its corner at 0.
fn half_size(reach: PixelRect) -> PixelRect {
    let (x0, y0) = (reach.x / 2, reach.y / 2);
    PixelRect {
        x: 0,
        y: 0,
        w: (reach.x + reach.w).div_ceil(2) - x0,
        h: (reach.y + reach.h).div_ceil(2) - y0,
    }
}

fn overlaps(a: PixelRect, b: PixelRect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn meets(region: &Region, rect: PixelRect) -> bool {
    region.rects().iter().any(|r| overlaps(*r, rect))
}

/// The indices of the bits set in `bits`, lowest first.
fn set_bits(mut bits: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if bits == 0 {
            return None;
        }
        let index = bits.trailing_zeros() as usize;
        bits &= bits - 1;
        Some(index)
    })
}

/// Chains `word` onto `key`.
fn fold(key: u64, word: u64) -> u64 {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&key.to_le_bytes());
    bytes[8..].copy_from_slice(&word.to_le_bytes());
    fnv1a_64(&bytes)
}

fn pair(a: u32, b: u32) -> u64 {
    (u64::from(a) << 32) | u64::from(b)
}

fn fold_rect(key: u64, r: PixelRect) -> u64 {
    fold(fold(key, pair(r.x, r.y)), pair(r.w, r.h))
}

#[cfg(test)]
mod tests;
