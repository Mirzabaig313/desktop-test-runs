//! The draw plan of the glass pass, as plain values: which glass surfaces share a backdrop
//! target (the glass layers), where each surface's backdrop sits in its layer's target (its
//! sub-rectangle), what is drawn into it (its backdrop), whether the last frame's blur of a layer
//! still holds (the backdrop key), the steps that draw and blur each layer before the main pass,
//! and how a frame's damage grows for partial redraw. [`GlassPlan::make`] makes it without a
//! device and allocates nothing after [`GlassPlan::new`]. The Metal backend carries it out
//! (`metal/glass/`), the Vulkan backend (`vulkan/glass/`), and the reference
//! (`testing/reference/glass/pass.rs`).
//!
//! **Draw positions.** The plan walks the scene's instances in draw order, batch by batch as
//! [`Scene::for_each_batch`] gives them. An instance's extent is the damage module's: its reach
//! snapped out to whole pixels and cut to its
//! clip ([`clipped_extent`]). A glass surface's reach is the scene's
//! ([`glass_reach`](crate::scene::glass_reach): its
//! visible part and what its lens reads, grown by its reads' reach
//! ([`read_reach_px`](crate::glass::read_reach_px))), cut to the surface and snapped out.
//!
//! **Pictures.** A picture is in a backdrop as any other instance is, drawn whole from its slot's own
//! texture with the main pass's maths, whatever path the main pass draws it by. What a slot holds once the
//! frame's picture steps are carried out is an input ([`PictureStamps`]). A picture whose slot then holds no
//! texture (not decoded so far, refused by the device, released) draws nothing on the screen, so it is in no
//! backdrop and what lies under it shows in both. Each picture that is in one is hashed into the key with its
//! slot and the slot's number, which no other picture ever had, beside its own bytes: a decode that finishes,
//! a slot that is freed and one that is filled again each blur the backdrop again.
//!
//! **Secret pictures.** The paint walk marks a surface over a secret
//! ([`Glass::fallback_only`](crate::scene::Glass::fallback_only)), a picture's among them. The plan holds the
//! rule for pictures a second time: a surface whose backdrop would draw one marked as a secret
//! ([`Picture::secret`](crate::scene::Picture::secret)) draws its fallback, whatever the walk said, and the
//! other surfaces of its layer stay glass. It catches a mistake in the walk's boxes. It does not catch a
//! picture nobody marked.
//!
//! **Glass layers.** Each glass surface reads what is drawn before it, except the shadows of its
//! own scene layer (its own shadow; `Scene::push_glass`). A glass layer starts at a surface and
//! shares one backdrop target: what is drawn before that first surface, without the shadows of
//! its scene layer. A later surface joins the layer when nothing drawn from the first surface up
//! to it, other than the shadows of its own scene layer, meets its reach: then the shared
//! backdrop is exactly its own. A top bar, its title and a tab bar form one layer; a label drawn
//! after the top bar inside the tab bar's reach, or a glass surface inside its reach (even in the
//! same scene batch), starts a second one, whose backdrop holds the label or that surface. What
//! is drawn in between is kept as at most [`MAX_DAMAGE_RECTS`](crate::damage::MAX_DAMAGE_RECTS)
//! rectangles that only grow, so the test can split a layer needlessly but never joins one
//! wrongly. A surface that would start a layer past [`MAX_GLASS_LAYERS`], or that finds
//! [`MAX_GLASS_SURFACES`] planned, draws its fallback fill; so does one drawn as its fallback
//! only or wholly off the surface, and one over a secret picture. A surface drawn as its fallback is drawn between like any
//! instance. A stated limit: every shadow of the first surface's scene layer is out of every
//! backdrop of the glass layer, not only that surface's own shadow. Two shadows then two glass
//! surfaces in one scene layer (S1, S2, G1, G2) keep S2 out of G1's backdrop even where S2 meets
//! G1's reach; S2 draws under G1 instead.
//!
//! **Backdrops.** A surface's backdrop is the instances drawn before its layer's first surface,
//! but the shadows of that surface's scene layer, whose extent meets its reach, as runs of
//! consecutive instances of one kind in draw order. An earlier glass surface is in it as its
//! fallback quad: glass is never sampled through glass. A layer whose backdrops hold more than
//! [`MAX_BACKDROP_INSTANCES`] instance draws, or more than [`MAX_BACKDROP_PICTURES`] of pictures (an
//! instance counted once for each surface it meets), draws every surface as its fallback. A run of pictures
//! has one slot, since each slot has a texture to bind.
//!
//! **Sub-rectangles.** A surface's region is its reach at half size, rounded out to whole
//! half-size texels: half-size texel `h` holds surface px `2h` and `2h + 1`. Its allocation in the
//! layer's target is the region grown to a multiple of [`ALIGN_PX`] texels on each axis, at a
//! place that is a multiple of it, so each allocation owns whole texels at every level of the
//! blur and the region's taps, clamped to it, never read another's. Allocations are packed in
//! rows, left to right, in a target at most [`MAX_BACKDROP_SIDE_PX`] texels a side; one that does
//! not fit draws its surface's fallback. The region sits at its allocation's corner. Every size
//! and place in the target counts pixels of the half-size backdrop target: one such pixel covers
//! 2 x 2 surface px.
//!
//! **The page.** Each surface's backdrop is drawn on a page first: the surface's own pixels, the 2 x 2
//! under each texel of the region ([`GlassSurface::page`]), drawn as the main pass draws them. A pass then
//! shrinks it into the region: each texel is the mean of its four pixels, as sRGB-encoded values, which is
//! what Apple's glass reads. Drawn at half size straight away, text would be averaged in linear light, which makes light
//! text on a dark page too bright under the glass, and an edge on an odd pixel would jump by a
//! pixel as it scrolls. The shrink reads no pixel outside the reach, so a texel holds nothing farther
//! than one surface px from its centre, which is
//! [`HALF_TEXEL_FOOTPRINT_PX`](crate::glass::HALF_TEXEL_FOOTPRINT_PX). Pages are drawn one after another
//! on one target, on which a tall one is cut into strips (`page.rs`).
//!
//! **Places too small.** A read between two rungs is held half a texel of the smaller level inside the
//! surface's place. On a place no longer than half such a texel that lies past the only texel of the
//! finer level, in what no pass wrote, so the surface draws its fallback
//! ([`least_place_side`](crate::glass::least_place_side)). Only a window of 32 px or less on a side makes
//! such a place: a reach is cut by nothing but the window.
//!
//! **The backdrop key.** Each layer has one 64-bit key: FNV-1a 64 chained over the surface's
//! size and clear colour, each surface's index, reach and rungs, and
//! each backdrop draw's surface and instance hash (the damage module's [`hash_instance`] of the
//! instance's kind and bytes as the GPU reads them, an earlier glass surface's being its fallback
//! quad's, a picture's with its slot and the number of what the slot holds), in draw order. The reaches give every place, region and origin, and they say more than those
//! do: two reaches a pixel apart can have one region, and the shrink reads the one's pixel and not the
//! other's. [`BackdropKeys`] keeps each layer's key from the last frame; a layer
//! whose key is equal is reused: it emits no step and its target holds its blur. A frame's keys
//! are pending until [`BackdropKeys::commit`], once the frame was drawn; a frame that was not
//! drawn calls [`BackdropKeys::frame_failed`], and a frame planned after one that was neither
//! committed nor failed reuses nothing, as the damage tracker treats its pending frame. So a key is
//! kept only for a target that holds its blur. The key hashes instance bytes, not atlas texels,
//! so a frame with an atlas upload (which is how an eviction's wipe and a slot's refill reach the
//! GPU) forgets every kept key first, as the damage tracker makes such a frame full damage;
//! [`BackdropKeys::clear`] forgets them for a purge, a new surface and a released target. Two
//! different backdrops can share a 64-bit key, as two instances can share a damage hash: the
//! layer then shows the last blur until its backdrop next changes.
//!
//! **The blur** (`glass/levels.rs`). A layer's half-size target is level 0 of a ladder of blurs. The
//! passes down write each smaller level over the regions of the surfaces that need it, then one pass
//! up writes each rung over the regions of those that read it, from rung 1 on: a pass up into a level
//! comes after the last pass that reads what the pass down left there. A layer has a second half-size
//! texture, for rung 1, only where a surface of it reads that rung. The key holds the reach and the rungs
//! of each surface, so a reused layer holds what its surfaces read: a length that moves with neither
//! changes the composite's shares alone.
//!
//! **Damage.** For partial redraw, a frame's damage that meets a surface's reach grows by the
//! pixels that surface draws ([`GlassPlan::grow_damage`]); damage that meets no reach leaves the
//! glass out of the region. The damage walk is given what each surface is drawn as
//! ([`GlassForm`](super::GlassForm)): its fallback quad, whose bytes hold no tint, blur or lens, so a
//! change of one alone is no damage; or the placed [`GlassInstance`], whose bytes hold them all but the
//! reach, which the walk hashes beside them. That is enough: a surface's pixels are its instance's and its
//! backdrop's, and its backdrop is every instance before it that meets its reach, but the shadows of its
//! own scene layer, whichever glass layer it is in. So a change of the backdrop is damage that meets the
//! reach. The Vulkan backend grows its damage with this; Metal draws every frame in full.

