//! Damage from the packed instances: which part of the surface a frame changes, and which part
//! an acquired swapchain image must redraw, as pure code with no device.
//!
//! **The hash.** Each instance of the frame, in draw order (batch by batch, as
//! [`Scene::for_each_batch`] lists them), gets one 64-bit FNV-1a hash of
//! its kind and its bytes as the GPU reads them (the bytes hold the clip, and a new surface
//! size is full damage). The hash and the instance's extent (its bounds snapped out to whole
//! pixels, cut to its clip snapped to pixels by [`snap_clip`]) go into two fixed arrays of
//! [`MAX_DAMAGE_INSTANCES`] entries, made once. The next frame's instance at the same draw
//! position is compared with the stored hash as it is hashed. The position is the whole
//! identity: an instance that moves in the draw order, a layer that splits, and two instances
//! that swap all change the hash at the positions they touch, so the order pixels are drawn
//! in is part of what is compared.
//!
//! **Who feeds the walk.** The instance packer in `pack/mod.rs` does, while it writes the
//! frame's instances into the ring: [`walk_scene`] hands each instance in draw order to an
//! [`InstanceSink`], which writes it at its kind's next slot and gives it to a [`FrameWalk`].
//! No instance is built twice for the hash. With no tracker given (the partial redraw stage
//! off) the packer does not call into this module and nothing is hashed. In a skip run the
//! packer writes a plain frame kind by kind, as with the stage off ([`DamageTracker::skips_next`]),
//! and the other packers give the walk no instance work: every frame still begins and finishes
//! on the tracker, so it stays pending, commits and joins the history as full damage. [`DamageTracker::track`]
//! feeds the same walk from a scene directly, as the reference renderer's simulated swapchain does.
//!
//! **The frame's damage** is the union of the old and the new extents of the instances whose
//! hash differs, in at most [`MAX_DAMAGE_RECTS`] rectangles. A ninth rectangle merges into the
//! one it enlarges least, and a rectangle inside another is dropped, so the union only
//! grows: the rectangles always hold every changed pixel.
//!
//! **Whole frames.** A frame whose own damage passes [`MAX_DAMAGE_PERCENT`] of the surface
//! during the walk adds no more rectangles for the rest of the frame (the frame is full damage
//! for every image, and a region cut short would not hold every changed pixel), but its
//! remaining instances are still hashed and stored, so the next frame has a baseline. After
//! [`skip::MIN_WHOLE_FRAMES_TO_SKIP`] such frames in a row the tracker stops hashing for a run
//! of frames (`skip.rs`): each frame of the run is full damage, the frame after it hashes with
//! nothing to compare against, and a probe (frames hashed until one is compared, at least two)
//! decides whether the run goes on. A run counts frames, not time: the backend ends it with
//! [`DamageTracker::end_skip`] when a frame starts after a rest, so the longest a small change
//! waits for partial redraw is the rest of a run and its probe when frames keep coming, and
//! nothing after a rest.
//!
//! **A frame's region for an image.** The history holds the damage of the last
//! [`MAX_DAMAGE_FRAMES`] frames, this one included. An image holds the frame it was last drawn
//! with (a frame number [`DamageTracker::commit`] gave), so it redraws the union of the damage
//! of every frame since ([`DamageTracker::region_for_image`]): a spinner that moved three
//! frames ago still shows its old position on an image drawn four frames ago.
//!
//! **Full damage** ([`Damage::Full`]) is the answer to everything the rules do not prove:
//!
//! - the first frame, and the frame after a new swapchain ([`DamageTracker::new_swapchain`]),
//!   a purge ([`DamageTracker::purge`]), a frame that failed ([`DamageTracker::frame_failed`])
//!   or a frame that was hashed and neither committed nor failed (it may never have been
//!   drawn);
//! - a surface with a side of no pixel or of more than [`MAX_DAMAGE_SURFACE_PX`] (no hash is
//!   stored for it, so the frame after it is full damage too);
//! - a new surface size, a new clear colour, and an atlas upload in the frame
//!   ([`FrameFacts`]): a glyph's pixels changed under an instance whose bytes did not. A
//!   picture upload is not one: each picture carries its slot's generation in its bytes and is
//!   hashed with its slot, so an upload damages only the pictures of its slot;
//! - a frame of more than [`MAX_DAMAGE_INSTANCES`] instances (no hash is stored for it, so the
//!   frame after it is full damage too);
//! - a frame in a skip run, which is not hashed (so the frame after it is full damage too), and
//!   a frame whose own damage passes [`MAX_DAMAGE_PERCENT`];
//! - a changed instance count with a difference before its end: the draw positions after it
//!   shifted and the comparison says nothing about them. A count that changes with no earlier
//!   difference is a tail added or removed, and its instances' extents are the damage;
//! - an image that was never drawn, one last drawn more than [`MAX_DAMAGE_FRAMES`] frames ago,
//!   and every image of a swapchain of more than [`MAX_DAMAGE_FRAMES`] images
//!   ([`DamageTracker::new_swapchain`] says so once, for the caller's warning);
//! - an image's region whose bounding box passes [`MAX_DAMAGE_PERCENT`] of the surface: the
//!   render area of a `LOAD` pass is that box, and a `LOAD` pass that large probably costs
//!   more than a clear (an inference, not measured).
//!
//! An instance with a NaN in its bounds or its clip has the whole surface as its extent.
//!
//! **A failed frame** (acquire out of date, a failed submit, an image released unpresented)
//! calls [`DamageTracker::frame_failed`] instead of [`DamageTracker::commit`]. It takes no
//! frame number and adds nothing to the history; the hashes it overwrote are marked unusable,
//! so the next frame is full damage and no image is ever compared against a frame it did not
//! get.
//!
//! **Memory.** The arrays are `MAX_DAMAGE_INSTANCES` hashes (128 KiB) and as many extents
//! of four `u16` (128 KiB), 256 KiB in all, allocated once when the tracker is made; the `u16`
//! holds because a surface side is at most [`MAX_DAMAGE_SURFACE_PX`]. They hold geometry and
//! colours, never pixels. A new swapchain, a purge and the tracker's drop overwrite them with
//! zeros.
//!
//! **A stated limit.** The hash detects a change; it protects nothing. Two different instances
//! can have the same 64-bit hash. If one does at a position that did not change otherwise, the
//! frame shows the old pixels there until the next change at that position.
//!
//! Every step is pure and allocates nothing after the tracker is made. The module is
//! platform-neutral, so a Metal backend can use it.

