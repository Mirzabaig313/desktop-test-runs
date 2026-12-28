//! Packs a frame's instances into the ring buffer.
//!
//! The ring has one region per frame in flight, so the CPU never writes what the GPU may be
//! reading. The packer also hashes each instance for the damage tracker, and cuts opaque quads for
//! the opaque path (`opaque`).

use std::mem::size_of;
use std::ops::Range;

use bytemuck::Pod;

use crate::backend::TextureSlot;
use crate::damage::{
    Damage, DamageTracker, FrameFacts, FrameWalk, InstanceSink, PlacedGlass, walk_scene,
};
use crate::draw_plan::GlassForm;
use crate::geometry::{Rect, Size};
use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, OpaqueInstance,
    PLACED_GLASS_SEQUENCE, PictureInstance, QuadInstance, ShadowInstance, glass_fallback_of,
    sequence_offset,
};
use crate::pipelines::{GLASS_LAYOUT, QUAD_LAYOUT};
use crate::scene::{Bounds, Kind, Scene, kind_index};

use self::opaque::{FrameOrdering, Run, Sequencer, Splitter};

/// Every stride is a multiple of 16.
const INSTANCE_ALIGN: u64 = 16;

/// The number of instance arrays: one per [`Kind`] in order, then [`OPAQUE_ARRAY`] and
/// [`PLACED_GLASS_ARRAY`]. The glass array holds the fallback quad of every surface. Later
/// backdrops draw it even for a surface that the main pass draws as glass.
pub(crate) const ARRAYS: usize = crate::scene::INSTANCE_KINDS + 2;

/// The interiors of split quads. Empty unless the frame is packed by [`pack_split`].
pub(crate) const OPAQUE_ARRAY: usize = crate::scene::INSTANCE_KINDS;

/// The surfaces drawn as glass. Empty unless the frame's [`GlassForm`] runs the glass pass.
pub(crate) const PLACED_GLASS_ARRAY: usize = crate::scene::INSTANCE_KINDS + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ring {
    capacity: u64,
    frames: u32,
}

impl Ring {
    pub(crate) const fn new(capacity: u64, frames: u32) -> Self {
        Self { capacity, frames }
    }

    /// The bytes of each frame's region.
    pub(crate) fn frame_bytes(&self) -> u64 {
        self.capacity
            .checked_div(u64::from(self.frames))
            .unwrap_or(0)
    }

    /// The place of `bytes` bytes at the start of `frame_index`'s region, aligned to `align`, a
    /// power of two. `None` when they do not fit or the index is out of range.
    pub(crate) fn slice(&self, frame_index: u32, bytes: u64, align: u64) -> Option<Range<u64>> {
        if frame_index >= self.frames {
            return None;
        }
        let base = self.frame_bytes() * u64::from(frame_index);
        let end_of_frame = base + self.frame_bytes();
        let start = base.checked_next_multiple_of(align.max(1))?;
        let end = start.checked_add(bytes)?;
        (end <= end_of_frame).then_some(start..end)
    }

    /// What is left of `frame_index`'s region after `after` (see [`packed_end`]), or `None`. The
    /// lab's opaque check packs its own frames there. No submission reads that part: a frame under
    /// the check draws no glass backdrop, the only thing that could read past the arrays.
    #[cfg(any(test, feature = "lab"))]
    #[cfg_attr(
        all(not(test), target_os = "ios"),
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) fn tail(&self, frame_index: u32, after: u64) -> Option<Range<u64>> {
        if frame_index >= self.frames {
            return None;
        }
        let base = self.frame_bytes() * u64::from(frame_index);
        let end = base + self.frame_bytes();
        let start = after.max(base).checked_next_multiple_of(INSTANCE_ALIGN)?;
        (start < end).then_some(start..end)
    }
}

/// Where the last of `arrays` ends, or 0 when nothing was packed.
#[cfg(any(test, feature = "lab"))]
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn packed_end(arrays: &[(u64, u32); ARRAYS]) -> u64 {
    arrays
        .iter()
        .zip(STRIDES)
        .map(|(&(start, count), stride)| start + u64::from(count) * stride)
        .max()
        .unwrap_or(0)
}

