//! Which part of the surface a frame changes, and which part an acquired swapchain image must
//! redraw.
//!
//! Each instance is hashed in draw order and compared with the hash at the same position in the
//! frame before. Where they differ, the old and the new extent are damaged. The result may be
//! larger than needed, but never smaller, so anything that cannot be compared is [`Damage::Full`].
//!
//! One case is missed: when two different instances hash to the same 64 bits, the old pixels stay
//! until that position changes again.
//!
//! The arrays are allocated once and wiped when the swapchain changes, on a purge and on drop,
//! since they tell where text was.

use bytemuck::{Pod, bytes_of};

use crate::backend::{TextureSlot, TextureUpload};
use crate::clip::{PixelRect, area, intersect, snap_clip};
use crate::color::Rgba;
use crate::draw_plan::GlassForm;
use crate::geometry::{Rect, Size};
use crate::hash::{fnv1a_64, fnv1a_64_from};
use crate::instances::{GlassInstance, PictureInstance, QuadInstance, glass_fallback_of};
use crate::scene::{
    Bounds, Clipped, Kind, LINE_FEATHER_PAD, Line, Scene, Shadow, line_half_width, shadow_extent,
};

pub(crate) mod skip;

use self::skip::SkipState;

/// A frame with more instances has full damage.
pub(crate) const MAX_DAMAGE_INSTANCES: usize = 16_384;

/// The most rectangles in a [`Region`].
pub(crate) const MAX_DAMAGE_RECTS: usize = 8;

/// How many frames back an image may be and still redraw only a region. With more swapchain images
/// than this, every image is redrawn in full.
pub(crate) const MAX_DAMAGE_FRAMES: usize = 8;

/// When the bounding box of the damage covers more of the surface than this, everything is redrawn.
/// A pass that loads that much probably costs more than a clear. Estimate.
pub(crate) const MAX_DAMAGE_PERCENT: u64 = 50;

/// A larger surface has full damage. Up to here an extent fits four `u16`.
pub(crate) const MAX_DAMAGE_SURFACE_PX: u32 = 16_384;

/// Whether a glyph atlas changes. Pictures do not count: an instance carries the generation of its
/// slot, so its hash changes with the pixels.
pub(crate) fn atlas_uploaded(uploads: &[TextureUpload]) -> bool {
    uploads.iter().any(|upload| upload.atlas().is_some())
}

/// What the caller knows about a frame besides its instances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameFacts {
    pub surface: Size,
    /// The colour the surface is cleared to.
    pub clear: Rgba,
    /// Whether a glyph atlas changes, which no instance shows.
    pub atlas_uploaded: bool,
}

/// At most [`MAX_DAMAGE_RECTS`] rectangles that hold every changed pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    rects: [PixelRect; MAX_DAMAGE_RECTS],
    len: usize,
}

impl Region {
    pub(crate) const EMPTY: Self = Self {
        rects: [PixelRect::EMPTY; MAX_DAMAGE_RECTS],
        len: 0,
    };

    /// None is empty.
    pub(crate) fn rects(&self) -> &[PixelRect] {
        &self.rects[..self.len]
    }

    /// The smallest rectangle around all of them.
    pub(crate) fn bounds(&self) -> PixelRect {
        self.rects()
            .iter()
            .copied()
            .reduce(|a, b| bounding(&a, &b))
            .unwrap_or(PixelRect::EMPTY)
    }

    /// Adds `rect`. When the region is full, `rect` merges into the rectangle it enlarges least.
    pub(crate) fn add(&mut self, rect: PixelRect) {
        if rect.is_empty() || self.rects().iter().any(|held| contains(held, &rect)) {
            return;
        }
        if self.len < MAX_DAMAGE_RECTS {
            self.rects[self.len] = rect;
            self.len += 1;
            return;
        }
        let growth = |held: &PixelRect| area(bounding(held, &rect)) - area(*held);
        let nearest = (0..self.len).min_by_key(|&i| growth(&self.rects[i]));
        if let Some(i) = nearest {
            self.rects[i] = bounding(&self.rects[i], &rect);
        }
    }

    fn merge(&mut self, other: &Self) {
        for rect in other.rects() {
            self.add(*rect);
        }
    }
}

/// What a frame changes, or what an image must redraw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Damage {
    /// Everything.
    Full,
    /// Only these pixels, possibly none.
    Region(Region),
}

