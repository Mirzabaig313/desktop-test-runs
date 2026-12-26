use std::fmt;

use framebind_render::geometry::Rect;
use zeroize::DefaultIsZeroes;

use crate::hash::FxHashMap;

/// A glyph of a font at a size, sub-pixel bucket and weight.
///
/// Its `Debug` prints the size and weight only: the glyph id maps back to the character, and
/// the font and sub-pixel bucket to the text around it.
#[derive(Hash, Eq, PartialEq, Clone, Copy)]
pub(crate) struct GlyphKey {
    /// Which font of the painter's [`FontCollection`](crate::FontCollection) (0 is the primary).
    pub font_id: u32,
    /// The glyph id in that font.
    pub glyph: u16,
    /// Pixel size times 4, rounded.
    pub px_q: u16,
    /// Horizontal sub-pixel bucket, 0..4.
    pub subpx_x: u8,
    /// The weight drawn at (see [`crate::TextStyle::weight`]): a glyph of one weight is never
    /// drawn for another.
    pub weight: u16,
}

/// An icon (see [`crate::IconData`]) at a size: `icon` is the painter's id for the icon's
/// outlines (its view box, stroke and path data; see `crate::icon`), `px` the square mask's
/// side in pixels.
#[derive(Hash, Eq, PartialEq, Clone, Copy, Debug)]
pub(crate) struct IconKey {
    /// The painter's id for the icon's outlines.
    pub icon: u32,
    /// The square mask's side, in pixels.
    pub px: u16,
}

/// What an atlas entry holds: a glyph or an icon. Both share one atlas, so an icon follows the
/// same packing, eviction, wiping and uploads as a glyph and is drawn as one.
///
/// The atlas keeps glyphs and icons in two maps (see [`GlyphAtlas`]): a glyph lookup hashes and
/// compares a [`GlyphKey`] alone, as it did before icons came.
#[derive(Hash, Eq, PartialEq, Clone, Copy, Debug)]
pub(crate) enum AtlasKey {
    /// A glyph.
    Glyph(GlyphKey),
    /// An icon.
    Icon(IconKey),
}

impl From<GlyphKey> for AtlasKey {
    #[inline]
    fn from(key: GlyphKey) -> AtlasKey {
        AtlasKey::Glyph(key)
    }
}

impl From<IconKey> for AtlasKey {
    #[inline]
    fn from(key: IconKey) -> AtlasKey {
        AtlasKey::Icon(key)
    }
}

/// A rasterised glyph, plus where it sits relative to the pen: `left` pixels
/// right of it, `top` pixels above the baseline. `data` holds `w * h` pixels
/// of the atlas's format: one coverage byte each for the grey atlas, four
/// bytes of straight sRGB RGBA for the color atlas.
pub(crate) struct Bitmap {
    /// Width in pixels.
    pub w: u32,
    /// Height in pixels.
    pub h: u32,
    /// Pixels from the pen to the bitmap's left edge (negative: left of the pen).
    pub left: i32,
    /// Pixels from the baseline up to the bitmap's top edge (negative: below the baseline).
    pub top: i32,
    /// The pixels, row by row, in the atlas's format.
    pub data: Vec<u8>,
}

/// Where a cached glyph or icon is in the atlas, and where it sits relative to the pen.
///
/// Its `Debug` prints the size only, never its place in the atlas or its offsets from the pen.
#[derive(Clone, Copy)]
pub(crate) struct AtlasEntry {
    /// Source rectangle in atlas pixels (zero-sized for blank glyphs).
    pub uv: Rect,
    /// Pixels from the pen to the bitmap's left edge, as in [`Bitmap::left`].
    pub left: i32,
    /// Pixels from the baseline up to the bitmap's top edge, as in [`Bitmap::top`].
    pub top: i32,
}

/// One step of an atlas's upload stream, taken with [`GlyphAtlas::take_uploads`] and sent to
/// the GPU texture in order. The stream starts with a `Resize`.
///
/// Dropping a `Region` does not wipe its bytes:
/// [`TextPainter::take_uploads`](crate::TextPainter::take_uploads) moves them into
/// `framebind_render` uploads, which wipe them when they go. A caller that takes
/// this atlas's uploads itself wipes the region data it drops.
///
/// Its `Debug` prints sizes only: a region's width, height and byte length, never its place
/// or its pixels.
#[non_exhaustive]
pub enum AtlasUpload {
    /// The atlas is now `side` x `side`. A new atlas queues it with no full `Region` or
    /// `Clear` after it: its pixels are all zero, so the texture starts as zeros, and glyph
    /// regions come as glyphs are added. A grow follows it with one `Region`, the atlas as it
    /// was before; a queue collapsed into one upload, or a new texture
    /// ([`TextPainter::reupload_all`](crate::TextPainter::reupload_all)), with one full
    /// `Region`. A clear that shrinks the atlas, or that drops a `Resize` still
    /// queued, queues it again followed by a `Clear`.
    Resize(u32),
    /// Pixels to copy into the texture: `w` × `h` at (`x`, `y`), row by row, in the atlas's
    /// format (1 or 4 bytes a pixel).
    Region {
        /// Left edge, in pixels.
        x: u32,
        /// Top edge, in pixels.
        y: u32,
        /// Width in pixels.
        w: u32,
        /// Height in pixels.
        h: u32,
        /// The pixels.
        data: Vec<u8>,
    },
    /// Every pixel of the atlas is now zero (see
    /// [`TextPainter::clear_glyphs`](crate::TextPainter::clear_glyphs)): a blank atlas without
    /// a full region's bytes.
    Clear,
}

