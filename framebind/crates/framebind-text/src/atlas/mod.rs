use std::fmt;

use framebind_render::geometry::Rect;
use zeroize::{DefaultIsZeroes, Zeroize};

use crate::hash::FxHashMap;

/// A glyph of a font at a size, sub-pixel bucket and weight.
///
/// Its `Debug` prints the size and weight only: the glyph id maps back to the character, and
/// the font and sub-pixel bucket to the text around it.
#[derive(Hash, Eq, PartialEq, Clone, Copy)]
pub struct GlyphKey {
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
pub struct IconKey {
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
#[non_exhaustive]
pub enum AtlasKey {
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
pub struct Bitmap {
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
pub struct AtlasEntry {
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
    /// regions come as glyphs are added. A grow, a queue collapsed into one upload, or a new
    /// texture ([`TextPainter::reupload_all`](crate::TextPainter::reupload_all)) follows it with
    /// one full `Region`. A clear that shrinks the atlas, or that drops a `Resize` still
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
}

impl Packer {
    /// The top left of a free `w x h` area of an atlas `side` pixels wide, or `None` when none
    /// is left. The area has an empty pixel on each of its four sides inside the atlas.
    fn place(&mut self, side: u32, w: u32, h: u32) -> Option<(u32, u32)> {
        let (x, y) = self.place_cell(side.saturating_sub(1), w + 1, h + 1)?;
        Some((x + 1, y + 1))
    }

    /// The top left of a free `cw x ch` cell in a square of `side` pixels.
    fn place_cell(&mut self, side: u32, cw: u32, ch: u32) -> Option<(u32, u32)> {
        if cw > side || ch > side {
            return None;
        }
        for s in &mut self.shelves {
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
        };
        // The upload stream alone tells the backend the texture size.
        atlas.uploads.push(AtlasUpload::Resize(size));
        atlas
    }

    /// Bytes per pixel of [`Bitmap`] data and region uploads: 1 or 4.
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
        self.frame = frame;
    }

    /// Changes whenever existing entries move or are dropped (a repack after
    /// eviction); growing keeps pixel positions and does not change it. A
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
        self.push_full_region();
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

    /// Advances the LRU clock. Call once per frame, before drawing.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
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
        slot.last_used = self.frame;
        Some(slot.entry)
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
            put(&mut self.entries, &mut self.icons, key, slot);
            return Some(entry);
        }
        let Some((x, y)) = self.place(bmp.w, bmp.h) else {
            wipe(&mut bmp.data);
            return None;
        };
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
        put(&mut self.entries, &mut self.icons, key, slot);
        Some(entry)
    }

    /// Finds room: pack, else evict stale entries and repack, else grow.
    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let mut evicted = false;
        loop {
            if let Some(at) = self.packer.place(self.size, w, h) {
                return Some(at);
            }
            if !evicted {
                evicted = true;
                if self.evict_stale_and_repack() {
                    continue;
                }
            }
            if self.size >= self.max {
                return None;
            }
            self.grow();
        }
    }

    /// Drops entries (glyphs and icons) not used in the last two frames and repacks the rest.
    /// Returns whether anything was evicted.
    fn evict_stale_and_repack(&mut self) -> bool {
        let frame = self.frame;
        let before = self.len();
        self.entries.retain(|_, s| s.last_used + 1 >= frame);
        self.icons.retain(|_, s| s.last_used + 1 >= frame);
        if self.len() == before {
            return false;
        }
        let (side, bpp) = (self.size as usize, self.bpp as usize);
        let mut fresh = vec![0u8; area(self.size, self.bpp)];
        let mut packer = Packer::default();
        let glyphs = self.entries.iter().map(|(k, s)| (AtlasKey::Glyph(*k), s));
        let icons = self.icons.iter().map(|(k, s)| (AtlasKey::Icon(*k), s));
        let mut keys: Vec<(AtlasKey, (u32, u32, u32, u32))> = glyphs
            .chain(icons)
            .filter(|(_, s)| s.w > 0)
            .map(|(k, s)| (k, (s.h, s.w, s.y, s.x)))
            .collect();
        // Tallest first packs shelves tightly; old position breaks ties so the result is stable.
        keys.sort_by_key(|&(_, (h, w, y, x))| (std::cmp::Reverse(h), std::cmp::Reverse(w), y, x));
        for (key, _) in keys {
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
                    // Cannot happen for a subset in practice; dropping is always safe.
                    match key {
                        AtlasKey::Glyph(k) => self.entries.remove(&k),
                        AtlasKey::Icon(k) => self.icons.remove(&k),
                    };
                }
            }
        }
        let mut old = std::mem::replace(&mut self.pixels, fresh);
        wipe(&mut old);
        self.packer = packer;
        self.generation += 1;
        self.push_full_region();
        true
    }

    fn grow(&mut self) {
        let new = (self.size * 2).min(self.max);
        let bpp = self.bpp as usize;
        let (old_row, new_row) = (self.size as usize * bpp, new as usize * bpp);
        let mut bigger = vec![0u8; area(new, self.bpp)];
        for row in 0..self.size as usize {
            bigger[row * new_row..row * new_row + old_row]
                .copy_from_slice(&self.pixels[row * old_row..(row + 1) * old_row]);
        }
        let mut old = std::mem::replace(&mut self.pixels, bigger);
        wipe(&mut old);
        self.size = new;
        self.uploads.push(AtlasUpload::Resize(new));
        self.push_full_region();
    }

    fn push_full_region(&mut self) {
        self.push_region(AtlasUpload::Region {
            x: 0,
            y: 0,
            w: self.size,
            h: self.size,
            data: self.pixels.clone(),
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

/// Puts `slot` in the map `key` belongs in, replacing any slot it had.
fn put(
    glyphs: &mut FxHashMap<GlyphKey, Slot>,
    icons: &mut FxHashMap<IconKey, Slot>,
    key: AtlasKey,
    slot: Slot,
) {
    match key {
        AtlasKey::Glyph(k) => {
            glyphs.insert(k, slot);
        }
        AtlasKey::Icon(k) => {
            icons.insert(k, slot);
        }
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
/// too.
pub(crate) fn wipe<Z: DefaultIsZeroes>(values: &mut [Z]) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + std::mem::size_of_val(values)));
    values.zeroize();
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