use bytemuck::{Pod, bytes_of};

use crate::backend::{TextureSlot, TextureUpload};
use crate::clip::{PixelRect, snap_clip};
use crate::color::Rgba;
use crate::draw_plan::GlassForm;
use crate::geometry::{Rect, Size};
use crate::hash::{fnv1a_64, fnv1a_64_from};
use crate::instances::PictureInstance;
use crate::instances::{GlassInstance, QuadInstance, glass_fallback_of};
use crate::scene::{
    Bounds, Clipped, Kind, LINE_FEATHER_PAD, Line, Scene, Shadow, line_half_width, shadow_extent,
};

pub(crate) mod skip;

use self::skip::SkipState;

/// The most instances one frame may hold and still have its damage computed: the size of the
/// hash and extent arrays. A frame with more is full damage.
pub(crate) const MAX_DAMAGE_INSTANCES: usize = 16_384;

/// The most rectangles one region holds: a ninth merges into the nearest.
pub(crate) const MAX_DAMAGE_RECTS: usize = 8;

/// The most frames, this one included, an image may be behind and still redraw only a region;
/// the length of the history. Every image's region on a swapchain of more images than this is
/// full damage.
pub(crate) const MAX_DAMAGE_FRAMES: usize = 8;

/// The share of the surface, in percent, the bounding box of an image's region may cover
/// before that region is full damage. A frame's own damage is full damage once its box passes
/// it during the walk.
pub(crate) const MAX_DAMAGE_PERCENT: u64 = 50;

/// The longest side of a surface, in pixels, whose damage is computed: the largest surface
/// this crate targets. It is what lets an extent be stored as four `u16`. A larger surface is
/// full damage.
pub(crate) const MAX_DAMAGE_SURFACE_PX: u32 = 16_384;