/// How many instances of each array fit in `budget` bytes, filling the arrays in order. `wants` is
/// `(count, stride)` per array.
pub(crate) fn fit<const N: usize>(budget: u64, wants: [(u32, u64); N]) -> [u32; N] {
    let mut left = budget;
    wants.map(|(count, stride)| {
        let n = u64::from(count).min(left.checked_div(stride).unwrap_or(0));
        left -= n * stride;
        // `n <= count`, which is a `u32`.
        n as u32
    })
}

/// `count` whole instances in the ring, from index `first` of one of the scene's lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SceneArray {
    /// The byte offset of the first.
    pub(crate) start: u64,
    pub(crate) first: u32,
    pub(crate) count: u32,
}

impl SceneArray {
    /// The quad array of a frame that is not split.
    fn quads_of(starts: [u64; ARRAYS], counts: [u32; ARRAYS]) -> SceneArray {
        let quads = kind_index(Kind::Quad);
        SceneArray {
            start: starts[quads],
            first: 0,
            count: counts[quads],
        }
    }

    /// The byte offset of the scene's quad `index`, if the array holds it.
    fn quad_slot(self, index: u32) -> Option<u64> {
        let slot = index.checked_sub(self.first)?;
        let offset = u64::from(slot) * STRIDES[kind_index(Kind::Quad)];
        (slot < self.count).then_some(self.start + offset)
    }
}

/// Where a frame's instances went in the ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Packed {
    /// `(byte offset, count)` per array.
    pub(crate) arrays: [(u64, u32); ARRAYS],
    /// The uncut quads that glass backdrops draw: the quad array itself, or in a split frame a copy
    /// after the arrays.
    pub(crate) whole_quads: SceneArray,
    /// Whether instances were dropped because the frame's region is full.
    pub(crate) dropped: bool,
    /// `None` when no tracker was given.
    pub(crate) damage: Option<Damage>,
    /// Whether the instances carry paint-order numbers (see [`opaque::Sequencer`]).
    pub(crate) sequenced: bool,
    /// Whether the quads were cut by [`pack_split`].
    pub(crate) split: bool,
    /// Whether [`pack_split`] left the frame uncut because the pieces did not fit.
    pub(crate) split_skipped: bool,
}

/// The damage tracker, and what it needs to know about the frame.
pub(crate) type Tracking<'a> = (&'a mut DamageTracker, FrameFacts);

/// The size of an instance, per array.
const STRIDES: [u64; ARRAYS] = [
    size_of::<ShadowInstance>() as u64,
    // A glass surface's fallback.
    size_of::<QuadInstance>() as u64,
    size_of::<QuadInstance>() as u64,
    size_of::<PictureInstance>() as u64,
    size_of::<LineInstance>() as u64,
    size_of::<GlyphInstance>() as u64,
    size_of::<ColorGlyphInstance>() as u64,
    size_of::<OpaqueInstance>() as u64,
    size_of::<GlassInstance>() as u64,
];

// The pipelines that draw these arrays step by their layout's stride.
const _: () = assert!(STRIDES[Kind::Glass.index()] == QUAD_LAYOUT.stride as u64);
const _: () = assert!(STRIDES[PLACED_GLASS_ARRAY] == GLASS_LAYOUT.stride as u64);

/// How many instances of each array the frame has, with `opaque` interiors.
fn wanted_counts(scene: &Scene, opaque: u32, glass: GlassForm<'_>) -> [u32; ARRAYS] {
    let counts = scene
        .instance_counts()
        .map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    std::array::from_fn(|k| match k {
        OPAQUE_ARRAY => opaque,
        PLACED_GLASS_ARRAY => glass.placed_count(),
        k => counts[k],
    })
}

/// How many of `wants` fit in a frame's region.
fn kept_counts(ring: &Ring, wants: [u32; ARRAYS]) -> [u32; ARRAYS] {
    fit(
        ring.frame_bytes(),
        std::array::from_fn(|i| (wants[i], STRIDES[i])),
    )
}