impl fmt::Debug for GlyphKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlyphKey")
            .field("px_q", &self.px_q)
            .field("weight", &self.weight)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AtlasEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AtlasEntry")
            .field("w", &self.uv.w)
            .field("h", &self.uv.h)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AtlasUpload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AtlasUpload::Resize(side) => f.debug_tuple("Resize").field(side).finish(),
            AtlasUpload::Region { w, h, data, .. } => f
                .debug_struct("Region")
                .field("w", w)
                .field("h", h)
                .field("len", &data.len())
                .finish_non_exhaustive(),
            AtlasUpload::Clear => f.write_str("Clear"),
        }
    }
}

/// The bytes of a new glyph's bitmap that cost one unit of [`crate::raster::work`]: copied into the
/// atlas.
const GLYPH_BYTES_A_UNIT: u64 = 4;

/// The bytes of the larger atlas that cost one unit when it grows: made new, copied into and
/// copied again for the upload, and the old ones, at most a quarter as many, wiped.
const GROWN_BYTES_A_UNIT: u64 = 8;

/// The bytes that cost one unit when an atlas of so many is packed again, or a queue of so many
/// is made one upload: the same, with all of the old
/// ones wiped or written over.
const REPACKED_BYTES_A_UNIT: u64 = 2;

/// Looking at one entry for whether it is stale.
const ENTRY_SEARCH_WORK: u64 = 5;

/// Packing one entry again, besides its bytes.
const ENTRY_PACK_WORK: u64 = 50;

/// A look for room starts no other pass over the entries once it has spent this much: about a third
/// of a frame's budget for new glyphs.
const LOOK_WORK: u64 = 500_000;

struct Shelf {
    y: u32,
    h: u32,
    x: u32,
}

/// Shelf packer. Every cell is one pixel wider and taller than its bitmap, so neighbours are
/// separated by at least one empty pixel, and the cells are laid out from the second row and
/// column, so the first row and column stay empty too. A glyph drawn scaled is read with a
/// linear filter, which reads one texel past each edge of its entry: that texel is always an
/// empty one, never a neighbour's coverage and never the atlas's clamped edge.
#[derive(Default)]
struct Packer {
    shelves: Vec<Shelf>,
    next_y: u32,
    /// Cells kept free for bitmaps that had found no room.
    kept: Vec<Cell>,
    /// So many of the first shelves are too full for a cell of `least_w` pixels.
    full: usize,
    /// No narrower cell is placed; 0 when that is not known.
    least_w: u32,
}

/// A cell of the atlas: a bitmap with its empty row and column.
#[derive(Clone, Copy)]
struct Cell {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Packer {
    /// One for cells of bitmaps of these widths.
    fn of_widths(widths: impl Iterator<Item = u32>) -> Self {
        Packer {
            least_w: widths.min().map_or(0, |w| w + 1),
            ..Packer::default()
        }
    }

    /// The top left of a free `w x h` area of an atlas `side` pixels wide, or `None` when none
    /// is left. The area has an empty pixel on each of its four sides inside the atlas.
    fn place(&mut self, side: u32, w: u32, h: u32) -> Option<(u32, u32)> {
        let (cw, ch) = (w + 1, h + 1);
        let own = |cell: &Cell| (cell.w, cell.h) == (cw, ch);
        let (x, y) = (self.take_kept(own))
            .or_else(|| self.place_cell(side.saturating_sub(1), cw, ch))
            .or_else(|| self.take_kept(|cell| cw <= cell.w && ch <= cell.h))?;
        Some((x + 1, y + 1))
    }

    /// The smallest of the cells kept free that `fits` says yes to, which is no longer kept.
    fn take_kept(&mut self, fits: impl Fn(&Cell) -> bool) -> Option<(u32, u32)> {
        let cells = self.kept.iter().enumerate().filter(|(_, cell)| fits(cell));
        let (at, _) = cells.min_by_key(|(_, cell)| cell.w * cell.h)?;
        let cell = self.kept.swap_remove(at);
        Some((cell.x, cell.y))
    }

    /// A cell to keep free for a bitmap of `w` by `h` pixels, if there is room.
    fn keep(&mut self, side: u32, w: u32, h: u32) -> Option<Cell> {
        let (w, h) = (w + 1, h + 1);
        let (x, y) = self.place_cell(side.saturating_sub(1), w, h)?;
        Some(Cell { x, y, w, h })
    }

