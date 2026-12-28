use std::fmt;

use framebind_render::geometry::Rect;
use zeroize::DefaultIsZeroes;

use crate::hash::FxHashMap;

/// A glyph of a font at a size, sub-pixel bucket and weight.
///
/// `Debug` prints the size and weight only, because the rest maps back to the text.
#[derive(Hash, Eq, PartialEq, Clone, Copy)]
pub(crate) struct GlyphKey {
    /// Its font in the painter's [`FontCollection`](crate::FontCollection).
    pub font_id: u32,
    pub glyph: u16,
    /// Pixel size times 4, rounded.
    pub px_q: u16,
    /// Horizontal sub-pixel bucket, 0..4.
    pub subpx_x: u8,
    /// The weight drawn at (see [`crate::TextStyle::weight`]).
    pub weight: u16,
}

/// An icon at a size. `icon` is the painter's id for its outlines (see `crate::icon`), `px` the
/// side of its square mask.
#[derive(Hash, Eq, PartialEq, Clone, Copy, Debug)]
pub(crate) struct IconKey {
    pub icon: u32,
    pub px: u16,
}

/// A glyph or an icon. Both share one atlas, but each kind has its own map in [`GlyphAtlas`].
#[derive(Hash, Eq, PartialEq, Clone, Copy, Debug)]
pub(crate) enum AtlasKey {
    Glyph(GlyphKey),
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

/// A rasterised glyph and its place relative to the pen.
pub(crate) struct Bitmap {
    pub w: u32,
    pub h: u32,
    /// Pixels from the pen to the left edge, negative to the left of the pen.
    pub left: i32,
    /// Pixels from the baseline up to the top edge, negative below the baseline.
    pub top: i32,
    /// `w * h` pixels, row by row: one coverage byte each for the grey atlas, straight sRGB RGBA
    /// for the colour atlas.
    pub data: Vec<u8>,
}

/// Where a cached glyph or icon is in the atlas, and its place relative to the pen. `Debug` prints
/// the size only.
#[derive(Clone, Copy)]
pub(crate) struct AtlasEntry {
    /// Source rectangle in atlas pixels, zero-sized for a blank glyph.
    pub uv: Rect,
    /// As in [`Bitmap::left`].
    pub left: i32,
    /// As in [`Bitmap::top`].
    pub top: i32,
}

/// One step of an atlas's upload stream. Apply the steps to the GPU texture in order. The stream
/// starts with a `Resize`.
///
/// Dropping a `Region` does not wipe its bytes.
/// [`TextPainter::take_uploads`](crate::TextPainter::take_uploads) moves them into
/// `framebind_render` uploads, which wipe themselves. A caller that takes this atlas's uploads
/// itself has to wipe them.
///
/// `Debug` prints sizes only.
#[non_exhaustive]
pub enum AtlasUpload {
    /// The atlas is now `side` x `side`, and the texture starts as zeros. Unless the atlas is new
    /// and empty, a `Region` or a `Clear` follows.
    Resize(u32),
    /// Pixels to copy into the texture: `w` × `h` at (`x`, `y`), row by row, in the atlas's format
    /// (1 or 4 bytes a pixel).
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
    /// Every pixel of the atlas is now zero.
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

/// Bytes of a new bitmap copied into the atlas per unit of [`crate::raster::work`].
const GLYPH_BYTES_A_UNIT: u64 = 4;

/// Bytes of the larger atlas per unit when it grows.
const GROWN_BYTES_A_UNIT: u64 = 8;

/// Bytes of the atlas per unit when it is packed again, or of a queue that is made one upload.
const REPACKED_BYTES_A_UNIT: u64 = 2;

/// Checking whether one entry is stale.
const ENTRY_SEARCH_WORK: u64 = 5;

/// Packing one entry again, besides its bytes.
const ENTRY_PACK_WORK: u64 = 50;

/// [`GlyphAtlas::cells_to_keep`] starts no other pass once it has spent this much, about a third of
/// a frame's budget.
const LOOK_WORK: u64 = 500_000;

struct Shelf {
    y: u32,
    h: u32,
    x: u32,
}

/// Shelf packer. Every cell is one pixel wider and taller than its bitmap, and the first row and
/// column of the atlas stay empty. A scaled glyph is read with a linear filter, which reads one
/// texel past each edge, and that texel must be empty.
#[derive(Default)]
struct Packer {
    shelves: Vec<Shelf>,
    next_y: u32,
    /// Cells kept free for bitmaps that found no room.
    kept: Vec<Cell>,
    /// The number of leading shelves too full for a cell of `least_w` pixels.
    full: usize,
    /// No narrower cell is placed. 0 when that is not known.
    least_w: u32,
}

#[derive(Clone, Copy)]
struct Cell {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Packer {
    /// For cells of bitmaps of these widths.
    fn of_widths(widths: impl Iterator<Item = u32>) -> Self {
        Packer {
            least_w: widths.min().map_or(0, |w| w + 1),
            ..Packer::default()
        }
    }