/// [`wanted_counts`] and [`kept_counts`] of a frame that is not split.
fn wanted_and_kept(
    ring: &Ring,
    scene: &Scene,
    glass: GlassForm<'_>,
) -> ([u32; ARRAYS], [u32; ARRAYS]) {
    let wants = wanted_counts(scene, 0, glass);
    (wants, kept_counts(ring, wants))
}

/// How many of the scene's lines a frame's region keeps.
#[cfg_attr(
    all(not(test), target_os = "ios"),
    expect(
        dead_code,
        reason = "on iOS the Vulkan backend, its only caller, is not built"
    )
)]
pub(crate) fn kept_line_count(ring: &Ring, scene: &Scene) -> u32 {
    wanted_and_kept(ring, scene, GlassForm::Fallback).1[kind_index(Kind::Line)]
}

/// The bytes of all instances of a frame, whether or not a ring has room for them. The Metal backend
/// sizes its buffers by it.
#[cfg(target_vendor = "apple")]
pub(crate) fn wanted_bytes(scene: &Scene, glass: GlassForm<'_>) -> u64 {
    arrays_bytes(&wanted_counts(scene, 0, glass))
}

/// Packs without damage tracking. See [`pack_with`].
pub(crate) fn pack_instances(
    ring: &Ring,
    frame: u32,
    scene: &Scene,
    glass: GlassForm<'_>,
    write: impl FnMut(u64, &[u8]),
) -> Packed {
    pack_with(ring, frame, (scene, glass), None, write)
}