    /// The top left of a free `cw x ch` cell in a square of `side` pixels.
    fn place_cell(&mut self, side: u32, cw: u32, ch: u32) -> Option<(u32, u32)> {
        if cw > side || ch > side {
            return None;
        }
        let least_w = self.least_w.max(1);
        let is_full = |s: &Shelf| s.x + least_w > side;
        while self.shelves.get(self.full).is_some_and(is_full) {
            self.full += 1;
        }
        for s in &mut self.shelves[self.full..] {
            if ch <= s.h && s.x + cw <= side {
                let at = (s.x, s.y);
                s.x += cw;
                return Some(at);
            }
        }
        if self.next_y + ch > side {
            return None;
        }
        let y = self.next_y;
        self.shelves.push(Shelf { y, h: ch, x: cw });
        self.next_y += ch;
        Some((0, y))
    }
}

/// So many bitmaps that found no room have a cell kept for them when the atlas is packed again.
const MAX_KEPT_CELLS: usize = 64;

/// The bitmaps that found no room, with their sizes, height before width, the lowest first: at most
/// [`MAX_KEPT_CELLS`].
#[derive(Default)]
struct Refused(Vec<((u32, u32), AtlasKey)>);

impl Refused {
    /// Notes the one of `key`, of `w` by `h` pixels. Returns whether it is kept, and was not there.
    fn note(&mut self, key: AtlasKey, w: u32, h: u32) -> bool {
        let entry = ((h, w), key);
        let at = self.0.partition_point(|&(size, _)| size <= entry.0);
        if at == MAX_KEPT_CELLS || self.0.contains(&entry) {
            return false;
        }
        self.0.insert(at, entry);
        self.0.truncate(MAX_KEPT_CELLS);
        true
    }
}

struct Slot {
    entry: AtlasEntry,
    /// Pixel rectangle in the atlas; `w == 0` means blank (not packed).
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    last_used: u64,
}

/// A square glyph atlas: a shelf packer with least-recently-used eviction, a
/// CPU copy of its pixels and the queue of uploads for the GPU texture.
pub struct GlyphAtlas {
    size: u32,
    /// The side it starts at, and goes back to when cleared.
    initial: u32,
    max: u32,
    /// Bytes per pixel: 1 (grey coverage) or 4 (RGBA).
    bpp: u32,
    pixels: Vec<u8>,
    packer: Packer,
    /// Looked up for every glyph of every frame: hashed with [`FxHashMap`]'s hasher, not
    /// SipHash (glyph keys are the framework's, see [`crate::hash`]).
    entries: FxHashMap<GlyphKey, Slot>,
    /// Icons, in a map of their own: a glyph lookup (the hot one) hashes and compares glyph
    /// keys alone. Every rule below (packing, eviction, wiping) treats both maps as one.
    icons: FxHashMap<IconKey, Slot>,
    frame: u64,
    generation: u64,
    uploads: Vec<AtlasUpload>,
    /// Bytes of region data in `uploads`.
    queued_bytes: usize,
    /// What making room and copying pixels cost since [`GlyphAtlas::take_work`].
    work: u64,
    /// The entries that take room, by when they were last used.
    taken: Taken,
    /// Packing it again was looked at and makes no room: until another bitmap is placed, or a
    /// smaller one finds none.
    is_tight: bool,
    /// The frame it was last packed again in. Once a frame is the most: entries move, and what is
    /// drawn is drawn once more for it, not twice.
    packed_in: Option<u64>,
    /// At its largest side it is packed again by [`GlyphAtlas::make_room`] alone, before a frame
    /// draws, and not for a bitmap that finds no room.
    packs_first: bool,
    /// The bitmaps that found no room since it was last packed.
    refused: Refused,
    /// The frame that last looked whether packing it again makes room, and for how many bitmaps.
    looked_in: Option<(u64, usize)>,
    /// Packing it again would have made room for that one: [`GlyphAtlas::make_room`] looks again.
    waits_for_pack: bool,
}

/// How many entries have pixels in the atlas. A blank one takes no room, so it is in no count.
#[derive(Default)]
struct Taken {
    all: usize,
    /// Those used in this frame.
    used: usize,
    /// Those used neither in this frame nor in the one before: the next bitmap that finds no room
    /// evicts them.
    stale: usize,
}

impl Taken {
    /// Counts `slot`, last used at `last_used`, in or out as of `frame`.
    fn count(&mut self, slot: &Slot, frame: u64, is_added: bool) {
        if slot.w == 0 {
            return;
        }
        let add = |count: &mut usize| {
            *count = if is_added {
                *count + 1
            } else {
                count.saturating_sub(1)
            };
        };
        add(&mut self.all);
        if slot.last_used == frame {
            add(&mut self.used);
        } else if slot.last_used + 1 < frame {
            add(&mut self.stale);
        }
    }
}

impl GlyphAtlas {
    /// A grey (coverage) atlas whose square side starts at `initial` px and
    /// grows to at most `max` px.
    pub(crate) fn new(initial: u32, max: u32) -> Self {
        GlyphAtlas::with_bpp(initial, max, 1)
    }

    /// A color atlas of straight sRGB RGBA pixels (4 bytes each), for
    /// color glyphs; sizes as in [`GlyphAtlas::new`].
    pub(crate) fn new_color(initial: u32, max: u32) -> Self {
        GlyphAtlas::with_bpp(initial, max, 4)
    }