/// Compares each frame with the one before it and keeps the damage of the last frames.
///
/// For each frame call [`Self::track`], or [`Self::begin`] and [`FrameWalk::finish`]. Then ask
/// [`Self::region_for_image`] for the acquired image, and end with [`Self::commit`] when the frame
/// was presented or [`Self::frame_failed`] when it was not.
pub(crate) struct DamageTracker {
    hashes: Box<[u64]>,
    /// `[x, y, w, h]` per instance.
    extents: Box<[[u16; 4]]>,
    count: usize,
    /// Whether the arrays hold the frame before, so that the next one can be compared.
    known: bool,
    surface: Size,
    clear: Rgba,
    /// The number of presented frames. Frame numbers start at 1.
    committed: u64,
    /// The damage of frame `n` is at `n % MAX_DAMAGE_FRAMES`, that of the pending frame included.
    history: [Damage; MAX_DAMAGE_FRAMES],
    /// A frame was finished but neither committed nor failed.
    pending: bool,
    /// The swapchain has more images than the history has frames.
    history_short: bool,
    skip: SkipState,
}

impl DamageTracker {
    /// The first frame has full damage.
    pub(crate) fn new() -> Self {
        Self {
            hashes: vec![0; MAX_DAMAGE_INSTANCES].into_boxed_slice(),
            extents: vec![[0; 4]; MAX_DAMAGE_INSTANCES].into_boxed_slice(),
            count: 0,
            known: false,
            surface: Size { w: 0, h: 0 },
            clear: Rgba(0, 0, 0, 0),
            committed: 0,
            history: [Damage::Full; MAX_DAMAGE_FRAMES],
            pending: false,
            history_short: false,
            skip: SkipState::new(),
        }
    }

    /// Whether the next frame will not be hashed. [`Self::begin`] decides the same.
    pub(crate) fn skips_next(&self, facts: &FrameFacts) -> bool {
        facts.surface == self.surface && self.skip.is_skipping()
    }

    /// Hashes `scene`, with each glass surface as its fallback, and returns the frame's own damage.
    pub(crate) fn track(&mut self, scene: &Scene, facts: FrameFacts) -> Damage {
        let total = scene.instance_counts().iter().sum();
        let mut walk = self.begin(facts, total);
        walk_scene(&mut walk, scene, GlassForm::Fallback);
        walk.finish()
    }

