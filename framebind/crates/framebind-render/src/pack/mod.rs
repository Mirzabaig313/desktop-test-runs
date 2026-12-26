//! Platform-neutral packing: how a frame's primitives are cut into the pieces the GPU draws.
//!
//! Bookkeeping for the per-frame instance ring buffer. One host-visible
//! buffer is split into equal regions, one per frame in flight, so the CPU
//! never writes a region the GPU may still be reading. The packer here also hashes each
//! instance for the damage tracker when it is given one.
//!
//! It holds the opaque path's interiors and strips, its runs and its paint-order sequence
//! numbers (`opaque`).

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

/// Instance arrays start on 16 bytes (their strides are multiples of 16).
const INSTANCE_ALIGN: u64 = 16;

/// Instance arrays in ring order: shadows, glass, quads, pictures, lines, glyphs, color glyphs
/// (the scene's kinds), then the opaque path's interiors ([`OPAQUE_ARRAY`]) and the surfaces drawn
/// as glass ([`PLACED_GLASS_ARRAY`]). The glass array holds every surface's fallback quad, a
/// [`QuadInstance`] ([`glass_fallback_of`]): the main pass draws it for a surface that is not drawn
/// as glass, and a later glass layer's backdrop for any. The picture array holds
/// the scene's pictures.
pub(crate) const ARRAYS: usize = crate::scene::INSTANCE_KINDS + 2;

/// The index of the interiors' array: after the seven scene arrays, so they keep their offsets.
/// It is empty unless the frame is packed split ([`pack_split`]).
pub(crate) const OPAQUE_ARRAY: usize = crate::scene::INSTANCE_KINDS;

/// The index of the array of the surfaces drawn as glass, a [`GlassInstance`] each with its place in
/// the backdrop target: the last. It is empty unless the frame's [`GlassForm`] runs the glass pass.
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

    /// Bytes reserved for each frame in flight.
    pub(crate) fn frame_bytes(&self) -> u64 {
        self.capacity
            .checked_div(u64::from(self.frames))
            .unwrap_or(0)
    }

    /// Byte range for `bytes` at the start of `frame_index`'s region, with the
    /// start rounded up to `align` (a power of two). `None` when it does not
    /// fit in the region or the frame index is out of range.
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

    /// The bytes of `frame_index`'s region that follow `after`, the end of what the frame's own
    /// packing wrote ([`packed_end`]), with the start rounded up to [`INSTANCE_ALIGN`]. `None`
    /// when the frame index is out of range or nothing is left. The lab's opaque check packs its
    /// frames there: no submission reads the region's tail, because a frame draws only the arrays
    /// it packed, and one under that check draws no glass backdrop, which could read quads past them
    /// ([`Packed::whole_quads`]).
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

/// The byte offset where the arrays of `arrays` end: the highest end of an array. 0 for a frame
/// that packed nothing (every array `(0, 0)`).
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

/// How many instances of each array fit in `budget` bytes, filling the
/// arrays in order; `wants` is `(count, stride)` per array. Strides are
/// multiples of 16, so packing the arrays back to back keeps each aligned.
pub(crate) fn fit<const N: usize>(budget: u64, wants: [(u32, u64); N]) -> [u32; N] {
    let mut left = budget;
    wants.map(|(count, stride)| {
        let n = u64::from(count).min(left.checked_div(stride).unwrap_or(0));
        left -= n * stride;
        // n <= count, so it fits in u32.
        n as u32
    })
}

/// A part of one of the scene's instance lists in the ring, as the scene has it: `count` instances from the
/// list's `first` on, each whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SceneArray {
    /// The byte offset of the first.
    pub(crate) start: u64,
    /// Its index in the list.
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

    /// Where quad `index` of the scene is in an array of quads; `None` for one it does not hold.
    fn quad_slot(self, index: u32) -> Option<u64> {
        let slot = index.checked_sub(self.first)?;
        let offset = u64::from(slot) * STRIDES[kind_index(Kind::Quad)];
        (slot < self.count).then_some(self.start + offset)
    }
}