    fn with_bpp(initial: u32, max: u32, bpp: u32) -> Self {
        let max = max.max(1);
        let size = initial.clamp(1, max);
        let mut atlas = GlyphAtlas {
            size,
            initial: size,
            max,
            bpp,
            pixels: vec![0; area(size, bpp)],
            packer: Packer::default(),
            entries: FxHashMap::default(),
            icons: FxHashMap::default(),
            frame: 0,
            generation: 0,
            uploads: Vec::new(),
            queued_bytes: 0,
            work: 0,
            taken: Taken::default(),
            is_tight: false,
            packed_in: None,
            packs_first: false,
            refused: Refused::default(),
            looked_in: None,
            waits_for_pack: false,
        };
        // The upload stream alone tells the backend the texture size.
        atlas.uploads.push(AtlasUpload::Resize(size));
        atlas
    }

    /// The work spent since the last call, in the units of [`crate::raster::work`]: the pixels
    /// copied for the glyphs put in, and for an atlas that grew, was packed again or had its queue
    /// made one upload, and the entries looked through for stale ones.
    pub(crate) fn take_work(&mut self) -> u64 {
        std::mem::take(&mut self.work)
    }

    /// Bytes per pixel of bitmap data and region uploads: 1 or 4.
    pub fn bytes_per_pixel(&self) -> u32 {
        self.bpp
    }

    /// The largest side the atlas may grow to, in pixels.
    pub fn max_size(&self) -> u32 {
        self.max
    }

    /// Number of cached glyphs and icons, blank ones included.
    pub fn len(&self) -> usize {
        self.entries.len() + self.icons.len()
    }

    /// The room of the glyph table and the icon table, for tests that a wipe frees them.
    #[cfg(test)]
    pub(crate) fn table_capacities(&self) -> (usize, usize) {
        (self.entries.capacity(), self.icons.capacity())
    }

    /// Whether no glyph or icon is cached.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The LRU clock (see [`GlyphAtlas::begin_frame`]).
    pub(crate) fn frame(&self) -> u64 {
        self.frame
    }

    /// Sets the LRU clock, so an atlas that shares frames with another one
    /// ages its entries with it.
    pub(crate) fn set_frame(&mut self, frame: u64) {
        if frame == self.frame {
            return;
        }
        // After more than one frame, those of this atlas's last one are stale too.
        let kept = if frame == self.frame + 1 {
            self.taken.used
        } else {
            0
        };
        self.taken.stale = self.taken.all - kept;
        self.taken.used = 0;
        self.frame = frame;
    }

    /// Whether a full atlas is packed again only by [`GlyphAtlas::make_room`].
    pub(crate) fn set_packs_first(&mut self, packs_first: bool) {
        self.packs_first = packs_first;
    }

    /// Before a frame draws, for a bitmap that found no room in the one before: evicts the entries
    /// that neither used and packs the rest again, or packs all more tightly if that makes room. It moves pixels
    /// of the size of the atlas, several times: at the end of a frame it would come on top of all
    /// that the frame drew, and what was drawn would have to be drawn again.
    pub(crate) fn make_room(&mut self) {
        if self.size < self.max {
            return;
        }
        let evicted = self.taken.stale > 0 && self.evict_stale();
        // Looked at again: more may have been placed since the look that asked for this.
        if std::mem::take(&mut self.waits_for_pack) {
            self.is_tight = false;
        }
        let cells = self.cells_to_keep(evicted);
        if evicted || !cells.is_empty() {
            self.repack(&cells);
        }
    }

    /// Whether a bitmap that finds no room now may get some in a later frame: there are entries that
    /// this frame did not use, or packing again may help.
    pub(crate) fn may_make_room_later(&self) -> bool {
        self.taken.used < self.taken.all || self.waits_for_pack || self.may_be_loose()
    }

    /// Whether this frame left more than a sixteenth of the entries unused: worth packing the atlas
    /// again for letters that are drawn, but from another sub-pixel position.
    pub(crate) fn has_much_unused(&self) -> bool {
        (self.taken.all - self.taken.used) * 16 > self.taken.all
    }

    /// The same at the start of the next frame, of those that neither used.
    pub(crate) fn has_much_stale(&self) -> bool {
        self.taken.stale * 16 > self.taken.all
    }

    /// Whether a bitmap of `w` by `h` pixels fits the atlas at its largest side with nothing else
    /// in it.
    pub(crate) fn can_hold(&self, w: u32, h: u32) -> bool {
        // The empty first row and column, and the empty pixel past the bitmap.
        w.max(h).saturating_add(2) <= self.max
    }

    /// Changes whenever existing entries move or are dropped (a repack, at
    /// most one a frame); growing keeps pixel positions and does not change it. A
    /// `uv` copied into a `Scene` before a change is stale, so callers must
    /// compare this before and after building a scene and rebuild the scene
    /// once if it changed during the build.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Discards queued uploads and queues the whole atlas again (`Resize`
    /// plus one full `Region`). Call whenever the GPU texture is recreated,
    /// and while no surface exists.
    pub(crate) fn reupload_all(&mut self) {
        self.drop_uploads();
        self.uploads.push(AtlasUpload::Resize(self.size));
        self.push_full_region(self.pixels.clone());
    }