    /// Starts a frame. The caller gives every instance to the walk in draw order, then calls
    /// [`FrameWalk::finish`].
    pub(crate) fn begin(&mut self, facts: FrameFacts, instance_count: usize) -> FrameWalk<'_> {
        if self.pending {
            // The last frame may never have been drawn, so its hashes cannot be used.
            self.known = false;
            self.pending = false;
        }
        let side_ok = |side: u32| (1..=MAX_DAMAGE_SURFACE_PX).contains(&side);
        if facts.surface != self.surface {
            self.skip.reset();
        }
        let in_skip_run = self.skip.is_skipping();
        if in_skip_run {
            self.skip.skipped_frame();
        }
        let skipped = in_skip_run
            || instance_count > MAX_DAMAGE_INSTANCES
            || !side_ok(facts.surface.w)
            || !side_ok(facts.surface.h);
        let compare = self.known
            && !skipped
            && !facts.atlas_uploaded
            && facts.surface == self.surface
            && facts.clear == self.clear;
        let old_count = self.count;
        self.known = false;
        self.surface = facts.surface;
        self.clear = facts.clear;
        FrameWalk {
            tracker: self,
            surface: facts.surface,
            total: instance_count,
            old_count,
            compare,
            skipped,
            index: 0,
            region: Region::EMPTY,
            bounds: PixelRect::EMPTY,
            saturated: false,
            differs: false,
        }
    }

    /// What an image must redraw to show the pending frame: the damage of every frame since
    /// `last_drawn`, the number [`Self::commit`] gave it. `None` is an image that was never drawn.
    pub(crate) fn region_for_image(&self, last_drawn: Option<u64>) -> Damage {
        let Some(last) = last_drawn else {
            return Damage::Full;
        };
        let too_far_behind = self.committed.saturating_sub(last) >= MAX_DAMAGE_FRAMES as u64;
        if !self.pending || self.history_short || last > self.committed || too_far_behind {
            return Damage::Full;
        }
        let mut union = Region::EMPTY;
        for frame in last + 1..=self.committed + 1 {
            match self.history[history_slot(frame)] {
                Damage::Full => return Damage::Full,
                Damage::Region(region) => union.merge(&region),
            }
        }
        if exceeds_percent(&union.bounds(), self.surface) {
            Damage::Full
        } else {
            Damage::Region(union)
        }
    }

    /// Ends a skip run, so the next frame is hashed. For a frame that follows a rest, since a run
    /// counts frames and not time.
    #[cfg(any(test, feature = "lab"))]
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) fn end_skip(&mut self) {
        self.skip.reset();
    }

    /// The pending frame was presented. Returns its number, which the caller keeps with the image.
    pub(crate) fn commit(&mut self) -> Option<u64> {
        if !self.pending {
            return None;
        }
        self.pending = false;
        self.committed += 1;
        Some(self.committed)
    }

    /// The pending frame's own damage, against the last presented frame.
    #[cfg(any(test, feature = "lab"))]
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) fn frame_damage(&self) -> Option<Damage> {
        self.pending
            .then(|| self.history[history_slot(self.committed + 1)])
    }

    /// Replaces the pending frame's damage by `grow` of it, for a surface that shows what lies
    /// under it. Later frames then redraw those pixels on the other images too.
    #[cfg(any(test, feature = "lab"))]
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) fn grow_pending(&mut self, grow: impl FnOnce(Damage) -> Damage) {
        if self.pending {
            let own = &mut self.history[history_slot(self.committed + 1)];
            *own = grow(*own);
        }
    }

    /// The pending frame was not presented. The next one has full damage.
    #[cfg(any(test, feature = "lab"))]
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) fn frame_failed(&mut self) {
        self.pending = false;
        self.known = false;
        self.skip.reset();
    }

    /// Every image is new, so the next frame has full damage. Returns true when there are more
    /// images than [`MAX_DAMAGE_FRAMES`], so that partial redraw never works on this swapchain.
    pub(crate) fn new_swapchain(&mut self, image_count: usize) -> bool {
        self.forget();
        self.history_short = image_count > MAX_DAMAGE_FRAMES;
        self.history_short
    }

    /// Wipes the hashes and extents. The next frame has full damage.
    #[cfg(any(test, feature = "lab"))]
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) fn purge(&mut self) {
        self.forget();
    }

    fn forget(&mut self) {
        #[cfg(test)]
        FORGETS.with(|forgets| forgets.set(forgets.get() + 1));
        self.hashes.fill(0);
        self.extents.fill([0; 4]);
        zeroize::optimization_barrier(&self.hashes);
        zeroize::optimization_barrier(&self.extents);
        self.count = 0;
        self.known = false;
        self.pending = false;
        self.history = [Damage::Full; MAX_DAMAGE_FRAMES];
        self.skip.reset();
    }

    #[cfg(test)]
    pub(crate) fn committed(&self) -> u64 {
        self.committed
    }

    /// The hashes of the last frame, in draw order.
    #[cfg(test)]
    pub(crate) fn hashes(&self) -> &[u64] {
        &self.hashes[..self.count]
    }

    #[cfg(test)]
    pub(crate) fn holds_geometry(&self) -> bool {
        self.hashes.iter().any(|h| *h != 0) || self.extents.iter().any(|e| *e != [0; 4])
    }
}

impl Drop for DamageTracker {
    fn drop(&mut self) {
        self.forget();
    }
}