use std::ops::Range;

use bytemuck::{Pod, bytes_of};

use crate::backend::{MAX_PICTURE_TEXTURES, TextureSlot};
use crate::clip::PixelRect;
#[cfg(any(test, feature = "lab"))]
use crate::damage::Damage;
use crate::damage::{self, FrameFacts, Region, clipped_extent, hash_instance, rect_reach};
use crate::geometry::Size;
use crate::glass::{DEEPEST_LEVEL, Pass, deepest_level, least_place_side};
use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, ShadowInstance,
    glass_fallback_of, glass_instance_of, pack_origin, picture_instance_of, quad_instance_of,
};
use crate::picture_plan::PictureStamps;
use crate::scene::{Clipped, Glass, Kind, NO_CLIP, Scene, glass_reach, glass_reads};
use crate::testing::reference::fnv1a_64;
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

/// The most glass layers a frame has, each with a backdrop target of its own. A surface that
/// would start one more draws its fallback fill, and the frame notes [`WARN_GLASS_LAYERS`] once.
pub(crate) const MAX_GLASS_LAYERS: usize = 4;

/// The most glass surfaces a frame plans a backdrop for: the length of the plan's surface list,
/// made once. One more draws its fallback fill, and the frame notes [`WARN_GLASS_SURFACES`] once.
pub(crate) const MAX_GLASS_SURFACES: usize = 64;