/// Whether `uploads` holds a glyph atlas's step: the fact [`FrameFacts::atlas_uploaded`] states.
/// A picture step is not one: the pictures of its slot carry the slot's new generation in their
/// bytes, so the hash finds them and no other instance.
pub(crate) fn atlas_uploaded(uploads: &[TextureUpload]) -> bool {
    uploads.iter().any(|upload| upload.atlas().is_some())
}

/// What the caller knows about a frame besides its instances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameFacts {
    /// The surface's size in physical pixels.
    pub surface: Size,
    /// The colour the surface is cleared to.
    pub clear: Rgba,
    /// Whether an atlas upload is part of this frame.
    pub atlas_uploaded: bool,
}

/// A set of at most [`MAX_DAMAGE_RECTS`] pixel rectangles: the pixels a frame may have
/// changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    rects: [PixelRect; MAX_DAMAGE_RECTS],
    len: usize,
}

impl Region {
    /// No pixel.
    pub(crate) const EMPTY: Self = Self {
        rects: [PixelRect::EMPTY; MAX_DAMAGE_RECTS],
        len: 0,
    };

    /// The rectangles, none empty.
    pub(crate) fn rects(&self) -> &[PixelRect] {
        &self.rects[..self.len]
    }

    /// The smallest rectangle that holds every rectangle; [`PixelRect::EMPTY`] for none.
    pub(crate) fn bounds(&self) -> PixelRect {
        self.rects()
            .iter()
            .copied()
            .reduce(|a, b| bounding(&a, &b))
            .unwrap_or(PixelRect::EMPTY)
    }

    /// Adds `rect`. An empty one and one inside a rectangle already held change nothing; with
    /// the region full, `rect` merges into the rectangle it enlarges least (the first of
    /// equals), which then holds both.
    pub(crate) fn add(&mut self, rect: PixelRect) {
        if is_empty(&rect) || self.rects().iter().any(|held| contains(held, &rect)) {
            return;
        }
        if self.len < MAX_DAMAGE_RECTS {
            self.rects[self.len] = rect;
            self.len += 1;
            return;
        }
        let growth = |held: &PixelRect| area(&bounding(held, &rect)) - area(held);
        let nearest = (0..self.len).min_by_key(|&i| growth(&self.rects[i]));
        if let Some(i) = nearest {
            self.rects[i] = bounding(&self.rects[i], &rect);
        }
    }

    /// Adds every rectangle of `other`.
    fn merge(&mut self, other: &Self) {
        for rect in other.rects() {
            self.add(*rect);
        }
    }
}

/// What a frame changes, or what an image redraws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Damage {
    /// Everything: the answer wherever the rules do not prove a smaller one.
    Full,
    /// Only these pixels (possibly none).
    Region(Region),
}

/// The hashes and extents of the last frame, the history, and the rules that turn them into
/// [`Damage`]. The module doc has the rules.
///
/// One frame is `track` (or [`DamageTracker::begin`] and its [`FrameWalk`]), then
/// [`DamageTracker::region_for_image`] for the acquired image, then [`DamageTracker::commit`]
/// when the frame is presented or [`DamageTracker::frame_failed`] when it is not.
pub(crate) struct DamageTracker {
    hashes: Box<[u64]>,
    /// Each instance's extent as `[x, y, w, h]`, which fits `u16` because a surface side is at
    /// most [`MAX_DAMAGE_SURFACE_PX`].
    extents: Box<[[u16; 4]]>,
    /// The instances the arrays hold.
    count: usize,
    /// Whether the arrays hold the last frame that was hashed: false at the start and after a
    /// new swapchain, a purge, a failed, an over-long or a skipped (unhashed) frame.
    known: bool,
    surface: Size,
    clear: Rgba,
    /// The frames committed so far; the next is `committed + 1`, and frame numbers start at 1.
    committed: u64,
    /// Frame `n`'s damage is at `n % MAX_DAMAGE_FRAMES`. The frame being drawn is written
    /// here before it is committed: the history that is read never reaches back to its slot's
    /// previous frame.
    history: [Damage; MAX_DAMAGE_FRAMES],
    /// Whether a frame was hashed and is neither committed nor failed.
    pending: bool,
    /// Whether the swapchain has more images than the history reaches back.
    history_short: bool,
    /// Where the tracker is in a run of whole frames, which it stops hashing.
    skip: SkipState,
}