    /// The top left of a free `w x h` area in an atlas `side` pixels wide, or `None` when none is
    /// left.
    fn place(&mut self, side: u32, w: u32, h: u32) -> Option<(u32, u32)> {
        let (cw, ch) = (w + 1, h + 1);
        let own = |cell: &Cell| (cell.w, cell.h) == (cw, ch);
        let (x, y) = (self.take_kept(own))
            .or_else(|| self.place_cell(side.saturating_sub(1), cw, ch))
            .or_else(|| self.take_kept(|cell| cw <= cell.w && ch <= cell.h))?;
        Some((x + 1, y + 1))
    }

    /// Takes the smallest of the kept cells that `fits`.
    fn take_kept(&mut self, fits: impl Fn(&Cell) -> bool) -> Option<(u32, u32)> {
        let cells = self.kept.iter().enumerate().filter(|(_, cell)| fits(cell));
        let (at, _) = cells.min_by_key(|(_, cell)| cell.w * cell.h)?;
        let cell = self.kept.swap_remove(at);
        Some((cell.x, cell.y))
    }

    /// Reserves a cell for a bitmap of `w` by `h` pixels, if there is room.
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

/// Most refused bitmaps that get a cell when the atlas is packed again.
const MAX_KEPT_CELLS: usize = 64;

/// The bitmaps that found no room, with their (height, width), the lowest first. At most
/// [`MAX_KEPT_CELLS`].
#[derive(Default)]
struct Refused(Vec<((u32, u32), AtlasKey)>);

impl Refused {
    /// Returns whether the bitmap is kept and was not there before.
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
    /// Pixel rectangle in the atlas. `w == 0` means blank and not packed.
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    last_used: u64,
}

impl Slot {
    /// The slot of `bmp`, packed at `x` and `y` with `w` by `h` pixels, used in `frame`.
    fn new(bmp: &Bitmap, (x, y, w, h): (u32, u32, u32, u32), frame: u64) -> Self {
        let uv = Rect {
            x: x as f32,
            y: y as f32,
            w: w as f32,
            h: h as f32,
        };
        Slot {
            entry: AtlasEntry {
                uv,
                left: bmp.left,
                top: bmp.top,
            },
            x,
            y,
            w,
            h,
            last_used: frame,
        }
    }
}

/// A square glyph atlas: a shelf packer with least-recently-used eviction, a CPU copy of its pixels
/// and the queue of uploads for the GPU texture.
pub struct GlyphAtlas {
    size: u32,
    /// The side it starts at and goes back to when cleared.
    initial: u32,
    max: u32,
    /// Bytes per pixel: 1 (grey coverage) or 4 (RGBA).
    bpp: u32,
    pixels: Vec<u8>,
    packer: Packer,
    /// Looked up for every glyph of every frame, hence the fast hasher (see [`crate::hash`]).
    entries: FxHashMap<GlyphKey, Slot>,
    /// In a map of their own, so that the hot glyph lookup hashes and compares glyph keys alone.
    icons: FxHashMap<IconKey, Slot>,
    frame: u64,
    generation: u64,
    uploads: Vec<AtlasUpload>,
    queued_bytes: usize,
    /// Work since [`GlyphAtlas::take_work`].
    work: u64,
    taken: Taken,
    /// Packing again would make no room, until another bitmap is placed or a smaller one is
    /// refused.
    is_tight: bool,
    /// The frame of the last repack. At most one a frame, because entries move and the scene must
    /// be built again.
    packed_in: Option<u64>,
    /// At its largest side, only [`GlyphAtlas::make_room`] packs the atlas again, before a frame
    /// draws.
    packs_first: bool,
    refused: Refused,
    /// The frame of the last [`GlyphAtlas::cells_to_keep`], and how many refused bitmaps there
    /// were.
    looked_in: Option<(u64, usize)>,
    /// Packing again would make room, which is left to [`GlyphAtlas::make_room`].
    waits_for_pack: bool,
}

/// How many entries have pixels in the atlas. Blank ones are not counted.
#[derive(Default)]
struct Taken {
    all: usize,
    /// Used in this frame.
    used: usize,
    /// Used neither in this frame nor in the one before. The next bitmap that finds no room evicts
    /// them.
    stale: usize,
}

impl Taken {
    /// Counts `slot` in or out as of `frame`.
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
    /// A grey (coverage) atlas whose square side starts at `initial` px and grows to at most `max`
    /// px.
    pub(crate) fn new(initial: u32, max: u32) -> Self {
        GlyphAtlas::with_bpp(initial, max, 1)
    }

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
        // Only the upload stream tells the backend the texture size.
        atlas.uploads.push(AtlasUpload::Resize(size));
        atlas
    }