/// The longest side of a layer's backdrop target, in pixels of that half-size target (one covers
/// 2 x 2 surface px, so 8,192 surface px). A surface whose allocation does not fit draws its
/// fallback fill, and the frame notes [`WARN_GLASS_TARGET`] once.
pub(crate) const MAX_BACKDROP_SIDE_PX: u32 = 4096;

/// The most instance draws a layer's backdrops hold, an instance counted once for each surface
/// of the layer whose reach it meets. A layer past it draws each of its surfaces as its fallback
/// fill, and the frame notes [`WARN_GLASS_BACKDROP`] once.
pub(crate) const MAX_BACKDROP_INSTANCES: usize = 2048;

/// The most picture draws among them, a picture counted once for each surface of the layer whose reach it
/// meets: each binds a texture of its own, which costs more than another instance of a run does. Twice the
/// slots there are ([`MAX_PICTURE_TEXTURES`](crate::backend::MAX_PICTURE_TEXTURES)). A layer past it is as
/// one past [`MAX_BACKDROP_INSTANCES`]: fallback fills and [`WARN_GLASS_BACKDROP`].
pub(crate) const MAX_BACKDROP_PICTURES: usize = 256;

/// The most runs the plan keeps, made once: every backdrop draw of every layer may be a run of
/// its own.
pub(crate) const MAX_BACKDROP_RUNS: usize = MAX_GLASS_LAYERS * MAX_BACKDROP_INSTANCES;

/// The side, in pixels of the half-size backdrop target, that every allocation's place and size is
/// a multiple of: one pixel of the deepest level.
pub(crate) const ALIGN_PX: u32 = 1 << DEEPEST_LEVEL;

/// The sides of the textures a backend makes for the pass are multiples of this, in the texture's own
/// pixels: a layer's half-size target and the page target. So a surface that grows by a few pixels a frame
/// makes a new texture rarely. It is a multiple of [`ALIGN_PX`], so every level is exactly half the one
/// above it.
pub(crate) const TARGET_STEP_PX: u32 = 128;

const _: () = assert!(TARGET_STEP_PX.is_multiple_of(ALIGN_PX));

/// Noted once in a frame with a glass surface past [`MAX_GLASS_LAYERS`].
pub(crate) const WARN_GLASS_LAYERS: &str = "GlassLayersFull";

/// Noted once in a frame with a glass surface past [`MAX_GLASS_SURFACES`].
pub(crate) const WARN_GLASS_SURFACES: &str = "GlassSurfacesFull";

/// Noted once in a frame with a glass surface whose allocation passes a target's
/// [`MAX_BACKDROP_SIDE_PX`].
pub(crate) const WARN_GLASS_TARGET: &str = "GlassTargetFull";

/// Noted once in a frame with a layer past [`MAX_BACKDROP_INSTANCES`] or [`MAX_BACKDROP_PICTURES`].
pub(crate) const WARN_GLASS_BACKDROP: &str = "GlassBackdropFull";

/// The warnings of a frame that draws a surface as its fallback for one of the plan's bounds.
#[cfg(target_vendor = "apple")]
pub(crate) const BOUND_WARNINGS: [&str; 4] = [
    WARN_GLASS_LAYERS,
    WARN_GLASS_SURFACES,
    WARN_GLASS_TARGET,
    WARN_GLASS_BACKDROP,
];

/// No open run.
const NO_RUN: u32 = u32::MAX;

/// What a layer's key holds, in place of a draw's hash, for a surface that a secret picture turned solid: the
/// layer's target has no blur at that surface's place.
const TURNED_SOLID: u64 = u64::MAX;

// A frame's surfaces are bits of one `u64` (`GlassPlan::members`).
const _: () = assert!(MAX_GLASS_SURFACES <= 64);