/// Where a frame's instance arrays went in the ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Packed {
    /// Byte offset and number of instances kept, per array in ring order.
    pub(crate) arrays: [(u64, u32); ARRAYS],
    /// The quads as the frame's glass backdrops draw them: the quad array itself, or after the arrays of a
    /// split frame, whose own holds pieces, a copy of the quads that a backdrop draws.
    pub(crate) whole_quads: SceneArray,
    /// Some instances did not fit in the frame's slice and were dropped.
    pub(crate) dropped: bool,
    /// The frame's damage, from the hashes taken while packing; `None` when no tracker was
    /// given (the partial redraw stage is off).
    pub(crate) damage: Option<Damage>,
    /// Every instance that has a number carries its paint-order number (see
    /// [`opaque::Sequencer`]). False for [`pack_with`], and for a frame that the numbering packer
    /// packed as [`pack_with`] does because instances did not fit.
    pub(crate) sequenced: bool,
    /// The quad array holds strips and whole quads, and the opaque array the interiors ([`pack_split`]).
    /// False for every other packer: the opaque array is empty and each quad is one instance.
    pub(crate) split: bool,
    /// [`pack_split`] packed the frame unsplit because the split frame did not fit its slice:
    /// the warning is [`opaque::WARN_OPAQUE_SPLIT_SKIPPED`], which the backend counts, and the
    /// frame is drawn in the colour-only pass as an unsplit frame is.
    pub(crate) split_skipped: bool,
}

/// The tracker that hashes a frame while it is packed, and what it needs to know about the
/// frame.
pub(crate) type Tracking<'a> = (&'a mut DamageTracker, FrameFacts);

/// The size of each array's instance, in ring order.
const STRIDES: [u64; ARRAYS] = [
    size_of::<ShadowInstance>() as u64,
    // A glass surface's fallback quad.
    size_of::<QuadInstance>() as u64,
    size_of::<QuadInstance>() as u64,
    size_of::<PictureInstance>() as u64,
    size_of::<LineInstance>() as u64,
    size_of::<GlyphInstance>() as u64,
    size_of::<ColorGlyphInstance>() as u64,
    size_of::<OpaqueInstance>() as u64,
    size_of::<GlassInstance>() as u64,
];

// The draw plan draws the glass array with the quad pipeline and the placed array with the glass
// one; each steps by its layout's stride.
const _: () = assert!(STRIDES[Kind::Glass.index()] == QUAD_LAYOUT.stride as u64);
const _: () = assert!(STRIDES[PLACED_GLASS_ARRAY] == GLASS_LAYOUT.stride as u64);

/// How many instances of each scene array `scene` has, `opaque` interiors, and the surfaces `glass`
/// draws as glass, in ring order.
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

/// How many of `wants` a frame's slice of `ring` keeps ([`fit`]), in ring order.
fn kept_counts(ring: &Ring, wants: [u32; ARRAYS]) -> [u32; ARRAYS] {
    fit(
        ring.frame_bytes(),
        std::array::from_fn(|i| (wants[i], STRIDES[i])),
    )
}

/// How many instances of each array `scene` has, and how many of them a frame's slice of `ring`
/// keeps ([`fit`]), in ring order. The scene is not split, so the opaque array holds none.
fn wanted_and_kept(
    ring: &Ring,
    scene: &Scene,
    glass: GlassForm<'_>,
) -> ([u32; ARRAYS], [u32; ARRAYS]) {
    let wants = wanted_counts(scene, 0, glass);
    (wants, kept_counts(ring, wants))
}

/// How many of `scene`'s lines a frame's slice of `ring` keeps: the count `pack_with` writes
/// for the line array when the slice exists. The line router is bounded by it. The surfaces drawn as
/// glass come after every line, so they take no room from one.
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

/// Writes `scene`'s instances back to back into frame `frame`'s slice of `ring`, through
/// `write(offset, bytes)` one instance at a time, dropping from the end of each array what does
/// not fit (see [`fit`]). Nothing is collected first, so a frame allocates nothing here. This is
/// the packing with the partial redraw stage off: no instance is hashed. `glass` says how the glass
/// surfaces are drawn.
pub(crate) fn pack_instances(
    ring: &Ring,
    frame: u32,
    scene: &Scene,
    glass: GlassForm<'_>,
    write: impl FnMut(u64, &[u8]),
) -> Packed {
    pack_with(ring, frame, (scene, glass), None, write)
}