    /// The atlas's side now, in pixels: it starts at the initial side and doubles, up to
    /// [`GlyphAtlas::max_size`], as glyphs need room.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Forgets every glyph and wipes the pixels: the CPU copy, the regions queued and not
    /// taken yet, and (through an [`AtlasUpload::Clear`] queued in their place) the GPU
    /// texture. Which glyphs were drawn can tell what text was shown. The generation changes,
    /// as entries are dropped.
    ///
    /// The atlas also goes back to its initial size, and allocates nothing as large as
    /// itself: the host calls this under memory pressure too. It grows again as text needs.
    pub(crate) fn clear(&mut self) {
        // A resize not taken yet is the only word the backend gets of the texture's size (a new
        // atlas, or one queued again for a new surface): it is queued again, ahead of the
        // clear, as is one to the smaller size.
        let resized = self.drop_uploads() || self.size != self.initial;
        if self.size == self.initial {
            wipe(&mut self.pixels);
        } else {
            let mut old =
                std::mem::replace(&mut self.pixels, vec![0; area(self.initial, self.bpp)]);
            wipe(&mut old);
            self.size = self.initial;
        }
        if resized {
            self.uploads.push(AtlasUpload::Resize(self.size));
        }
        self.uploads.push(AtlasUpload::Clear);
        // New tables, not cleared ones: a cleared table keeps every key in its memory, and
        // the keys are the glyphs of what was shown. The old tables are freed (an app's
        // allocator wipes freed memory) and the next draws grow new ones.
        drop(std::mem::take(&mut self.entries));
        drop(std::mem::take(&mut self.icons));
        self.packer = Packer::default();
        self.taken = Taken::default();
        self.is_tight = false;
        self.refused = Refused::default();
        self.waits_for_pack = false;
        self.generation += 1;
    }

    /// Wipes and drops every queued upload. True when a resize was among them.
    fn drop_uploads(&mut self) -> bool {
        let mut resized = false;
        for upload in &mut self.uploads {
            match upload {
                AtlasUpload::Region { data, .. } => wipe(data),
                AtlasUpload::Resize(_) => resized = true,
                AtlasUpload::Clear => {}
            }
        }
        self.uploads.clear();
        self.queued_bytes = 0;
        resized
    }

    /// Advances the LRU clock.
    /// [`TextPainter::begin_frame`](crate::TextPainter::begin_frame) calls it: call that once per
    /// frame, before drawing, and not this, which renews no budget for new glyphs.
    pub fn begin_frame(&mut self) {
        self.set_frame(self.frame + 1);
    }

    /// Moves out the uploads queued since the last call, in the order the texture must get
    /// them (see [`AtlasUpload`] on wiping their bytes).
    pub fn take_uploads(&mut self) -> Vec<AtlasUpload> {
        self.queued_bytes = 0;
        std::mem::take(&mut self.uploads)
    }

    /// Returns the cached entry, or rasterises (once) and packs it. `None`
    /// when the rasteriser has nothing or the atlas is full at its maximum size.
    #[cfg(test)]
    pub(crate) fn get_or_insert(
        &mut self,
        key: impl Into<AtlasKey>,
        raster: impl FnOnce() -> Option<Bitmap>,
    ) -> Option<AtlasEntry> {
        let key = key.into();
        if let Some(entry) = self.get(key) {
            return Some(entry);
        }
        self.insert(key, raster()?)
    }

    /// How much of the atlas at its largest side is taken, with the empty row and column of each
    /// entry: at most 1.
    #[cfg(test)]
    pub(crate) fn taken_share(&self) -> f32 {
        let slots = self.entries.values().chain(self.icons.values());
        let cells = slots.filter(|s| s.w > 0).map(|s| (s.w + 1) * (s.h + 1));
        cells.sum::<u32>() as f32 / area(self.max - 1, 1) as f32
    }

    /// The CPU copy of the atlas's pixels.
    #[cfg(test)]
    pub(crate) fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Whether `key` is cached, without marking it used.
    #[cfg(test)]
    pub(crate) fn contains(&self, key: impl Into<AtlasKey>) -> bool {
        match key.into() {
            AtlasKey::Glyph(k) => self.entries.contains_key(&k),
            AtlasKey::Icon(k) => self.icons.contains_key(&k),
        }
    }

    /// The cached entry, marked as used this frame. Inlined, so a [`GlyphKey`] goes straight
    /// to the glyph map.
    #[inline]
    pub(crate) fn get(&mut self, key: impl Into<AtlasKey>) -> Option<AtlasEntry> {
        let slot = slot_mut(&mut self.entries, &mut self.icons, key.into())?;
        if slot.last_used != self.frame {
            self.taken.count(slot, self.frame, false);
            slot.last_used = self.frame;
            self.taken.count(slot, self.frame, true);
        }
        Some(slot.entry)
    }

    /// Puts `slot` in the table `key` belongs in, in place of any slot it had.
    fn put(&mut self, key: AtlasKey, slot: Slot) {
        self.taken.count(&slot, self.frame, true);
        let old = match key {
            AtlasKey::Glyph(k) => self.entries.insert(k, slot),
            AtlasKey::Icon(k) => self.icons.insert(k, slot),
        };
        if let Some(old) = old {
            self.taken.count(&old, self.frame, false);
        }
    }