/// A glass surface the plan gives a backdrop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassSurface {
    /// Its index in the scene's glass list.
    pub(crate) glass: u32,
    /// Its glass layer.
    pub(crate) layer: u8,
    /// The rungs of the blur ladder its two reads mix, as bits.
    pub(crate) rungs: u8,
    /// Where anything drawn can reach a pixel of it: whole surface px, on the surface.
    pub(crate) reach: PixelRect,
    /// The pixels it draws: its bounds snapped out, cut to its clip and the surface.
    pub(crate) visible: PixelRect,
    /// Its share of the layer's target, in half-size texels: place and size multiples of
    /// [`ALIGN_PX`].
    pub(crate) alloc: PixelRect,
    /// Its reach at half size, in the target, at `alloc`'s corner: what its blur clamps its taps
    /// to and its composite reads.
    pub(crate) region: PixelRect,
    /// The half-size texel of the surface at the region's corner: target texel
    /// `region.x + i` holds surface px `2 * (origin_half[0] + i)` and the one after it.
    pub(crate) origin_half: [u32; 2],
    /// It draws its fallback fill: its allocation did not fit its target, or it lies over a secret picture.
    fallback: bool,
    /// A picture marked as a secret would be in its backdrop.
    over_secret: bool,
    /// The run of its backdrop that the next instance may extend, or [`NO_RUN`].
    open_run: u32,
}

impl GlassSurface {
    /// The deepest level its passes go down to: 0 where it reads its half-size backdrop alone.
    pub(crate) fn deepest(&self) -> u8 {
        deepest_level(self.rungs)
    }

    /// Whether it reads rung `rung` of the ladder.
    pub(crate) fn reads(&self, rung: u8) -> bool {
        self.rungs & (1 << rung) != 0
    }

    /// The page its backdrop is drawn on, in surface px: every surface pixel its half-size region
    /// covers. Its sides are twice the region's, and it can pass its reach by a pixel on each side,
    /// where the reach starts or ends inside a half-size texel.
    pub(crate) fn page(&self) -> PixelRect {
        PixelRect {
            x: 2 * self.origin_half[0],
            y: 2 * self.origin_half[1],
            w: 2 * self.region.w,
            h: 2 * self.region.h,
        }
    }

    /// The rows of its page that `extent` meets, first and one past the last. `extent` meets its reach,
    /// and a page has at most twice [`MAX_BACKDROP_SIDE_PX`] rows.
    fn rows_on_page(&self, extent: PixelRect) -> [u16; 2] {
        let page = self.page();
        let row = |y: u32| y.clamp(page.y, page.y + page.h) - page.y;
        [row(extent.y), row(extent.y + extent.h)].map(|y| y as u16)
    }
}

/// A glass layer: surfaces that share one backdrop target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GlassLayer {
    /// Its surfaces: `first..end` of the plan's surface list.
    first: u16,
    end: u16,
    /// Its target's size in half-size texels.
    target: Size,
    /// A surface of it reads rung 1, which has a half-size texture of its own.
    light_blur: bool,
    /// The draw position of its first surface: its backdrop is drawn before it.
    start: u32,
    /// The scene layer of its first surface, whose shadows are not in its backdrop.
    scene_layer: u32,
    /// Its backdrop draws, and the pictures among them.
    instances: usize,
    pictures: usize,
    /// Its backdrop key.
    key: u64,
    /// Its key equals the last frame's: no step draws or blurs it.
    reused: bool,
    /// Its backdrops passed [`MAX_BACKDROP_INSTANCES`] or [`MAX_BACKDROP_PICTURES`]: every surface draws its
    /// fallback fill.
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

    /// Its target's size in half-size texels.
    pub(crate) fn target(&self) -> Size {
        self.target
    }

    /// Whether a surface of it reads rung 1, the light blur with a texture of its own.
    pub(crate) fn has_light_blur(&self) -> bool {
        self.light_blur
    }

    /// The instance draws of its backdrops.
    #[cfg(test)]
    pub(crate) fn instances(&self) -> usize {
        self.instances
    }

    /// Its backdrop key.
    #[cfg(test)]
    pub(crate) fn key(&self) -> u64 {
        self.key
    }

    /// Whether the last frame's blur of it holds: no step draws or blurs it.
    pub(crate) fn reused(&self) -> bool {
        self.reused
    }

    /// Whether a surface of it draws as glass: its backdrops are within the bound, and one of them
    /// has a place.
    pub(crate) fn is_live(&self) -> bool {
        !self.full && self.target.w > 0
    }

    /// Whether the plan has steps that draw and blur it.
    fn has_steps(&self) -> bool {
        self.is_live() && !self.reused
    }
}