    /// Returns the work spent since the last call, in units of [`crate::raster::work`].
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

    #[cfg(test)]
    pub(crate) fn table_capacities(&self) -> (usize, usize) {
        (self.entries.capacity(), self.icons.capacity())
    }

    /// Whether no glyph or icon is cached.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn frame(&self) -> u64 {
        self.frame
    }

    /// Sets the LRU clock, for an atlas that shares frames with another one.
    pub(crate) fn set_frame(&mut self, frame: u64) {
        if frame == self.frame {
            return;
        }
        // After more than one frame, the entries of this atlas's last frame are stale too.
        let kept = if frame == self.frame + 1 {
            self.taken.used
        } else {
            0
        };
        self.taken.stale = self.taken.all - kept;
        self.taken.used = 0;
        self.frame = frame;
    }

    pub(crate) fn set_packs_first(&mut self, packs_first: bool) {
        self.packs_first = packs_first;
    }

    /// Evicts stale entries and packs the rest again, or packs all more tightly if that makes room.
    /// Called before a frame draws: during the frame it would cost time on top of the drawing, and
    /// what was drawn would have to be drawn again.
    pub(crate) fn make_room(&mut self) {
        if self.size < self.max {
            return;
        }
        let evicted = self.taken.stale > 0 && self.evict_stale();
        // More may have been placed since the look that asked for this.
        if std::mem::take(&mut self.waits_for_pack) {
            self.is_tight = false;
        }
        let cells = self.cells_to_keep(evicted);
        if evicted || !cells.is_empty() {
            self.repack(&cells);
        }
    }

    /// Whether a bitmap that finds no room now may get some in a later frame.
    pub(crate) fn may_make_room_later(&self) -> bool {
        self.taken.used < self.taken.all || self.waits_for_pack || self.may_be_loose()
    }

    /// Whether this frame left more than a sixteenth of the entries unused, which makes a repack
    /// worth it for letters that are drawn from another sub-pixel position.
    pub(crate) fn has_much_unused(&self) -> bool {
        (self.taken.all - self.taken.used) * 16 > self.taken.all
    }

    /// The same at the start of a frame, for stale entries.
    pub(crate) fn has_much_stale(&self) -> bool {
        self.taken.stale * 16 > self.taken.all
    }

    /// Whether a `w` by `h` bitmap fits an empty atlas of the largest side.
    pub(crate) fn can_hold(&self, w: u32, h: u32) -> bool {
        // The empty first row and column, and the empty pixel past the bitmap.
        w.max(h).saturating_add(2) <= self.max
    }