#[cfg(test)]
thread_local! {
    /// Counts the wipes on this thread.
    static FORGETS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn forgets() -> usize {
    FORGETS.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    /// Counts the hashes made on this thread.
    static HASHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn hash_calls() -> usize {
    HASHES.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    /// Makes [`hash_instance`] use [`stub_hash`], to time the walk without the hash.
    static STUB_HASH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn set_stub_hash(on: bool) {
    STUB_HASH.with(|stub| stub.set(on));
}

/// A cheap hash of the first 16 bytes, which hold the position and size of every kind.
#[cfg(test)]
fn stub_hash(kind: Kind, instance: &[u8]) -> u64 {
    let word = |at: usize| {
        let bytes: [u8; 8] = instance[at..at + 8].try_into().unwrap_or([0; 8]);
        u64::from_ne_bytes(bytes)
    };
    word(0) ^ word(8).rotate_left(7) ^ kind as u64
}

/// One frame being compared, instance by instance in draw order.
pub(crate) struct FrameWalk<'a> {
    tracker: &'a mut DamageTracker,
    surface: Size,
    /// The instance count given to [`DamageTracker::begin`].
    total: usize,
    /// The instance count of the frame before.
    old_count: usize,
    /// False when the frame has full damage anyway.
    compare: bool,
    /// The frame is not hashed.
    skipped: bool,
    index: usize,
    region: Region,
    /// The box around `region`.
    bounds: PixelRect,
    /// `bounds` passed [`MAX_DAMAGE_PERCENT`]. The rest of the frame is hashed for the next one,
    /// but adds nothing to `region`, which must then not be used.
    saturated: bool,
    /// An instance at a position that both frames have differs.
    differs: bool,
}

/// Receives a frame's instances in draw order from [`walk_scene`].
pub(crate) trait InstanceSink {
    /// One instance as the GPU reads it, with its clip and the area it can cover. `None` stands for
    /// a NaN in its shape.
    fn instance<T: Pod>(&mut self, kind: Kind, instance: &T, clip: Rect, reach: Option<Bounds>);

    /// A surface that is drawn as glass.
    fn placed_glass(&mut self, surface: &PlacedGlass, clip: Rect, reach: Option<Bounds>);

    /// A picture and its slot, which the instance does not hold.
    fn picture(
        &mut self,
        instance: &PictureInstance,
        slot: TextureSlot,
        clip: Rect,
        reach: Option<Bounds>,
    );
}

pub(crate) struct PlacedGlass {
    /// Its slot in the ring's placed array.
    pub(crate) slot: u32,
    /// What the main pass draws.
    pub(crate) instance: GlassInstance,
    /// What the backdrop of a later glass layer draws.
    pub(crate) fallback: QuadInstance,
    /// What it reads of the backdrop. The instance does not always show a change of it.
    pub(crate) reach: PixelRect,
}

impl InstanceSink for FrameWalk<'_> {
    fn instance<T: Pod>(&mut self, kind: Kind, instance: &T, clip: Rect, reach: Option<Bounds>) {
        self.record(|| hash_instance(kind, bytes_of(instance)), clip, reach);
    }

    /// The reach is hashed too: a blur past the ladder's last rung widens it and changes no byte.
    fn placed_glass(&mut self, surface: &PlacedGlass, clip: Rect, reach: Option<Bounds>) {
        let hash = || {
            let bytes = hash_instance(Kind::Glass, bytes_of(&surface.instance));
            let PixelRect { x, y, w, h } = surface.reach;
            fnv1a_64_from(bytes, bytes_of(&[x, y, w, h]))
        };
        self.record(hash, clip, reach);
    }

    /// The slot is hashed too, so a move to another slot damages the picture.
    fn picture(
        &mut self,
        instance: &PictureInstance,
        slot: TextureSlot,
        clip: Rect,
        reach: Option<Bounds>,
    ) {
        let hash = || {
            let bytes = hash_instance(Kind::Picture, bytes_of(instance));
            fnv1a_64_from(bytes, &slot.index().to_ne_bytes())
        };
        self.record(hash, clip, reach);
    }
}

impl FrameWalk<'_> {
    /// Compares and stores the next instance. `hash` is only called when the frame is hashed.
    fn record(&mut self, hash: impl FnOnce() -> u64, clip: Rect, reach: Option<Bounds>) {
        let position = self.index;
        self.index += 1;
        if self.skipped || position >= MAX_DAMAGE_INSTANCES {
            return;
        }
        let hash = hash();
        let extent = clipped_extent(clip, reach, self.surface);
        if self.compare {
            self.compare_at(position, hash, extent);
        }
        self.tracker.hashes[position] = hash;
        self.tracker.extents[position] = pack(&extent);
    }

    fn compare_at(&mut self, position: usize, hash: u64, extent: PixelRect) {
        if self.saturated {
            return;
        }
        if position >= self.old_count {
            self.damage_rect(extent);
        } else if self.tracker.hashes[position] != hash {
            self.differs = true;
            self.damage_rect(unpack(self.tracker.extents[position]));
            self.damage_rect(extent);
        }
    }

    /// Adds `rect` to the region and notes when the box around it passes [`MAX_DAMAGE_PERCENT`].
    fn damage_rect(&mut self, rect: PixelRect) {
        self.region.add(rect);
        if rect.is_empty() {
            return;
        }
        self.bounds = if self.bounds.is_empty() {
            rect
        } else {
            bounding(&self.bounds, &rect)
        };
        self.saturated = exceeds_percent(&self.bounds, self.surface);
    }

    /// Ends the frame, which is then pending, and returns its damage.
    pub(crate) fn finish(mut self) -> Damage {
        let counted = self.index == self.total && !self.skipped;
        // After an insertion or removal the positions no longer correspond.
        let shifted = self.total != self.old_count && self.differs;
        if counted && self.compare && !shifted && !self.saturated {
            for position in self.total..self.old_count {
                self.damage_rect(unpack(self.tracker.extents[position]));
            }
        }
        let damage = if !counted || !self.compare || shifted || self.saturated {
            Damage::Full
        } else {
            Damage::Region(self.region)
        };
        let tracker = self.tracker;
        if counted && self.compare {
            tracker.skip.compared_frame(damage == Damage::Full);
        }
        tracker.count = if counted { self.total } else { 0 };
        tracker.known = counted;
        tracker.history[history_slot(tracker.committed + 1)] = damage;
        tracker.pending = true;
        damage
    }
}