/// Consecutive instances of one kind in one surface's backdrop: `first..first + count` of the
/// scene's list of `kind`, as a [`Batch`](crate::scene::Batch)'s range indexes it. A glass run
/// draws each surface as its fallback quad; a run of pictures has one slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BackdropRun {
    pub(crate) surface: u16,
    pub(crate) kind: Kind,
    /// The slot its pictures take their texels from; [`NO_SLOT`] for every other kind.
    slot: u8,
    pub(crate) first: u32,
    pub(crate) count: u32,
    /// The rows of the surface's page its instances draw on: first and one past the last.
    rows: [u16; 2],
}

// The plan keeps room for MAX_BACKDROP_RUNS of them once an app draws glass.
const _: () = assert!(size_of::<BackdropRun>() == 16);

/// The slot of a run that draws no picture.
const NO_SLOT: u8 = u8::MAX;

const _: () = assert!(MAX_PICTURE_TEXTURES <= NO_SLOT as u32);

/// `texture` as a run holds it. The scene drops a picture whose slot is past the last one.
fn slot_of_run(texture: Option<TextureSlot>) -> u8 {
    texture.map_or(NO_SLOT, |slot| slot.index() as u8)
}

impl BackdropRun {
    /// The slot its pictures take their texels from; `None` for every other kind.
    pub(crate) fn texture(&self) -> Option<TextureSlot> {
        (self.slot != NO_SLOT).then(|| TextureSlot::new(u32::from(self.slot)))
    }
}

/// One thing the backdrop passes do, in order, before the main pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GlassStep {
    /// Begin layer `layer`'s backdrop, whose half-size target has `target` texels.
    BackdropBegin { layer: u8, target: Size },
    /// Begin a pass over the page target, for a row of strips of `surface`'s page: the first `extent`
    /// pixels of the target, cleared to the frame's clear colour. No draw or read of the row's strips
    /// lies past it, and what does is an earlier pass's.
    PageBegin { surface: u16, extent: Size },
    /// Draw `count` instances of the scene's list of `kind` from `first` on strip `strip` of `surface`'s
    /// page ([`GlassPlan::strip`]), as the main pass draws them on the surface, in the plain layout; glass
    /// as fallback quads, pictures from the texture of slot `texture`, which is `None` for every other kind.
    BackdropDraw {
        surface: u16,
        strip: u16,
        kind: Kind,
        texture: Option<TextureSlot>,
        first: u32,
        count: u32,
    },
    /// Begin the shrink of the strips drawn last, into level 0 of `surface`'s layer's target. `keep`: that
    /// level holds an earlier shrink's texels, so the rest of it stays.
    ShrinkBegin { surface: u16, keep: bool },
    /// Shrink strip `strip` of `surface`'s page into its part of the surface's place.
    ShrinkStrip { surface: u16, strip: u16 },
    /// Begin a blur pass of layer `layer` from level `source`: down to `source + 1`, or up to rung
    /// `source` ([`rung_level`](crate::glass::rung_level)).
    Blur { layer: u8, pass: Pass, source: u8 },
    /// Blur `surface`'s region in the pass begun last.
    BlurRegion { surface: u16 },
    /// End layer `layer`'s backdrop: each region holds the rungs its surface reads.
    BackdropEnd { layer: u8 },
}

/// Each glass layer's backdrop key from the last drawn frame, kept between frames, and the keys
/// of the frame being drawn, pending until it is.
///
/// What its caller does for the keys to hold: run [`GlassPlan::make`] on every frame it draws,
/// with glass or not, so an atlas upload in a frame with no glass forgets them too; call
/// [`BackdropKeys::commit`] on every frame it draws, whether or not the frame encoded a backdrop
/// pass (a frame whose layers are all reused, or that has no glass, commits too: a frame left
/// pending makes the next one forget every key), and [`BackdropKeys::frame_failed`] on every
/// path that planned a frame and did not draw it; and
/// call [`BackdropKeys::clear`] on a purge, on a new surface, and when it releases or remakes a
/// target. A layer index that a frame does not use keeps its key, so its target keeps its blur
/// until then.
#[derive(Debug)]
pub(crate) struct BackdropKeys {
    kept: [Option<u64>; MAX_GLASS_LAYERS],
    /// The planned frame's keys: `kept` with each of its layers' keys in place. `None` when no
    /// planned frame waits for its commit or its failure.
    pending: Option<[Option<u64>; MAX_GLASS_LAYERS]>,
}

impl BackdropKeys {
    /// No key: every layer blurs.
    pub(crate) fn new() -> Self {
        Self {
            kept: [None; MAX_GLASS_LAYERS],
            pending: None,
        }
    }

    /// Forgets every key, kept and pending, so every layer blurs again: for a purge, a new
    /// surface and a released target, which leave a target that does not hold its key's blur.
    pub(crate) fn clear(&mut self) {
        self.kept = [None; MAX_GLASS_LAYERS];
        self.pending = None;
    }