    /// Changes whenever entries move or are dropped. Growing keeps positions and does not change
    /// it. A `uv` copied into a `Scene` before a change is stale, so compare this before and after
    /// building a scene and rebuild it once if it changed.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Discards queued uploads and queues every glyph again. Call it whenever the GPU texture
    /// is recreated, and while no surface exists.
    pub(crate) fn reupload_all(&mut self) {
        self.drop_uploads();
        self.uploads.push(AtlasUpload::Resize(self.size));
        // The new texture is zero, so the rows below the lowest shelf need no copy.
        let rows = match self.packer.next_y {
            0 => return,
            end => (end + 1).min(self.size),
        };
        let used = rows as usize * self.size as usize * self.bpp as usize;
        self.push_region(AtlasUpload::Region {
            x: 0,
            y: 0,
            w: self.size,
            h: rows,
            data: self.pixels[..used].to_vec(),
        });
    }

    /// The current side in pixels. It doubles as glyphs need room, up to [`GlyphAtlas::max_size`].
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Forgets every glyph and wipes the pixels, the queued regions and, through
    /// [`AtlasUpload::Clear`], the GPU texture. Which glyphs were drawn can tell what text was
    /// shown.
    ///
    /// The atlas goes back to its initial size and allocates nothing larger, because the host also
    /// calls this under memory pressure.
    pub(crate) fn clear(&mut self) {
        // A resize that was not taken yet is the only word the backend gets of the texture's size,
        // so it is queued again.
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
        // A cleared table would keep the keys in its memory, and they tell what was shown.
        drop(std::mem::take(&mut self.entries));
        drop(std::mem::take(&mut self.icons));
        self.packer = Packer::default();
        self.taken = Taken::default();
        self.is_tight = false;
        self.refused = Refused::default();
        self.waits_for_pack = false;
        self.generation += 1;
    }

    /// Wipes and drops every queued upload. Returns true when a resize was among them.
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

    /// Advances the LRU clock. [`TextPainter::begin_frame`](crate::TextPainter::begin_frame) calls
    /// this. Call that one instead, because it also renews the budget for new glyphs.
    pub fn begin_frame(&mut self) {
        self.set_frame(self.frame + 1);
    }

    /// Takes the queued uploads, in the order the texture must get them. See [`AtlasUpload`] on
    /// wiping their bytes.
    pub fn take_uploads(&mut self) -> Vec<AtlasUpload> {
        self.queued_bytes = 0;
        std::mem::take(&mut self.uploads)
    }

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

    /// The share of the largest atlas that entries take, with their empty rows and columns.
    #[cfg(test)]
    pub(crate) fn taken_share(&self) -> f32 {
        let slots = self.entries.values().chain(self.icons.values());
        let cells = slots.filter(|s| s.w > 0).map(|s| (s.w + 1) * (s.h + 1));
        cells.sum::<u32>() as f32 / area(self.max - 1, 1) as f32
    }

    #[cfg(test)]
    pub(crate) fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Does not mark the entry as used.
    #[cfg(test)]
    pub(crate) fn contains(&self, key: impl Into<AtlasKey>) -> bool {
        match key.into() {
            AtlasKey::Glyph(k) => self.entries.contains_key(&k),
            AtlasKey::Icon(k) => self.icons.contains_key(&k),
        }
    }

    /// The cached entry, marked as used this frame. Inlined, so that a [`GlyphKey`] goes straight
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

    /// Replaces any slot that `key` had, and returns the new entry.
    fn put(&mut self, key: AtlasKey, slot: Slot) -> AtlasEntry {
        let entry = slot.entry;
        self.taken.count(&slot, self.frame, true);
        let old = match key {
            AtlasKey::Glyph(k) => self.entries.insert(k, slot),
            AtlasKey::Icon(k) => self.icons.insert(k, slot),
        };
        if let Some(old) = old {
            self.taken.count(&old, self.frame, false);
        }
        entry
    }