/// The pixels an instance can change. The whole surface when its shape or clip has a NaN.
pub(crate) fn clipped_extent(clip: Rect, reach: Option<Bounds>, surface: Size) -> PixelRect {
    let nan_clip = clip.to_array().iter().any(|v| v.is_nan());
    match reach {
        Some(reach) if !nan_clip => extent_of(reach, &snap_clip(clip.to_array(), surface), surface),
        _ => whole(surface),
    }
}

/// Whether `bounds` covers more than [`MAX_DAMAGE_PERCENT`] of the surface.
fn exceeds_percent(bounds: &PixelRect, surface: Size) -> bool {
    let surface = u64::from(surface.w) * u64::from(surface.h);
    area(*bounds) * 100 > surface * MAX_DAMAGE_PERCENT
}

fn history_slot(frame: u64) -> usize {
    (frame % MAX_DAMAGE_FRAMES as u64) as usize
}

/// Gives every instance to `walk` in draw order, each glass surface as `glass` draws it.
pub(crate) fn walk_scene(walk: &mut impl InstanceSink, scene: &Scene, glass: GlassForm<'_>) {
    // A kind's batches follow one another in its list, so one iterator per kind is enough.
    let mut shadows = scene.shadow_instances();
    let mut quads = scene.quad_instances();
    let mut lines = scene.line_instances();
    let mut glyphs = scene.glyph_instances();
    let mut color_glyphs = scene.color_glyph_instances();
    let mut pictures = scene.picture_instances();
    let mut placed = glass.placed_instances(scene);
    let mut next_slot = 0;
    scene.for_each_batch(|batch| {
        for i in batch.range.start as usize..batch.range.end as usize {
            match batch.kind {
                Kind::Shadow => {
                    let c = &scene.shadows[i];
                    give(walk, Kind::Shadow, shadows.next(), c, shadow_reach(&c.item));
                }
                Kind::Quad => {
                    let c = &scene.quads[i];
                    give(walk, Kind::Quad, quads.next(), c, rect_reach(c.item.bounds));
                }
                // A surface drawn as its fallback is compared as that quad, so a change of its blur
                // alone is no damage.
                Kind::Glass => {
                    let c = &scene.glass[i];
                    let (fallback, reach) = (glass_fallback_of(c), rect_reach(c.item.bounds));
                    let Some((slot, _)) = glass.placed(i) else {
                        give(walk, Kind::Glass, Some(fallback), c, reach);
                        continue;
                    };
                    // A skipped slot belongs to a surface that turned to its fallback after the
                    // plan gave it a layer.
                    if let Some(instance) = placed.nth((slot - next_slot) as usize) {
                        let surface = PlacedGlass {
                            slot,
                            instance,
                            fallback,
                            reach: glass.placed_reach(slot),
                        };
                        walk.placed_glass(&surface, c.clip, reach);
                    }
                    next_slot = slot + 1;
                }
                Kind::Picture => {
                    let c = &scene.pictures[i];
                    if let Some(instance) = pictures.next() {
                        let reach = rect_reach(c.item.bounds);
                        walk.picture(&instance, c.item.texture, c.clip, reach);
                    }
                }
                Kind::Line => {
                    let c = &scene.lines[i];
                    give(walk, Kind::Line, lines.next(), c, line_reach(&c.item));
                }
                Kind::Glyph => {
                    let c = &scene.glyphs[i];
                    give(
                        walk,
                        Kind::Glyph,
                        glyphs.next(),
                        c,
                        rect_reach(c.item.bounds),
                    );
                }
                Kind::ColorGlyph => {
                    let c = &scene.color_glyphs[i];
                    let reach = rect_reach(c.item.bounds);
                    give(walk, Kind::ColorGlyph, color_glyphs.next(), c, reach);
                }
            }
        }
    });
}