    /// The planned frame was drawn: its keys are kept. Nothing when no frame is pending.
    pub(crate) fn commit(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.kept = pending;
        }
    }

    /// The planned frame was not drawn: its keys are dropped, and every kept key with them, since
    /// its passes may have written a target before it failed.
    pub(crate) fn frame_failed(&mut self) {
        self.clear();
    }

    /// Starts a frame's keys: a frame still pending (neither committed nor failed) may have
    /// written a target, so the kept keys are forgotten; an atlas upload forgets them too.
    fn begin(&mut self, atlas_uploaded: bool) {
        if self.pending.is_some() || atlas_uploaded {
            self.kept = [None; MAX_GLASS_LAYERS];
        }
        self.pending = Some(self.kept);
    }

    /// Whether layer `layer` was drawn last with `key`; makes `key` the layer's pending key
    /// (`None` for a layer whose target holds no blur).
    fn reuse(&mut self, layer: usize, key: Option<u64>) -> bool {
        let same = key.is_some() && self.kept[layer] == key;
        if let Some(pending) = &mut self.pending {
            pending[layer] = key;
        }
        same
    }
}

/// The bounds a frame reached, noted once each.
#[derive(Clone, Copy, Debug, Default)]
struct Reached {
    layers: bool,
    surfaces: bool,
    target: bool,
    backdrop: bool,
}

/// One instance in draw order.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    kind: Kind,
    /// Its index in the scene's list of its kind.
    index: u32,
    /// Its place in draw order.
    position: u32,
    /// The scene layer it is in.
    scene_layer: u32,
    /// A picture's slot.
    texture: Option<TextureSlot>,
}

/// The frame's glass plan. Made once; [`GlassPlan::make`] fills it for each frame with glass.
pub(crate) struct GlassPlan {
    layers: [GlassLayer; MAX_GLASS_LAYERS],
    layer_count: usize,
    surfaces: Vec<GlassSurface>,
    runs: Vec<BackdropRun>,
    /// The page target the steps draw on.
    page: Size,
    reached: Reached,
    /// Tests: every page is drawn whole, on a target as wide as the widest and as high as the highest, to
    /// compare the strips with.
    #[cfg(test)]
    pub(crate) whole_pages: bool,
}

impl GlassPlan {
    /// An empty plan, with its lists made at their bounds.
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

    /// Plans `scene`'s glass for a frame of `facts`, whose picture slots hold `pictures` when its passes
    /// run, reusing each layer whose key `keys` kept, and leaves the frame's keys pending in `keys`. A
    /// frame with an atlas upload, or one after a frame neither committed nor failed, forgets every kept
    /// key first. Allocates nothing.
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

    /// The frame's glass layers, in draw order.
    pub(crate) fn layers(&self) -> &[GlassLayer] {
        &self.layers[..self.layer_count]
    }

    /// The surfaces given a layer, in draw order, with those that turned to their fallback after it:
    /// when packed, or over a secret picture.
    pub(crate) fn surfaces(&self) -> &[GlassSurface] {
        &self.surfaces
    }