/// [`pack_instances`], and with a `tracking` also each instance's hash for the damage
/// tracker, which returns the frame's damage in [`Packed::damage`].
///
/// The damage index is the draw position over all kinds, but the ring holds one array per
/// kind. With a tracker, the packer walks the scene's batches in draw order, writes each
/// instance at its kind's next slot and gives it to the tracker in the same step, so an
/// instance is built once. Without one, it writes kind by kind and never touches the tracker's
/// code. Both put the same bytes at the same offsets.
///
/// In a skip run of the tracker ([`DamageTracker::skips_next`]) the frame is written kind by
/// kind and ended without a hash, as a frame with drops is: full damage, and so is the frame
/// after it.
///
/// A frame that drops instances (some array does not fit) is written kind by kind and hashed
/// not at all: `fit` fills the arrays in order, so which instances drop depends on the kinds
/// before them, and a frame whose drops differ from the last frame's would leave a pixel
/// that is newly drawn or newly missing out of the damage. It is full damage, and so is the
/// frame after it.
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
    // In a skip run the frame is written kind by kind, as with the stage off, and ended unhashed.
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

/// The bytes the arrays take with `counts` instances in each.
fn arrays_bytes(counts: &[u32; ARRAYS]) -> u64 {
    (0..ARRAYS).map(|k| u64::from(counts[k]) * STRIDES[k]).sum()
}

/// The byte offset of each array when they follow one another from `first`, with `counts`
/// instances in each.
fn array_starts(first: u64, counts: &[u32; ARRAYS]) -> [u64; ARRAYS] {
    let mut next = first;
    std::array::from_fn(|k| {
        let start = next;
        next += u64::from(counts[k]) * STRIDES[k];
        start
    })
}

/// Ends the tracker's frame with no instance given to it, for a frame that cannot be compared
/// (a missing slice or dropped instances): a walk that sees none of a scene with instances ends
/// as full damage, and the next frame is full damage too.
fn unhashed_frame(scene: &Scene, (tracker, facts): Tracking<'_>) -> Damage {
    let instances = scene.instance_counts().iter().sum();
    tracker.begin(facts, instances).finish()
}

/// Writes each kind's kept instances from its start offset, kind by kind.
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

/// Writes the first `count` of `items` from byte offset `start` on.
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

/// Writes every instance of `scene` in draw order, hashing it when there is a `walk`, stamping
/// its paint-order number when there is a `sequencer` and cutting its quads when there is a
/// `split`, and returns the frame's damage (`None` without a walk). Every instance fits: the
/// caller checked.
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

/// Gives each instance of a walk to the ring at its kind's next slot, then to the damage walk.
/// With a sequencer the bytes written carry the instance's number; with a splitter each quad is
/// written as its pieces; the damage walk is given the instance as the scene has it, without
/// its number and uncut: the damage identity is the primitive at its draw position.
struct DrawOrderPacker<'a, W> {
    walk: Option<FrameWalk<'a>>,
    sequencer: Option<Sequencer>,
    split: Option<Splitter<'a>>,
    /// The next byte offset to write, per array; the placed array's stays at its start, as each
    /// surface has its slot there. The opaque array's slot is the splitter's.
    next: [u64; ARRAYS],
    write: &'a mut W,
}

impl<W: FnMut(u64, &[u8])> DrawOrderPacker<'_, W> {
    /// With a splitter, writes a quad as its pieces and answers true; an instance of any other
    /// kind ends the open run and answers false, as does every instance without a splitter,
    /// which costs one test and no copy.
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

    /// Writes one instance's `bytes` at its kind's next slot, with its `number` stamped into
    /// them where the kind has room for it.
    fn put_plain(&mut self, kind: Kind, bytes: &[u8], number: Option<u32>) {
        let k = kind_index(kind);
        self.put_stamped(self.next[k], bytes, number.zip(sequence_offset(kind)));
        self.next[k] += bytes.len() as u64;
    }

    /// Writes `bytes` at byte offset `to`, with a number stamped into them when `stamp` gives one and
    /// its place.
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
        // A glyph has no room for its number: its batch's number is the recorder's.
        let number = self.sequencer.as_mut().map(|s| s.number_for(kind));
        if !self.put_cut_quad(kind, bytes, (clip, reach), number) {
            self.put_plain(kind, bytes, number);
        }
        if let Some(walk) = &mut self.walk {
            walk.instance(kind, instance, clip, reach);
        }
    }

    /// Writes both forms: the fallback quad at the glass array's next slot, and the surface at its
    /// slot of the placed array, each with the surface's one number.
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

    /// Writes the picture with its own number at the picture array's next slot. A picture ends the
    /// open run, as any instance of another kind than a quad does, so quads on either side of it
    /// keep their order.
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