/// Writes the scene's instances into the region of `frame`, one at a time through `write(offset,
/// bytes)`. What does not fit is dropped from the end ([`fit`]).
///
/// With `tracking` the instances are written in draw order and hashed on the way. Without it, in a
/// skip run ([`DamageTracker::skips_next`]) and when instances are dropped they are written kind by
/// kind and not hashed. The bytes and offsets are the same. An unhashed frame has full damage, and
/// so has the next one.
pub(crate) fn pack_with(
    ring: &Ring,
    frame: u32,
    (scene, glass): (&Scene, GlassForm<'_>),
    tracking: Option<Tracking<'_>>,
    mut write: impl FnMut(u64, &[u8]),
) -> Packed {
    let (wants, counts) = wanted_and_kept(ring, scene, glass);
    let Some(range) = ring.slice(frame, arrays_bytes(&counts), INSTANCE_ALIGN) else {
        let damage = tracking.map(|tracking| unhashed_frame(scene, tracking));
        return Packed {
            arrays: [(0, 0); ARRAYS],
            whole_quads: SceneArray::default(),
            dropped: true,
            damage,
            sequenced: false,
            split: false,
            split_skipped: false,
        };
    };
    let starts = array_starts(range.start, &counts);
    let skipped = tracking
        .as_ref()
        .is_some_and(|(tracker, facts)| tracker.skips_next(facts));
    let damage = match tracking {
        Some((tracker, facts)) if counts == wants && !skipped => {
            let instances = scene.instance_counts().iter().sum();
            let walk = Some(tracker.begin(facts, instances));
            pack_in_draw_order((scene, glass), walk, None, None, starts, &mut write)
        }
        Some(tracking) => {
            put_by_kind((scene, glass), starts, counts, &mut write);
            Some(unhashed_frame(scene, tracking))
        }
        None => {
            put_by_kind((scene, glass), starts, counts, &mut write);
            None
        }
    };
    Packed {
        arrays: std::array::from_fn(|k| (starts[k], counts[k])),
        whole_quads: SceneArray::quads_of(starts, counts),
        dropped: counts != wants,
        damage,
        sequenced: false,
        split: false,
        split_skipped: false,
    }
}

fn arrays_bytes(counts: &[u32; ARRAYS]) -> u64 {
    (0..ARRAYS).map(|k| u64::from(counts[k]) * STRIDES[k]).sum()
}

/// The byte offset of each array when they follow one another from `first`.
fn array_starts(first: u64, counts: &[u32; ARRAYS]) -> [u64; ARRAYS] {
    let mut next = first;
    std::array::from_fn(|k| {
        let start = next;
        next += u64::from(counts[k]) * STRIDES[k];
        start
    })
}

/// Ends the tracker's frame without instances, which gives full damage for it and the next one.
fn unhashed_frame(scene: &Scene, (tracker, facts): Tracking<'_>) -> Damage {
    let instances = scene.instance_counts().iter().sum();
    tracker.begin(facts, instances).finish()
}

/// Writes the kept instances of each kind.
fn put_by_kind(
    (scene, glass_form): (&Scene, GlassForm<'_>),
    starts: [u64; ARRAYS],
    counts: [u32; ARRAYS],
    write: &mut impl FnMut(u64, &[u8]),
) {
    let [shadows, glass, quads, pictures, lines, glyphs, color_glyphs] = [
        Kind::Shadow,
        Kind::Glass,
        Kind::Quad,
        Kind::Picture,
        Kind::Line,
        Kind::Glyph,
        Kind::ColorGlyph,
    ]
    .map(|kind| (counts[kind_index(kind)], starts[kind_index(kind)]));
    put(scene.shadow_instances(), shadows.0, shadows.1, write);
    let fallbacks = scene.glass.iter().map(glass_fallback_of);
    put(fallbacks, glass.0, glass.1, write);
    put(scene.quad_instances(), quads.0, quads.1, write);
    put(scene.picture_instances(), pictures.0, pictures.1, write);
    put(scene.line_instances(), lines.0, lines.1, write);
    put(scene.glyph_instances(), glyphs.0, glyphs.1, write);
    put(
        scene.color_glyph_instances(),
        color_glyphs.0,
        color_glyphs.1,
        write,
    );
    let placed = glass_form.placed_instances(scene);
    let at = PLACED_GLASS_ARRAY;
    put(placed, counts[at], starts[at], write);
}

/// Writes the first `count` of `items`, from byte offset `start`.
fn put<T: Pod>(
    items: impl Iterator<Item = T>,
    count: u32,
    start: u64,
    write: &mut impl FnMut(u64, &[u8]),
) {
    let mut offset = start;
    for item in items.take(count as usize) {
        write(offset, bytemuck::bytes_of(&item));
        offset += size_of::<T>() as u64;
    }
}

/// Writes every instance in draw order and returns the damage, when there is a `walk`. The caller
/// has checked that everything fits.
fn pack_in_draw_order(
    (scene, glass): (&Scene, GlassForm<'_>),
    walk: Option<FrameWalk<'_>>,
    sequencer: Option<Sequencer>,
    split: Option<Splitter<'_>>,
    starts: [u64; ARRAYS],
    write: &mut impl FnMut(u64, &[u8]),
) -> Option<Damage> {
    let mut packer = DrawOrderPacker {
        walk,
        sequencer,
        split,
        next: starts,
        write,
    };
    walk_scene(&mut packer, scene, glass);
    if let Some(split) = &mut packer.split {
        split.finish();
    }
    packer.walk.map(FrameWalk::finish)
}

/// Writes each instance at the next place of its kind and passes it to the damage walk. The walk
/// gets the instance as the scene has it, without its number and uncut.
struct DrawOrderPacker<'a, W> {
    walk: Option<FrameWalk<'a>>,
    sequencer: Option<Sequencer>,
    split: Option<Splitter<'a>>,
    /// The next byte offset per array. The entry of the placed array stays at its start, and that
    /// of the opaque array is not used.
    next: [u64; ARRAYS],
    write: &'a mut W,
}

impl<W: FnMut(u64, &[u8])> DrawOrderPacker<'_, W> {
    /// Writes a quad as its pieces. False when the instance is not a quad or the frame is not
    /// split.
    fn put_cut_quad(
        &mut self,
        kind: Kind,
        bytes: &[u8],
        (clip, reach): (Rect, Option<Bounds>),
        number: Option<u32>,
    ) -> bool {
        let Some(split) = self.split.as_mut() else {
            return false;
        };
        let quad = match kind {
            Kind::Quad => bytemuck::try_pod_read_unaligned::<QuadInstance>(bytes).ok(),
            _ => None,
        };
        let Some(quad) = quad else {
            split.other_kind();
            return false;
        };
        let at = &mut self.next[kind_index(Kind::Quad)];
        split.quad(
            &quad,
            clip,
            reach,
            number.unwrap_or(0),
            at,
            &mut *self.write,
        );
        true
    }

    /// Writes an instance at the next place of its kind, with its number where the kind has room
    /// for one.
    fn put_plain(&mut self, kind: Kind, bytes: &[u8], number: Option<u32>) {
        let k = kind_index(kind);
        self.put_stamped(self.next[k], bytes, number.zip(sequence_offset(kind)));
        self.next[k] += bytes.len() as u64;
    }

    /// Writes `bytes` at `to`. `stamp` is a number and its offset in the bytes.
    fn put_stamped(&mut self, to: u64, bytes: &[u8], stamp: Option<(u32, usize)>) {
        let Some((number, at)) = stamp else {
            (self.write)(to, bytes);
            return;
        };
        let mut stamped = [0_u8; MAX_STAMPED_BYTES];
        let stamped = &mut stamped[..bytes.len()];
        stamped.copy_from_slice(bytes);
        stamped[at..at + size_of::<u32>()].copy_from_slice(&number.to_ne_bytes());
        (self.write)(to, stamped);
    }
}

impl<W: FnMut(u64, &[u8])> InstanceSink for DrawOrderPacker<'_, W> {
    fn instance<T: Pod>(&mut self, kind: Kind, instance: &T, clip: Rect, reach: Option<Bounds>) {
        const { assert!(size_of::<T>() <= MAX_STAMPED_BYTES) };
        let bytes = bytemuck::bytes_of(instance);
        // The recorder uses a glyph's number: the instance has no room for it.
        let number = self.sequencer.as_mut().map(|s| s.number_for(kind));
        if !self.put_cut_quad(kind, bytes, (clip, reach), number) {
            self.put_plain(kind, bytes, number);
        }
        if let Some(walk) = &mut self.walk {
            walk.instance(kind, instance, clip, reach);
        }
    }

    /// Writes the fallback quad and the glass instance, both with the surface's number.
    fn placed_glass(&mut self, surface: &PlacedGlass, clip: Rect, reach: Option<Bounds>) {
        let number = self.sequencer.as_mut().map(|s| s.number_for(Kind::Glass));
        if let Some(split) = &mut self.split {
            split.other_kind();
        }
        self.put_plain(Kind::Glass, bytemuck::bytes_of(&surface.fallback), number);
        let slot = u64::from(surface.slot) * STRIDES[PLACED_GLASS_ARRAY];
        let to = self.next[PLACED_GLASS_ARRAY] + slot;
        let stamp = number.map(|number| (number, PLACED_GLASS_SEQUENCE));
        self.put_stamped(to, bytemuck::bytes_of(&surface.instance), stamp);
        if let Some(walk) = &mut self.walk {
            walk.placed_glass(surface, clip, reach);
        }
    }

    fn picture(
        &mut self,
        instance: &PictureInstance,
        slot: TextureSlot,
        clip: Rect,
        reach: Option<Bounds>,
    ) {
        let number = self.sequencer.as_mut().map(|s| s.number_for(Kind::Picture));
        if let Some(split) = &mut self.split {
            split.other_kind();
        }
        self.put_plain(Kind::Picture, bytemuck::bytes_of(instance), number);
        if let Some(walk) = &mut self.walk {
            walk.picture(instance, slot, clip, reach);
        }
    }
}