impl DamageTracker {
    /// A tracker that has seen no frame: its first frame is full damage.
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

    /// Whether the frame about to begin with `facts` is not hashed: the tracker is in a skip run
    /// on the same surface. The packer reads it before it packs, to write a plain frame kind by
    /// kind; [`Self::begin`] makes the same decision, so the two cannot disagree.
    pub(crate) fn skips_next(&self, facts: &FrameFacts) -> bool {
        facts.surface == self.surface && self.skip.is_skipping()
    }

    /// Hashes `scene`, each glass surface as its fallback quad, and returns this frame's own damage,
    /// the one an incremental present passes. The frame is pending until [`Self::commit`] or [`Self::frame_failed`].
    pub(crate) fn track(&mut self, scene: &Scene, facts: FrameFacts) -> Damage {
        let total = scene.instance_counts().iter().sum();
        let mut walk = self.begin(facts, total);
        walk_scene(&mut walk, scene, GlassForm::Fallback);
        walk.finish()
    }

    /// Starts a frame of `instance_count` instances; the caller gives each one to the
    /// returned walk in draw order, then calls [`FrameWalk::finish`]. A frame that is begun
    /// and never finished leaves the tracker with nothing to compare against.
    pub(crate) fn begin(&mut self, facts: FrameFacts, instance_count: usize) -> FrameWalk<'_> {
        if self.pending {
            // An earlier frame was hashed and never committed or failed: it may not have been
            // drawn, so its hashes cannot be trusted.
            self.known = false;
            self.pending = false;
        }
        let side_ok = |side: u32| (1..=MAX_DAMAGE_SURFACE_PX).contains(&side);
        if facts.surface != self.surface {
            // A new surface is a new picture: hash it from its first frame.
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

    /// The region the image last drawn with frame `last_drawn` (`None` if never) must redraw
    /// to show the pending frame: the union of the damage of every frame since, up to this
    /// one. Full damage for an image that is too far behind, a history that is too short for
    /// the swapchain, a union past [`MAX_DAMAGE_PERCENT`], a frame number never committed,
    /// and no pending frame.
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
        if self.passes_percent(&union) {
            Damage::Full
        } else {
            Damage::Region(union)
        }
    }

    /// Ends a skip run: the next frame is hashed. The backend calls it when a frame follows a
    /// rest, because a run counts frames and the screen was still while it was not counting. It
    /// changes no history, and the frame after an unhashed frame is full damage as always.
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

    /// The pending frame was drawn and presented: it joins the history. Returns its frame
    /// number, which the image it was drawn into keeps; `None` when no frame is pending.
    pub(crate) fn commit(&mut self) -> Option<u64> {
        if !self.pending {
            return None;
        }
        self.pending = false;
        self.committed += 1;
        Some(self.committed)
    }

    /// The pending frame's own damage: what changed against the frame hashed before it, which is
    /// the last frame presented (a frame that was not presented makes this one full damage). It
    /// is not the union [`Self::region_for_image`] gives an image. `None` when no frame is
    /// pending.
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

    /// Puts what `grow` makes of the pending frame's own damage in its place: more pixels change than the
    /// instances say where a surface shows what lies under it. The frames that follow then redraw them on
    /// the images this one is not drawn into, and [`Self::region_for_image`] holds the union to
    /// [`MAX_DAMAGE_PERCENT`] with them in it. Nothing when no frame is pending.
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

    /// The pending frame was not presented. The history and the frame count stay as they were
    /// and the next frame is full damage.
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

    /// A swapchain was made: every image is new. The next frame is full damage and the hashes
    /// are wiped. Returns true when the swapchain has more images than the history reaches
    /// back, so every image's region on it is full damage; the caller counts one
    /// `DamageHistoryShort` warning for it.
    pub(crate) fn new_swapchain(&mut self, image_count: usize) -> bool {
        self.forget();
        self.history_short = image_count > MAX_DAMAGE_FRAMES;
        self.history_short
    }

    /// The screen's content must not stay in memory: wipes the hashes and extents. The next
    /// frame is full damage.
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