    /// Packs `bmp` (replacing any entry for `key`). `None` when its data does
    /// not match its size and the atlas's format, or it does not fit even at
    /// the maximum size; the refused bitmap's bytes are wiped, as every copy the atlas lets go
    /// of is.
    pub(crate) fn insert(
        &mut self,
        key: impl Into<AtlasKey>,
        mut bmp: Bitmap,
    ) -> Option<AtlasEntry> {
        let key = key.into();
        let expected = (bmp.w as usize)
            .checked_mul(bmp.h as usize)
            .and_then(|n| n.checked_mul(self.bpp as usize));
        // Cannot fit even in an empty atlas at max size: do not evict or grow for it.
        let refused = expected != Some(bmp.data.len()) || bmp.w >= self.max || bmp.h >= self.max;
        if refused {
            wipe(&mut bmp.data);
            return None;
        }
        if bmp.w == 0 || bmp.h == 0 {
            let entry = AtlasEntry {
                uv: Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                },
                left: bmp.left,
                top: bmp.top,
            };
            let slot = Slot {
                entry,
                x: 0,
                y: 0,
                w: 0,
                h: 0,
                last_used: self.frame,
            };
            self.put(key, slot);
            return Some(entry);
        }
        let Some((x, y)) = self.place(key, bmp.w, bmp.h) else {
            wipe(&mut bmp.data);
            return None;
        };
        self.work += bmp.data.len() as u64 / GLYPH_BYTES_A_UNIT;
        self.blit(x, y, bmp.w, bmp.h, &bmp.data);
        self.push_region(AtlasUpload::Region {
            x,
            y,
            w: bmp.w,
            h: bmp.h,
            data: bmp.data,
        });
        let entry = AtlasEntry {
            uv: Rect {
                x: x as f32,
                y: y as f32,
                w: bmp.w as f32,
                h: bmp.h as f32,
            },
            left: bmp.left,
            top: bmp.top,
        };
        let slot = Slot {
            entry,
            x,
            y,
            w: bmp.w,
            h: bmp.h,
            last_used: self.frame,
        };
        self.put(key, slot);
        Some(entry)
    }

    /// Finds room: pack, else evict stale entries and repack, else grow, else, at the largest
    /// size, repack what is there more tightly.
    fn place(&mut self, key: AtlasKey, w: u32, h: u32) -> Option<(u32, u32)> {
        let mut evicted = false;
        let waits = self.packs_first && self.size >= self.max;
        loop {
            if let Some(at) = self.packer.place(self.size, w, h) {
                self.is_tight = false;
                return Some(at);
            }
            if !evicted && !waits {
                evicted = true;
                if self.taken.stale > 0 && self.evict_stale() {
                    self.repack(&[]);
                    continue;
                }
            }
            if self.size < self.max {
                self.grow();
                continue;
            }
            if self.refused.note(key, w, h) {
                self.is_tight = false;
            }
            // A page of glyphs without room does not have each of them look: one a frame does, and
            // without a budget, where no later frame is asked for, each time they have doubled.
            let has_looked = (self.looked_in).is_some_and(|(frame, count)| {
                frame == self.frame && (self.packs_first || self.refused.0.len() < 2 * count)
            });
            let is_packed = self.packed_in == Some(self.frame);
            if has_looked || is_packed {
                return None;
            }
            let cells = self.cells_to_keep(false);
            if cells.is_empty() {
                return None;
            }
            if self.packs_first {
                self.waits_for_pack = true;
                return None;
            }
            self.repack(&cells);
        }
    }

    /// Whether a look at packing it again may find room.
    fn may_be_loose(&self) -> bool {
        self.size >= self.max && !self.is_tight && !self.refused.0.is_empty()
    }

    /// The sizes of bitmaps that found no room, the tallest first, that get some when the atlas is
    /// packed again with a cell kept for each: glyphs that came in a mixed order leave shelves half
    /// used. None when that was looked at and nothing changed since, unless entries were `evicted`.
    ///
    /// Looked for among all of them, then among the lower half, a quarter and so on to the lowest,
    /// and then the same from the narrowest: the first that all fit. The look ends at
    /// [`LOOK_WORK`], so in an atlas of very many entries not all of these are tried.
    fn cells_to_keep(&mut self, evicted: bool) -> Vec<(u32, u32)> {
        if self.refused.0.is_empty() || !(evicted || self.may_be_loose()) {
            return Vec::new();
        }
        self.is_tight = true;
        self.looked_in = Some((self.frame, self.refused.0.len()));
        let mut entries: Vec<(u32, u32)> = (self.entries.values().chain(self.icons.values()))
            .filter(|s| s.w > 0)
            .map(|s| (s.h, s.w))
            .collect();
        entries.sort_unstable_by_key(|&size| std::cmp::Reverse(size));
        let lowest: Vec<_> = self.refused.0.iter().map(|&(size, _)| size).collect();
        let mut narrowest = lowest.clone();
        narrowest.sort_unstable_by_key(|&(h, w)| (w, h));
        let mut spent = 0;
        for (from, sizes) in [lowest, narrowest].iter().enumerate() {
            // All of them are the same ones from both ends.
            let mut count = sizes.len() >> from;
            while count > 0 {
                if spent >= LOOK_WORK {
                    return Vec::new();
                }
                let work = (entries.len() + count) as u64 * ENTRY_PACK_WORK;
                spent += work;
                self.work += work;
                let mut cells = sizes[..count].to_vec();
                cells.sort_unstable_by_key(|&size| std::cmp::Reverse(size));
                if self.fit_together(&entries, &cells) {
                    return cells;
                }
                count /= 2;
            }
        }
        Vec::new()
    }