/// A `None` leaves the walk one instance short, which ends in full damage.
fn give<T: Pod, P>(
    walk: &mut impl InstanceSink,
    kind: Kind,
    instance: Option<T>,
    primitive: &Clipped<P>,
    reach: Option<Bounds>,
) {
    if let Some(instance) = instance {
        walk.instance(kind, &instance, primitive.clip, reach);
    }
}

/// The kind is part of the hash, since instances of different kinds can have the same size.
pub(crate) fn hash_instance(kind: Kind, instance: &[u8]) -> u64 {
    #[cfg(test)]
    {
        HASHES.with(|hashes| hashes.set(hashes.get() + 1));
        if STUB_HASH.with(std::cell::Cell::get) {
            return stub_hash(kind, instance);
        }
    }
    fnv1a_64_from(fnv1a_64(&[kind as u8]), instance)
}

/// The area a rectangle covers. `None` for NaN.
pub(crate) fn rect_reach(r: Rect) -> Option<Bounds> {
    if r.to_array().iter().any(|v| v.is_nan()) {
        return None;
    }
    Some(Bounds::covered(r))
}

/// The area a shadow covers. `None` for NaN.
pub(crate) fn shadow_reach(s: &Shadow) -> Option<Bounds> {
    if s.blur.is_nan() {
        return None;
    }
    rect_reach(shadow_extent(s))
}

/// The box around a line's rotated quad. `None` for NaN.
pub(crate) fn line_reach(l: &Line) -> Option<Bounds> {
    if l.from.iter().chain(&l.to).any(|v| v.is_nan()) || l.width.is_nan() {
        return None;
    }
    let [ax, ay] = l.from.map(f64::from);
    let [bx, by] = l.to.map(f64::from);
    let (dx, dy) = (bx - ax, by - ay);
    let len = dx.hypot(dy);
    let (cos, sin) = if len > 0.0 {
        (dx / len, dy / len)
    } else {
        (1.0, 0.0)
    };
    let pad = f64::from(line_half_width(l.width) + LINE_FEATHER_PAD);
    let grow = pad * (cos.abs() + sin.abs());
    Some(Bounds {
        x0: (ax.min(bx) - grow) as f32,
        y0: (ay.min(by) - grow) as f32,
        x1: (ax.max(bx) + grow) as f32,
        y1: (ay.max(by) + grow) as f32,
    })
}

/// `reach` rounded out to whole pixels, inside `clip` and the surface.
pub(crate) fn extent_of(reach: Bounds, clip: &PixelRect, surface: Size) -> PixelRect {
    if reach.is_empty() {
        return PixelRect::EMPTY;
    }
    let (x0, x1) = span_out(reach.x0, reach.x1, surface.w);
    let (y0, y1) = span_out(reach.y0, reach.y1, surface.h);
    intersect(
        PixelRect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        },
        *clip,
    )
}

/// From the floor of `low` to the ceiling of `high`, within `0..=limit`.
fn span_out(low: f32, high: f32, limit: u32) -> (u32, u32) {
    // `as` saturates, so an infinite edge lands on the limit.
    let edge = |v: f32| (v.clamp(0.0, limit as f32) as u32).min(limit);
    (edge(low.floor()), edge(high.ceil()))
}

fn whole(surface: Size) -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        w: surface.w,
        h: surface.h,
    }
}

/// Fits when the surface is within [`MAX_DAMAGE_SURFACE_PX`].
fn pack(r: &PixelRect) -> [u16; 4] {
    [r.x, r.y, r.w, r.h].map(|v| u16::try_from(v).unwrap_or(u16::MAX))
}

fn unpack([x, y, w, h]: [u16; 4]) -> PixelRect {
    PixelRect {
        x: u32::from(x),
        y: u32::from(y),
        w: u32::from(w),
        h: u32::from(h),
    }
}

/// Whether `outer` holds every pixel of `inner`.
fn contains(outer: &PixelRect, inner: &PixelRect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h
}

/// The smallest rectangle around both.
fn bounding(a: &PixelRect, b: &PixelRect) -> PixelRect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    PixelRect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

#[cfg(test)]
mod tests;