    /// Whether `region`'s bounding box covers more than [`MAX_DAMAGE_PERCENT`] of the surface.
    fn passes_percent(&self, region: &Region) -> bool {
        exceeds_percent(&region.bounds(), self.surface)
    }

    /// The frames committed so far.
    #[cfg(test)]
    pub(crate) fn committed(&self) -> u64 {
        self.committed
    }

    /// The hashes of the last frame's instances, in draw order.
    #[cfg(test)]
    pub(crate) fn hashes(&self) -> &[u64] {
        &self.hashes[..self.count]
    }

    /// Whether the arrays hold anything but zeros.
    #[cfg(test)]
    pub(crate) fn holds_geometry(&self) -> bool {
        self.hashes.iter().any(|h| *h != 0) || self.extents.iter().any(|e| *e != [0; 4])
    }
}

impl Drop for DamageTracker {
    /// The arrays tell where text was on the screen, so they are wiped before they are freed.
    fn drop(&mut self) {
        self.forget();
    }
}

#[cfg(test)]
thread_local! {
    /// How many times this thread's trackers wiped themselves, for the test of the wipe on drop.
    static FORGETS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times a tracker on this thread has wiped itself.
#[cfg(test)]
pub(crate) fn forgets() -> usize {
    FORGETS.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    /// How many instances this thread has hashed, for the tests of "off means no hash".
    static HASHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many instances this thread has hashed.
#[cfg(test)]
pub(crate) fn hash_calls() -> usize {
    HASHES.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    /// Whether this thread's hashes are [`stub_hash`], for the timing measurement that separates
    /// the hash from the rest of the walk.
    static STUB_HASH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Turns the cheap stand-in hash on or off for this thread.
#[cfg(test)]
pub(crate) fn set_stub_hash(on: bool) {
    STUB_HASH.with(|stub| stub.set(on));
}

/// A stand-in for [`hash_instance`] that reads the first 16 bytes only (a rectangle's origin and
/// size in every kind), so a moved instance still differs. For the timing measurement only.
#[cfg(test)]
fn stub_hash(kind: Kind, instance: &[u8]) -> u64 {
    let word = |at: usize| {
        let bytes: [u8; 8] = instance[at..at + 8].try_into().unwrap_or([0; 8]);
        u64::from_ne_bytes(bytes)
    };
    word(0) ^ word(8).rotate_left(7) ^ kind as u64
}

/// One frame's instances, given in draw order by [`FrameWalk::instance`] and closed by
/// [`FrameWalk::finish`]. It compares each with the previous frame's instance at the same
/// position and stores it in its place.
pub(crate) struct FrameWalk<'a> {
    tracker: &'a mut DamageTracker,
    surface: Size,
    /// The instance count the caller said the frame has.
    total: usize,
    /// The instances the previous frame had.
    old_count: usize,
    /// Whether to compare with the previous frame; false for a frame that is full damage.
    compare: bool,
    /// Whether the frame is not hashed: too many instances, a surface past
    /// [`MAX_DAMAGE_SURFACE_PX`] or with no pixel, or a frame in a skip run.
    skipped: bool,
    /// The draw position of the next instance.
    index: usize,
    region: Region,
    /// The bounding box of everything added to `region`, kept as it grows so the frame can tell
    /// without a scan that its damage passed [`MAX_DAMAGE_PERCENT`].
    bounds: PixelRect,
    /// Whether the frame's damage passed [`MAX_DAMAGE_PERCENT`]: the rest of the frame adds
    /// nothing to `region` (it only hashes) and the frame ends as full damage. A region cut short
    /// would not hold every changed pixel, so it is never passed on.
    saturated: bool,
    /// Whether an instance at a position both frames have differs.
    differs: bool,
}

/// Takes a frame's instances one at a time in draw order, as [`walk_scene`] gives them. A
/// [`FrameWalk`] hashes them; the packer in `pack/mod.rs` writes each into the ring and then
/// passes it on to a walk, so the instance is built once for both.
pub(crate) trait InstanceSink {
    /// The next instance in draw order: its `kind`, the struct the GPU reads, the `clip` it
    /// was pushed under and the area its pixels can reach (`None` for a NaN in it, which
    /// makes its extent the whole surface).
    fn instance<T: Pod>(&mut self, kind: Kind, instance: &T, clip: Rect, reach: Option<Bounds>);

    /// The next instance in draw order when it is a surface drawn as glass.
    fn placed_glass(&mut self, surface: &PlacedGlass, clip: Rect, reach: Option<Bounds>);

    /// The next instance in draw order when it is a picture, with the slot its texels come from,
    /// which the instance does not hold. Required, so that no sink drops the slot unseen.
    fn picture(
        &mut self,
        instance: &PictureInstance,
        slot: TextureSlot,
        clip: Rect,
        reach: Option<Bounds>,
    );
}

/// A glass surface that is drawn as glass.
pub(crate) struct PlacedGlass {
    /// Its slot in the ring's placed array.
    pub(crate) slot: u32,
    /// What the main pass draws, with its place in the backdrop target.
    pub(crate) instance: GlassInstance,
    /// What a later glass layer's backdrop draws of it: its fallback quad.
    pub(crate) fallback: QuadInstance,
    /// Its reach, which its pixels follow and its instance does not always show.
    pub(crate) reach: PixelRect,
}

impl InstanceSink for FrameWalk<'_> {
    fn instance<T: Pod>(&mut self, kind: Kind, instance: &T, clip: Rect, reach: Option<Bounds>) {
        self.record(|| hash_instance(kind, bytes_of(instance)), clip, reach);
    }

    /// The hash is the placed instance's: its bytes hold the tint, the blur's place and every other
    /// value the glass shows, so a change of one is damage. The reach of its reads is folded in: a blur
    /// past the last rung of the ladder widens it and changes no byte.
    fn placed_glass(&mut self, surface: &PlacedGlass, clip: Rect, reach: Option<Bounds>) {
        let hash = || {
            let bytes = hash_instance(Kind::Glass, bytes_of(&surface.instance));
            let PixelRect { x, y, w, h } = surface.reach;
            fnv1a_64_from(bytes, bytes_of(&[x, y, w, h]))
        };
        self.record(hash, clip, reach);
    }

    /// The hash is the instance's, whose bytes hold its slot's generation, with the slot folded
    /// in: an upload into the slot, or a move to another slot, damages the picture and no other
    /// instance.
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
    /// Records the next instance in draw order: its hash, made by `hash` only when the walk keeps
    /// it, and its extent, compared with the previous frame's when the walk compares.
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

    /// Adds to the damage what the instance at `position` changes against the previous frame.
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

    /// Adds `rect` to the frame's region, and notes when the region's bounding box passes
    /// [`MAX_DAMAGE_PERCENT`] of the surface.
    fn damage_rect(&mut self, rect: PixelRect) {
        self.region.add(rect);
        if is_empty(&rect) {
            return;
        }
        self.bounds = if is_empty(&self.bounds) {
            rect
        } else {
            bounding(&self.bounds, &rect)
        };
        self.saturated = exceeds_percent(&self.bounds, self.surface);
    }

    /// Closes the frame and returns its damage. The frame is pending afterwards.
    pub(crate) fn finish(mut self) -> Damage {
        let counted = self.index == self.total && !self.skipped;
        // A changed count with an earlier difference shifted every position after it.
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

/// Where an instance drawn under `clip` with `reach` changes pixels on a surface of `surface`:
/// `reach` snapped out to whole pixels and cut to the clip snapped to pixels; the whole surface
/// for a NaN in the clip or no reach (a NaN in the instance).
pub(crate) fn clipped_extent(clip: Rect, reach: Option<Bounds>, surface: Size) -> PixelRect {
    let nan_clip = clip.to_array().iter().any(|v| v.is_nan());
    match reach {
        Some(reach) if !nan_clip => extent_of(reach, &snap_clip(clip.to_array(), surface), surface),
        _ => whole(surface),
    }
}

/// Whether `bounds` covers more than [`MAX_DAMAGE_PERCENT`] of a surface of `surface` pixels.
fn exceeds_percent(bounds: &PixelRect, surface: Size) -> bool {
    let surface = u64::from(surface.w) * u64::from(surface.h);
    area(bounds) * 100 > surface * MAX_DAMAGE_PERCENT
}

fn history_slot(frame: u64) -> usize {
    (frame % MAX_DAMAGE_FRAMES as u64) as usize
}

/// Hands every instance of `scene` to `walk` in draw order, each glass surface as `glass` draws it.
pub(crate) fn walk_scene(walk: &mut impl InstanceSink, scene: &Scene, glass: GlassForm<'_>) {
    // One cursor for each kind: a kind's batches are consecutive runs of its array.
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
                // The walk gives what a surface is drawn as. The damage of one drawn as its fallback
                // is that quad's, so a change of the tint, blur, lens, saturation, lift or highlight
                // alone is none.
                Kind::Glass => {
                    let c = &scene.glass[i];
                    let (fallback, reach) = (glass_fallback_of(c), rect_reach(c.item.bounds));
                    let Some((slot, _)) = glass.placed(i) else {
                        give(walk, Kind::Glass, Some(fallback), c, reach);
                        continue;
                    };
                    // The slots rise with the surfaces; one between is a surface that turned to its
                    // fallback after the plan gave it a layer.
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

/// Gives `walk` one instance; a cursor that ran dry gives nothing, and the walk then counts
/// fewer instances than the scene has and ends as full damage.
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

/// The hash of one instance: its kind's tag and its bytes. The tag matters because two kinds
/// can have the same size (`ShadowInstance` and `GlyphInstance` are both 64 bytes). The instance
/// holds its clip, and a new surface size is full damage, so the clip snapped to pixels would add
/// nothing to compare.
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

/// A rectangle's reach: its edges ordered, as the rasteriser covers a negative size.
pub(crate) fn rect_reach(r: Rect) -> Option<Bounds> {
    if r.to_array().iter().any(|v| v.is_nan()) {
        return None;
    }
    Some(Bounds::covered(r))
}

/// A shadow's reach: its bounds grown by the blur.
pub(crate) fn shadow_reach(s: &Shadow) -> Option<Bounds> {
    if s.blur.is_nan() {
        return None;
    }
    rect_reach(shadow_extent(s))
}

/// A line's reach: the box of its rotated quad, the segment's box grown by the half-width
/// and the feather pad along each axis of the quad's turn.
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

/// `reach` snapped out to whole pixels, on the surface and inside `clip`.
pub(crate) fn extent_of(reach: Bounds, clip: &PixelRect, surface: Size) -> PixelRect {
    if reach.is_empty() {
        return PixelRect::EMPTY;
    }
    let (x0, x1) = span_out(reach.x0, reach.x1, surface.w);
    let (y0, y1) = span_out(reach.y0, reach.y1, surface.h);
    intersection(
        &PixelRect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        },
        clip,
    )
}

/// The columns (or rows) from the floor of `low` to the ceiling of `high`, held in `0..=limit`.
fn span_out(low: f32, high: f32, limit: u32) -> (u32, u32) {
    // A float to integer `as` saturates, so an infinite edge lands on the limit.
    let edge = |v: f32| (v.clamp(0.0, limit as f32) as u32).min(limit);
    (edge(low.floor()), edge(high.ceil()))
}

/// The whole surface.
fn whole(surface: Size) -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        w: surface.w,
        h: surface.h,
    }
}

/// `r` as four `u16`. A rectangle of a surface within [`MAX_DAMAGE_SURFACE_PX`] fits; the
/// saturation only guards a caller that skipped that bound.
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

fn is_empty(r: &PixelRect) -> bool {
    r.w == 0 || r.h == 0
}

fn area(r: &PixelRect) -> u64 {
    u64::from(r.w) * u64::from(r.h)
}

/// Whether `outer` holds every pixel of `inner`.
fn contains(outer: &PixelRect, inner: &PixelRect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h
}

/// The smallest rectangle that holds both.
fn bounding(a: &PixelRect, b: &PixelRect) -> PixelRect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    PixelRect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// The pixels both hold; [`PixelRect::EMPTY`] for none.
fn intersection(a: &PixelRect, b: &PixelRect) -> PixelRect {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    if x1 <= x0 || y1 <= y0 {
        return PixelRect::EMPTY;
    }
    PixelRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
}

#[cfg(test)]
mod tests;