/// The largest instance a packer stamps a number into: the glass surface's, the biggest of the kinds.
const MAX_STAMPED_BYTES: usize = size_of::<GlassInstance>();

/// [`pack_with`], with each shadow, glass fallback, quad, picture, line and colour glyph carrying
/// its paint-order number ([`Sequencer`]), for the opaque path's depth test. The instances are
/// written in the scene's draw order, so the numbers rise in paint order whichever array an
/// instance is in; the bytes are the ones [`pack_with`] writes except the numbers. The damage
/// hash covers an instance without its number (equal hashes in a position mean equal kinds
/// before it, which fix every number).
///
/// A frame that does not fit its slice (instances dropped, or no slice) is packed by
/// [`pack_with`], with no numbers and [`Packed::sequenced`] false: dropping from the end of each
/// array leaves numbers that no longer match the instances kept.
///
/// Tests only: the backend packs a frame split ([`pack_split`]) or plain, because a frame that is
/// not split draws plain, which reads no number.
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

/// What [`pack_split`] cuts and how the cut pieces keep paint order.
#[derive(Clone, Copy)]
pub(crate) struct SplitFrame<'a> {
    /// The frame's scene.
    pub(crate) scene: &'a Scene,
    /// How its glass surfaces are drawn.
    pub(crate) glass: GlassForm<'a>,
    /// The surface's size, for the snapped clips the cut needs.
    pub(crate) surface: Size,
    /// [`FrameOrdering::Depth`]: numbered, the opaque array nearest first, runs ended only by
    /// another kind. [`FrameOrdering::Runs`]: no numbers, the opaque array in paint order, runs
    /// ended by overlaps and by the strip list.
    pub(crate) ordering: FrameOrdering,
}

/// [`pack_with`] with each opaque quad cut into its interior and its strips (`opaque`), for the
/// opaque path. The strips, or the quad whole, are written to the quad array in paint order in
/// place of the quad; the interiors go to the opaque array ([`OPAQUE_ARRAY`]), nearest first
/// under [`FrameOrdering::Depth`], which also numbers every instance as `pack_sequenced` (tests
/// only) does, and in paint order under [`FrameOrdering::Runs`]. Either way the frame's runs are written into
/// `runs` (emptied first; the caller keeps the `Vec`, so a frame allocates nothing once it has
/// grown). The runs map the scene's quads to their slots in the quad and opaque arrays.
///
/// A glass backdrop draws the scene's quads whole, which the quad array of a split frame does not hold:
/// those that the frame's backdrops draw are written once more, after the arrays
/// ([`Packed::whole_quads`]). A frame that keeps its backdrops has none.
///
/// The pieces of the frame are counted before anything is written. A split frame that does not
/// fit its slice, those quads with it, is packed by [`pack_with`], as if it were not split, with [`Packed::split`]
/// false and [`Packed::split_skipped`] true, so [`fit`] never drops a strip and keeps its
/// interior. That frame is as large as the stage before the opaque path made it; if it does
/// not fit either, it drops what does not fit, as always.
///
/// The damage walk is fed the scene's instances as they are, at their draw positions: the
/// pieces get no position of their own, the hashes equal those of an unsplit frame and the
/// total the walk expects is the scene's instance count.
///
/// The caller picks the ordering: [`FrameOrdering::Depth`] only for a scene whose
/// [`opaque::frame_ordering`] is `Depth`. Past `MAX_DEPTH_SEQUENCE` numbers two instances would
/// tie in depth, so such a frame is passed as `Runs`. A debug build asserts it.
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