    /// Whether an empty atlas takes `entries` and `cells`, the tallest first; both are in that
    /// order.
    fn fit_together(&self, entries: &[(u32, u32)], cells: &[(u32, u32)]) -> bool {
        let widths = entries.iter().chain(cells).map(|&(_, w)| w);
        let mut packer = Packer::of_widths(widths);
        let mut fits = |(h, w): (u32, u32)| packer.place(self.size, w, h).is_some();
        let mut cells = cells.iter().peekable();
        for &entry in entries {
            while let Some(&cell) = cells.next_if(|&&cell| cell > entry) {
                if !fits(cell) {
                    return false;
                }
            }
            if !fits(entry) {
                return false;
            }
        }
        cells.all(|&cell| fits(cell))
    }

    /// Drops the entries (glyphs and icons) not used in the last two frames. Returns whether there
    /// were any.
    fn evict_stale(&mut self) -> bool {
        let frame = self.frame;
        let before = self.len();
        self.work += before as u64 * ENTRY_SEARCH_WORK;
        self.entries.retain(|_, s| s.last_used + 1 >= frame);
        self.icons.retain(|_, s| s.last_used + 1 >= frame);
        self.len() != before
    }

    /// Packs the entries again from an empty atlas, the tallest first, with a cell kept for each of
    /// `cells`, sizes in the same order. They move, so the generation changes.
    fn repack(&mut self, cells: &[(u32, u32)]) {
        let frame = self.frame;
        self.work += area(self.size, self.bpp) as u64 / REPACKED_BYTES_A_UNIT
            + self.len() as u64 * ENTRY_PACK_WORK;
        let (side, bpp) = (self.size as usize, self.bpp as usize);
        let mut fresh = vec![0u8; area(self.size, self.bpp)];
        let glyphs = self.entries.iter().map(|(k, s)| (AtlasKey::Glyph(*k), s));
        let icons = self.icons.iter().map(|(k, s)| (AtlasKey::Icon(*k), s));
        let mut keys: Vec<(AtlasKey, (u32, u32, u32, u32))> = glyphs
            .chain(icons)
            .filter(|(_, s)| s.w > 0)
            .map(|(k, s)| (k, (s.h, s.w, s.y, s.x)))
            .collect();
        let widths = (keys.iter().map(|&(_, (_, w, ..))| w)).chain(cells.iter().map(|&(_, w)| w));
        let mut packer = Packer::of_widths(widths);
        // Tallest first packs shelves tightly; old position breaks ties so the result is stable.
        keys.sort_by_key(|&(_, (h, w, y, x))| (std::cmp::Reverse(h), std::cmp::Reverse(w), y, x));
        self.refused = Refused::default();
        let mut to_keep = cells.iter().peekable();
        let mut kept = Vec::new();
        for (key, (h, w, ..)) in keys {
            while let Some(&(h, w)) = to_keep.next_if(|&&size| size > (h, w)) {
                kept.extend(packer.keep(self.size, w, h));
            }
            let Some(slot) = slot_mut(&mut self.entries, &mut self.icons, key) else {
                continue;
            };
            match packer.place(self.size, slot.w, slot.h) {
                Some((nx, ny)) => {
                    let row_bytes = slot.w as usize * bpp;
                    for row in 0..slot.h as usize {
                        let src = ((slot.y as usize + row) * side + slot.x as usize) * bpp;
                        let dst = ((ny as usize + row) * side + nx as usize) * bpp;
                        fresh[dst..dst + row_bytes]
                            .copy_from_slice(&self.pixels[src..src + row_bytes]);
                    }
                    slot.x = nx;
                    slot.y = ny;
                    slot.entry.uv.x = nx as f32;
                    slot.entry.uv.y = ny as f32;
                }
                None => {
                    // Rare, after an eviction: what fitted in another order may not in this one.
                    // The glyph is a new one again.
                    match key {
                        AtlasKey::Glyph(k) => self.entries.remove(&k),
                        AtlasKey::Icon(k) => self.icons.remove(&k),
                    };
                }
            }
        }
        for &(h, w) in to_keep {
            kept.extend(packer.keep(self.size, w, h));
        }
        packer.kept = kept;
        // Narrower ones may come from here on.
        (packer.full, packer.least_w) = (0, 0);
        // The old block takes the new pixels, for the upload: nothing of what it held is left, and
        // one block of the size of the atlas is made and not two.
        let mut old = std::mem::replace(&mut self.pixels, fresh);
        old.copy_from_slice(&self.pixels);
        self.packer = packer;
        self.taken = Taken::default();
        for slot in self.entries.values().chain(self.icons.values()) {
            self.taken.count(slot, frame, true);
        }
        self.is_tight = false;
        self.packed_in = Some(frame);
        self.waits_for_pack = false;
        self.generation += 1;
        self.push_full_region(old);
    }