/// The largest instance that carries a number.
const MAX_STAMPED_BYTES: usize = size_of::<GlassInstance>();

/// [`pack_with`] with a paint-order number in each instance that has room ([`Sequencer`]). A frame
/// that does not fit gets no numbers.
#[cfg(test)]
pub(crate) fn pack_sequenced(
    ring: &Ring,
    frame: u32,
    (scene, glass): (&Scene, GlassForm<'_>),
    tracking: Option<Tracking<'_>>,
    mut write: impl FnMut(u64, &[u8]),
) -> Packed {
    let (wants, counts) = wanted_and_kept(ring, scene, glass);
    let slice = ring.slice(frame, arrays_bytes(&counts), INSTANCE_ALIGN);
    let Some(range) = slice.filter(|_| counts == wants) else {
        return pack_with(ring, frame, (scene, glass), tracking, write);
    };
    let starts = array_starts(range.start, &counts);
    let instances = scene.instance_counts().iter().sum();
    let walk = tracking.map(|(tracker, facts)| tracker.begin(facts, instances));
    let sequencer = Some(Sequencer::new());
    let damage = pack_in_draw_order((scene, glass), walk, sequencer, None, starts, &mut write);
    Packed {
        arrays: std::array::from_fn(|k| (starts[k], counts[k])),
        whole_quads: SceneArray::quads_of(starts, counts),
        dropped: false,
        damage,
        sequenced: true,
        split: false,
        split_skipped: false,
    }
}

/// What [`pack_split`] packs.
#[derive(Clone, Copy)]
pub(crate) struct SplitFrame<'a> {
    pub(crate) scene: &'a Scene,
    pub(crate) glass: GlassForm<'a>,
    /// The surface the clips are snapped to.
    pub(crate) surface: Size,
    /// How the pieces keep paint order.
    pub(crate) ordering: FrameOrdering,
}