    /// Packs `bmp`, replacing any entry for `key`. `None` when its data does not match its size and
    /// the atlas's format, or it does not fit. A refused bitmap is wiped.
    pub(crate) fn insert(
        &mut self,
        key: impl Into<AtlasKey>,
        mut bmp: Bitmap,
    ) -> Option<AtlasEntry> {
        let key = key.into();
        let expected = (bmp.w as usize)
            .checked_mul(bmp.h as usize)
            .and_then(|n| n.checked_mul(self.bpp as usize));
        // Do not evict or grow for a bitmap that cannot fit an empty atlas.
        let refused = expected != Some(bmp.data.len()) || bmp.w >= self.max || bmp.h >= self.max;
        if refused {
            wipe(&mut bmp.data);
            return None;
        }
        if bmp.w == 0 || bmp.h == 0 {
            return Some(self.put(key, Slot::new(&bmp, (0, 0, 0, 0), self.frame)));
        }
        let Some((x, y)) = self.place(key, bmp.w, bmp.h) else {
            wipe(&mut bmp.data);
            return None;
        };
        self.work += bmp.data.len() as u64 / GLYPH_BYTES_A_UNIT;
        self.blit(x, y, bmp.w, bmp.h, &bmp.data);
        let slot = Slot::new(&bmp, (x, y, bmp.w, bmp.h), self.frame);
        self.push_region(AtlasUpload::Region {
            x,
            y,
            w: bmp.w,
            h: bmp.h,
            data: bmp.data,
        });
        Some(self.put(key, slot))
    }

    /// Finds room: pack, else evict stale entries and repack, else grow, else repack more tightly.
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
            // Only one refused glyph a frame looks for room. Without a budget no later frame is
            // asked for, so another look comes each time their number has doubled.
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

    fn may_be_loose(&self) -> bool {
        self.size >= self.max && !self.is_tight && !self.refused.0.is_empty()
    }

    /// The (height, width) of refused bitmaps that would fit if the atlas were packed again with a
    /// cell kept for each, the tallest first. Glyphs that came in a mixed order leave shelves half
    /// used.
    ///
    /// Tries all of them, then the lower half, a quarter and so on, then the same from the
    /// narrowest, and returns the first set that fits. Stops at [`LOOK_WORK`].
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
            // The full set is the same in both orders, so the second starts at half.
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

    /// Whether an empty atlas takes `entries` and `cells`, both sorted with the tallest first.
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

    /// Drops the entries not used in the last two frames. Returns whether there were any.
    fn evict_stale(&mut self) -> bool {
        let frame = self.frame;
        let before = self.len();
        self.work += before as u64 * ENTRY_SEARCH_WORK;
        self.entries.retain(|_, s| s.last_used + 1 >= frame);
        self.icons.retain(|_, s| s.last_used + 1 >= frame);
        self.len() != before
    }

    /// Packs the entries again, the tallest first, and keeps a cell for each of `cells`, which are
    /// in the same order. The generation changes.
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
        // Tallest first packs shelves tightly. The old position breaks ties, so the result is
        // stable.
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
                    // Rare: what fitted in another order may not fit in this one. The glyph is
                    // rasterised again.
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
        // Reuses the old block for the upload. That overwrites what it held and saves an
        // allocation.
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

    /// Doubles the side. The new texture starts as zeros, so one region with the old pixels is
    /// enough. It replaces the queued regions.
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

    /// Queues a region. When the queue holds more than two copies of the atlas, because nobody has
    /// taken it for a while, it collapses into one full region.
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
            self.push_full_region(self.pixels.clone());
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

/// Which glyphs were drawn can tell what text was shown.
impl Drop for GlyphAtlas {
    fn drop(&mut self) {
        wipe(&mut self.pixels);
        self.drop_uploads();
    }
}

/// Zeroes `values` before they are freed or reused, because glyph pixels tell what text was shown.
/// The barrier keeps the fill from being removed as a dead store. `zeroize`'s own wipe is slower,
/// because it writes byte by byte.
pub(crate) fn wipe<Z: DefaultIsZeroes>(values: &mut [Z]) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + std::mem::size_of_val(values)));
    values.fill(Z::default());
    zeroize::optimization_barrier(&*values);
}

#[cfg(test)]
thread_local! {
    static WIPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts `bytes` as wiped, for buffers that do not go through [`wipe`].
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

fn area(side: u32, bpp: u32) -> usize {
    side as usize * side as usize * bpp as usize
}

#[cfg(test)]
mod tests;