    /// Doubles the side. The new texture starts as zeros, so the old pixels are all it needs: they
    /// go as one region, and with them the regions still queued, which they hold.
    fn grow(&mut self) {
        let old_side = self.size;
        let new = (self.size * 2).min(self.max);
        let bpp = self.bpp as usize;
        let (old_row, new_row) = (self.size as usize * bpp, new as usize * bpp);
        self.work += area(new, self.bpp) as u64 / GROWN_BYTES_A_UNIT;
        let mut bigger = vec![0u8; area(new, self.bpp)];
        for row in 0..self.size as usize {
            bigger[row * new_row..row * new_row + old_row]
                .copy_from_slice(&self.pixels[row * old_row..(row + 1) * old_row]);
        }
        let old = std::mem::replace(&mut self.pixels, bigger);
        self.size = new;
        // The shelves are longer now.
        self.packer.full = 0;
        self.drop_uploads();
        self.uploads.push(AtlasUpload::Resize(new));
        self.push_region(AtlasUpload::Region {
            x: 0,
            y: 0,
            w: old_side,
            h: old_side,
            data: old,
        });
    }

    fn push_full_region(&mut self, data: Vec<u8>) {
        self.push_region(AtlasUpload::Region {
            x: 0,
            y: 0,
            w: self.size,
            h: self.size,
            data,
        });
    }

    /// Queues a region. When the queued regions add up to more than two
    /// copies of the atlas (nobody has taken them for a while), they collapse
    /// into one full region after the last resize, which rebuilds the same
    /// texture. So the queue stays under three atlas copies, and the copy is
    /// made at most once per atlas-worth of new pixels.
    fn push_region(&mut self, region: AtlasUpload) {
        if let AtlasUpload::Region { data, .. } = &region {
            self.queued_bytes += data.len();
        }
        self.uploads.push(region);
        if self.queued_bytes > 2 * area(self.size, self.bpp) {
            self.work += self.queued_bytes as u64 / REPACKED_BYTES_A_UNIT;
            // The last resize queued is to the current size.
            if self.drop_uploads() {
                self.uploads.push(AtlasUpload::Resize(self.size));
            }
            self.queued_bytes = self.pixels.len();
            self.uploads.push(AtlasUpload::Region {
                x: 0,
                y: 0,
                w: self.size,
                h: self.size,
                data: self.pixels.clone(),
            });
        }
    }

    fn blit(&mut self, x: u32, y: u32, w: u32, h: u32, data: &[u8]) {
        let (side, bpp) = (self.size as usize, self.bpp as usize);
        let row_bytes = w as usize * bpp;
        for row in 0..h as usize {
            let dst = ((y as usize + row) * side + x as usize) * bpp;
            self.pixels[dst..dst + row_bytes]
                .copy_from_slice(&data[row * row_bytes..(row + 1) * row_bytes]);
        }
    }
}

/// The slot of `key` in the glyph map or the icon map.
#[inline]
fn slot_mut<'a>(
    glyphs: &'a mut FxHashMap<GlyphKey, Slot>,
    icons: &'a mut FxHashMap<IconKey, Slot>,
    key: AtlasKey,
) -> Option<&'a mut Slot> {
    match key {
        AtlasKey::Glyph(k) => glyphs.get_mut(&k),
        AtlasKey::Icon(k) => icons.get_mut(&k),
    }
}

/// The pixels and the regions still queued are wiped when the atlas goes (the app's end, or a
/// painter dropped): which glyphs were drawn can tell what text was shown.
impl Drop for GlyphAtlas {
    fn drop(&mut self) {
        wipe(&mut self.pixels);
        self.drop_uploads();
    }
}

/// Zeroes `values` (pixels, coverage, or a region's data) before they are freed or reused:
/// which glyphs were drawn can tell what text was shown. The rasteriser's own buffers use it
/// too. One fill, then a barrier the compiler must assume reads the zeros, so that they are not
/// removed as dead stores: `zeroize`'s own wipe writes byte by byte, about a quarter of a
/// nanosecond each.
pub(crate) fn wipe<Z: DefaultIsZeroes>(values: &mut [Z]) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + std::mem::size_of_val(values)));
    values.fill(Z::default());
    zeroize::optimization_barrier(&*values);
}

#[cfg(test)]
thread_local! {
    /// Bytes [`wipe`] has zeroed on this thread, for tests that each copy is wiped.
    static WIPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts `bytes` as wiped, for buffers that cannot go through [`wipe`] (see
/// `colr::path::overwrite`).
#[cfg(test)]
pub(crate) fn count_wiped(bytes: usize) {
    WIPED.with(|w| w.set(w.get() + bytes));
}

/// The bytes [`wipe`] zeroes on this thread while `f` runs.
#[cfg(test)]
pub(crate) fn wiped_by(f: impl FnOnce()) -> usize {
    WIPED.with(|w| w.set(0));
    f();
    WIPED.with(std::cell::Cell::get)
}

/// Bytes of a square of `side` pixels of `bpp` bytes.
fn area(side: u32, bpp: u32) -> usize {
    side as usize * side as usize * bpp as usize
}

#[cfg(test)]
mod tests;