/// [`pack_with`] with each opaque quad cut into an interior and strips (see `opaque`).
///
/// The strips take the quad's place in the quad array and the interiors go to [`OPAQUE_ARRAY`].
/// `runs` is emptied and filled with the frame's runs, which map scene quads to pieces. Quads that
/// a glass backdrop draws are also written whole, after the arrays. The damage walk sees the uncut
/// quads.
///
/// The pieces are counted first. When they do not fit, the frame is packed uncut, so a strip is
/// never dropped while its interior stays.
///
/// [`FrameOrdering::Depth`] is only allowed when [`opaque::frame_ordering`] returns it.
pub(crate) fn pack_split(
    ring: &Ring,
    frame: u32,
    split: SplitFrame<'_>,
    tracking: Option<Tracking<'_>>,
    mut write: impl FnMut(u64, &[u8]),
    runs: &mut Vec<Run>,
) -> Packed {
    let SplitFrame {
        scene,
        glass,
        surface,
        ordering,
    } = split;
    debug_assert!(
        ordering == FrameOrdering::Runs || opaque::frame_ordering(scene) == FrameOrdering::Depth,
        "a frame past MAX_DEPTH_SEQUENCE numbers cannot be ordered by depth"
    );
    let pieces = opaque::count_pieces(scene, surface);
    let mut wants = wanted_counts(scene, pieces.interiors, glass);
    wants[kind_index(Kind::Quad)] = pieces.quads;
    let counts = kept_counts(ring, wants);
    let in_backdrops = glass.backdrop_quads();
    let copies = in_backdrops.end - in_backdrops.start;
    let bytes = arrays_bytes(&counts) + u64::from(copies) * STRIDES[kind_index(Kind::Quad)];
    let slice = ring.slice(frame, bytes, INSTANCE_ALIGN);
    let Some(range) = slice.filter(|_| counts == wants) else {
        runs.clear();
        let mut packed = pack_with(ring, frame, (scene, glass), tracking, write);
        packed.split_skipped = true;
        return packed;
    };
    let starts = array_starts(range.start, &counts);
    let whole_quads = SceneArray {
        start: range.start + arrays_bytes(&counts),
        first: in_backdrops.start,
        count: copies,
    };
    let instances = scene.instance_counts().iter().sum();
    let walk = tracking.map(|(tracker, facts)| tracker.begin(facts, instances));
    let depth = ordering == FrameOrdering::Depth;
    let sequencer = depth.then(Sequencer::new);
    let splitter = Splitter::new(
        surface,
        ordering,
        (starts[OPAQUE_ARRAY], pieces.interiors),
        whole_quads,
        runs,
    );
    let damage = pack_in_draw_order(
        (scene, glass),
        walk,
        sequencer,
        Some(splitter),
        starts,
        &mut write,
    );
    Packed {
        arrays: std::array::from_fn(|k| (starts[k], counts[k])),
        whole_quads,
        dropped: false,
        damage,
        sequenced: depth,
        split: true,
        split_skipped: false,
    }
}

pub(crate) mod opaque;

#[cfg(test)]
mod tests;