    /// The runs of `surface`'s backdrop, in draw order.
    #[cfg(test)]
    pub(crate) fn backdrop(&self, surface: usize) -> impl Iterator<Item = BackdropRun> + '_ {
        self.runs
            .iter()
            .filter(move |run| usize::from(run.surface) == surface)
            .copied()
    }

    /// The scene's quads that the steps draw, from the first one to the last; empty when none draws one. A
    /// packer that cuts the scene's quads writes these whole too.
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

    /// The surface of glass `glass` that draws as glass, if it has one.
    fn live_surface(&self, glass: usize) -> Option<&GlassSurface> {
        let i = self
            .surfaces
            .binary_search_by_key(&glass, |s| s.glass as usize)
            .ok()?;
        let surface = &self.surfaces[i];
        let full = self.layers[usize::from(surface.layer)].full;
        (!surface.fallback && !full).then_some(surface)
    }

    /// Whether glass `glass` draws its fallback because a picture marked as a secret would be in its backdrop.
    pub(crate) fn is_over_secret(&self, glass: usize) -> bool {
        let at = |s: &GlassSurface| s.glass as usize;
        let found = self.surfaces.binary_search_by_key(&glass, at);
        found.is_ok_and(|i| self.surfaces[i].over_secret)
    }

    /// The glass layer whose target glass `glass` reads, or `None` when it draws its fallback
    /// fill.
    pub(crate) fn layer_of(&self, glass: usize) -> Option<usize> {
        self.live_surface(glass).map(|s| usize::from(s.layer))
    }

    /// Whether glass `glass` draws its fallback fill in place of glass.
    pub(crate) fn draws_fallback(&self, glass: usize) -> bool {
        self.layer_of(glass).is_none()
    }

    /// Where glass `glass` reads its blurred backdrop in its layer's target: its region as x,
    /// y, w and h in texels. `None` when it draws its fallback fill.
    pub(crate) fn backdrop_of(&self, glass: usize) -> Option<[f32; 4]> {
        let r = self.live_surface(glass)?.region;
        Some([r.x, r.y, r.w, r.h].map(|v| v as f32))
    }

    /// How many slots the ring's placed array has for the plan: one for each surface given a layer,
    /// in [`GlassPlan::surfaces`]' order.
    pub(crate) fn placed_count(&self) -> u32 {
        self.surfaces.len() as u32
    }

    /// Where glass `glass` is drawn from when it draws as glass: its slot in the placed array and its
    /// glass layer. `None` when it draws its fallback fill.
    pub(crate) fn placed(&self, glass: usize) -> Option<(u32, u8)> {
        let slot = self
            .surfaces
            .binary_search_by_key(&glass, |s| s.glass as usize);
        let surface = self.live_surface(glass)?;
        Some((slot.ok()? as u32, surface.layer))
    }

    /// The instance of each slot of the placed array, in order: each surface's, placed. One that
    /// turned to its fallback, when it was packed or over a secret picture, has no place, and nothing draws its slot.
    pub(crate) fn placed_instances(&self, scene: &Scene) -> impl Iterator<Item = GlassInstance> {
        self.surfaces.iter().map(|s| {
            let glass = s.glass as usize;
            let mut instance = glass_instance_of(&scene.glass[glass]);
            self.place(glass, &mut instance);
            instance
        })
    }

    /// The reach of the surface in slot `slot` of the placed array, which its instance does not hold: a
    /// length past the last rung's moves it alone.
    pub(crate) fn placed_reach(&self, slot: u32) -> PixelRect {
        let surface = self.surfaces.get(slot as usize);
        surface.map_or(PixelRect::EMPTY, |surface| surface.reach)
    }

    /// The surfaces of the layers whose blur is the last frame's.
    pub(crate) fn reused_surfaces(&self) -> usize {
        let reused = |s: &&GlassSurface| self.layers[usize::from(s.layer)].reused;
        let live = |s: &&GlassSurface| self.live_surface(s.glass as usize).is_some();
        self.surfaces.iter().filter(live).filter(reused).count()
    }

    /// The size of the page target that holds every strip [`GlassPlan::steps`] draws: empty when there is
    /// none.
    pub(crate) fn page_target(&self) -> Size {
        self.page
    }

    /// Strip `strip` of surface `surface`'s page, which [`GlassPlan::steps`] draws. `None` for no such strip,
    /// and in a frame that draws no page.
    pub(crate) fn strip(&self, surface: u16, strip: u16) -> Option<PageStrip> {
        PageStrip::of(self.surfaces.get(usize::from(surface))?, self.page, strip)
    }

    /// Whether [`GlassPlan::steps`] gives any step.
    pub(crate) fn has_steps(&self) -> bool {
        self.layers().iter().any(GlassLayer::has_steps)
    }

    /// Writes glass `glass`'s place in its layer's target into its instance, with the half-size
    /// texel of the surface at the place's corner; both 0 for one that draws its fallback fill. The
    /// packer calls it before the damage walk hashes the instance, so a place that moves is a
    /// change of the instance's bytes.
    pub(crate) fn place(&self, glass: usize, instance: &mut GlassInstance) {
        instance.backdrop = self.backdrop_of(glass).unwrap_or([0.0; 4]);
        let live = self.live_surface(glass);
        instance.backdrop_origin = live.map_or(0, |surface| pack_origin(surface.origin_half));
    }

    /// Notes each bound the frame reached, once.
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

    /// Gives `emit` the backdrop steps of every layer that is not reused, in order: each surface's strips,
    /// each strip's draws in draw order, and their shrink, then the layer's blur passes down, each over the regions that need that level, and
    /// up, each over the regions that read that rung. A layer whose surfaces read their backdrop as it
    /// is drawn has no blur pass.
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

    /// The passes over the page of `surface`: for each row of its strips, one that draws them and one that
    /// shrinks them. `keep`: its layer's level 0 holds an earlier surface's place.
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

    /// The blur passes of `layer`: down from level 0 to the deepest level a surface of it needs, then
    /// up to each rung a surface of it reads, from rung 1 on.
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

    /// `damage` grown by the pixels of each surface that draws as glass and whose reach it
    /// meets. Full damage stays full. A growth can pass `MAX_DAMAGE_PERCENT`
    /// ([`crate::damage::MAX_DAMAGE_PERCENT`]), so the caller checks it again on the grown region
    /// and draws a full frame past it (`DamageTracker::region_for_image`). A backend that draws every surface as its fallback quad
    /// does not call it: that quad reads no backdrop.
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

    /// The first walk: the glass layers and their surfaces.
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

    /// Glass `d` in the first walk: a surface of the open layer, the first of a new one, or a
    /// fallback fill drawn between.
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

    /// Places each surface's allocation in its layer's target, in rows, and sizes the target; then whether
    /// a surface that has a place reads rung 1.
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

    /// The second walk: each surface's backdrop runs and each layer's key.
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
            // Draw positions only rise: once past the last layer's start, nothing is a backdrop
            // and no cursor is read again.
            if d.position >= last {
                return;
            }
            // A picture whose slot holds no texture draws nothing on the screen either.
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

    /// The key of layer `i` before its draws: the frame's facts and what its surfaces read. Their reaches
    /// give every place in the target and hold the pixel a region rounds away.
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

    /// The surfaces whose backdrop holds `d`, as bits of their index: those of the layers from
    /// `open` on (which start after it) whose reach its `extent` meets. None of a full layer, and
    /// none of a layer when `d` is a shadow of the scene layer of the layer's first surface.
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

    /// Turns each surface of `members`, whose backdrop would hold a secret picture, to its fallback. The rest
    /// of its layer stays as it is; a layer with no surface left has no target.
    fn turn_solid(&mut self, members: u64) {
        let mut bits = members;
        while bits != 0 {
            let s = bits.trailing_zeros() as usize;
            bits &= bits - 1;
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

    /// Adds `d`, which draws inside `extent`, to the backdrop of each surface of `members`, and its `hash`
    /// to each one's layer key.
    fn add_draws(&mut self, (d, extent): (Drawn, PixelRect), members: u64, hash: u64) {
        let mut bits = members;
        while bits != 0 {
            let s = bits.trailing_zeros() as usize;
            bits &= bits - 1;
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

    /// Adds `d`, which draws inside `extent`, to surface `s`'s open run, or opens one.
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
        // Within the bound: a layer holds at most MAX_BACKDROP_INSTANCES draws, each at most
        // one run.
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

    /// The room of the surface and run lists.
    #[cfg(test)]
    pub(crate) fn capacities(&self) -> (usize, usize) {
        (self.surfaces.capacity(), self.runs.capacity())
    }
}

/// The first walk's state.
struct Grouping {
    /// What is drawn since the open layer's first surface, but the current scene layer's
    /// shadows.
    between: Region,
    /// The current scene layer's shadows.
    shadows: Region,
    scene_layer: u32,
    /// A layer is open.
    open: bool,
}

impl Grouping {
    /// The walk entered scene layer `layer`: the last one's shadows are drawn between.
    fn next_scene_layer(&mut self, layer: u32) {
        if self.open {
            for rect in self.shadows.rects() {
                self.between.add(*rect);
            }
        }
        self.shadows = Region::EMPTY;
        self.scene_layer = layer;
    }

    /// An instance of `extent` is drawn, other than a shadow.
    fn drawn(&mut self, extent: PixelRect) {
        if self.open {
            self.between.add(extent);
        }
    }
}

/// Rows of allocations, left to right, in a target at most `side` a side.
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

    /// The place of an allocation of `w` by `h`, or `None` when it does not fit.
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

    /// The target that holds every allocation placed.
    fn size(&self) -> Size {
        Size {
            w: self.width,
            h: self.y + self.row,
        }
    }
}

/// The instance cursors of the kinds the scene builds in order.
struct Cursors<S, L, G, C> {
    shadows: S,
    lines: L,
    glyphs: G,
    color_glyphs: C,
}

/// An instance taken from a cursor, or the kind whose instance is built from its index.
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
    /// The next instance of `kind`: each kind's batches are consecutive runs of its list, so the
    /// walk takes every instance of a cursor's kind in order.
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
    /// The hash of `d`'s instance as a backdrop draws it: glass as its fallback quad.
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

/// The damage module's hash of `instance` of `kind`; 0 for a cursor that ran dry, which a scene
/// never gives.
fn hash_of<T: Pod>(kind: Kind, instance: Option<&T>) -> u64 {
    instance.map_or(0, |i| hash_instance(kind, bytes_of(i)))
}

/// Calls `f` with each instance of `scene` in draw order.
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

/// Where `d` draws on a surface of `surface`: the damage module's extent of it.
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

/// Where anything drawn on a surface of `surface` can reach a pixel of `c`.
fn reach_on(c: &Clipped<Glass>, surface: Size) -> PixelRect {
    clipped_extent(NO_CLIP, Some(glass_reach(c)), surface)
}

/// `reach` at half size, rounded out to whole half-size texels, at the origin.
fn half_size(reach: PixelRect) -> PixelRect {
    let (x0, y0) = (reach.x / 2, reach.y / 2);
    PixelRect {
        x: 0,
        y: 0,
        w: (reach.x + reach.w).div_ceil(2) - x0,
        h: (reach.y + reach.h).div_ceil(2) - y0,
    }
}

/// Whether `a` and `b` share a pixel.
fn overlaps(a: PixelRect, b: PixelRect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Whether a rectangle of `region` shares a pixel with `rect`.
fn meets(region: &Region, rect: PixelRect) -> bool {
    region.rects().iter().any(|r| overlaps(*r, rect))
}

/// `key` chained with `word`: FNV-1a 64 of the two.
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
