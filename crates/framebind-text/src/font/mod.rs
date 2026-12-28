use std::fmt;
use std::path::Path;
use std::sync::Arc;

mod cff2;
mod directory;
mod face;

pub(crate) use cff2::{
    MAX_DICT_WORK, MAX_REGION_INDEXES, PRECOMPUTED_REGIONS, most_regions, subfont_work,
};
pub use face::MAX_COLLECTION_FACES;
pub(crate) use face::{find_postscript, has_family_name};
pub(crate) use probe::Detached;
#[cfg(test)]
pub(crate) use probe::{instance_builds, panic_on_call, parses, renewals};

use directory::Directory;

/// Why a font or the font list could not be loaded.
#[derive(Debug)]
#[non_exhaustive]
pub enum TextError {
    /// The font file could not be read.
    Io(std::io::ErrorKind),
    /// The bytes are not a usable font: they do not parse, have no SFNT table directory or no such
    /// face, lack `head`, `hhea` or `maxp`, have units per em outside 16 to 16,384 or counts that
    /// do not fit the file, or make a parser or the shaper panic.
    BadFont,
    /// The platform's font list is malformed or has no usable default font, or the primary font of
    /// a chain ([`FontCollection::from_chain`](crate::FontCollection::from_chain)) cannot be read.
    BadFontList,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TextError::Io(kind) => write!(f, "font file could not be read: {kind}"),
            TextError::BadFont => f.write_str("font data is not a usable font"),
            TextError::BadFontList => {
                f.write_str("the font list is malformed or has no usable default font")
            }
        }
    }
}

impl std::error::Error for TextError {}

/// The bytes of a font file, shared by every face read from it and cheap to clone. Another object
/// can hold them ([`FontData::new`]), such as a read-only mapping of the file. It is dropped with
/// the last clone.
///
/// `Debug` prints the length only.
#[derive(Clone)]
pub struct FontData {
    owner: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// Where the owner's bytes were when it was wrapped.
    addr: usize,
    len: usize,
}

impl FontData {
    /// Bytes held by `bytes`, whose `as_ref` must return the same slice every time. A [`Font`]
    /// checks its bytes once and reads them again on every use, so other bytes would get past the
    /// checks. [`FontData::as_bytes`] refuses them.
    pub fn new(bytes: impl AsRef<[u8]> + Send + Sync + 'static) -> FontData {
        let owner: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(bytes);
        let (addr, len) = {
            let b = (*owner).as_ref();
            (b.as_ptr().addr(), b.len())
        };
        FontData { owner, addr, len }
    }

    /// The bytes.
    ///
    /// # Panics
    /// When the owner returns another slice than it did in [`FontData::new`].
    pub fn as_bytes(&self) -> &[u8] {
        let bytes = (*self.owner).as_ref();
        assert!(
            bytes.as_ptr().addr() == self.addr && bytes.len() == self.len,
            "a FontData owner returned other bytes than it was checked with"
        );
        bytes
    }
}

impl From<Vec<u8>> for FontData {
    fn from(bytes: Vec<u8>) -> FontData {
        FontData::new(bytes)
    }
}

impl std::ops::Deref for FontData {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl fmt::Debug for FontData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontData").field("len", &self.len).finish()
    }
}

/// A font and its bytes. Faces of one collection file (`.ttc`) share the bytes.
///
/// A font that makes a parser or the shaper panic is retired: from then on it shapes every run to
/// no glyphs and rasterises nothing.
pub struct Font {
    bytes: FontData,
    index: u32,
    model: probe::Model,
    /// Read once, by [`Font::is_apple_color_emoji`].
    apple_color_emoji: std::sync::OnceLock<bool>,
}

impl Font {
    /// Opens face `index` of a font file. The index is 0 unless the file is a collection.
    ///
    /// # Errors
    /// [`TextError::BadFont`] when the bytes are not a usable font or have no face `index`.
    pub fn from_bytes(bytes: Vec<u8>, index: u32) -> Result<Font, TextError> {
        Font::from_data(FontData::from(bytes), index)
    }

    /// [`Font::from_bytes`] for bytes that another object may hold.
    ///
    /// # Errors
    /// [`TextError::BadFont`] when the bytes are not a usable font or have no face `index`.
    pub fn from_data(bytes: FontData, index: u32) -> Result<Font, TextError> {
        if !collection_fits(&bytes) || catch_read(|| tables_fit(&bytes, index)) != Some(true) {
            return Err(TextError::BadFont);
        }
        let model = probe::Model::load(&bytes, index).ok_or(TextError::BadFont)?;
        let font = Font {
            bytes,
            index,
            model,
            apple_color_emoji: std::sync::OnceLock::new(),
        };
        if font.call(core_tables_read) != Some(true) {
            return Err(TextError::BadFont);
        }
        Ok(font)
    }

    /// Reads the font file at `path` into memory and opens its first face.
    ///
    /// # Errors
    /// [`TextError::Io`] when the file cannot be read, [`TextError::BadFont`] as in
    /// [`Font::from_bytes`].
    pub fn load_file(path: &Path) -> Result<Font, TextError> {
        let bytes = std::fs::read(path).map_err(|e| TextError::Io(e.kind()))?;
        Font::from_bytes(bytes, 0)
    }

    pub(crate) fn shared_bytes(&self) -> &FontData {
        &self.bytes
    }

    /// Whether a call into the font's model panicked.
    pub(crate) fn is_retired(&self) -> bool {
        self.model.is_retired()
    }

    /// Runs `f` on the font's model. `None` when the font is retired, or when `f` panics, which
    /// retires it.
    pub(crate) fn call<R: Detached>(
        &self,
        f: impl FnOnce(&read_fonts::model::Font) -> R,
    ) -> Option<R> {
        self.model.call(f)
    }

    /// [`Font::call`] on the model at `weight`, when the face has a usable `wght` axis.
    pub(crate) fn call_at<R: Detached>(
        &self,
        weight: u16,
        f: impl FnOnce(&read_fonts::model::Font) -> R,
    ) -> Option<R> {
        self.model.call_at(weight, crate::weight::has_wght_axis, f)
    }

    /// Whether the face's family name is "Apple Color Emoji", whose `sbix` glyphs are placed
    /// differently. False for a retired font.
    pub(crate) fn is_apple_color_emoji(&self) -> bool {
        *self.apple_color_emoji.get_or_init(|| {
            #[cfg(test)]
            NAME_READS.with(|n| n.set(n.get() + 1));
            self.call(|model| {
                use read_fonts::TableProvider;
                let names = model.tables().name();
                names.is_ok_and(|names| has_family_name(&names, "Apple Color Emoji"))
            })
            .unwrap_or(false)
        })
    }

    /// Parses the model again, which drops the parsers' caches of recently shaped text.
    pub(crate) fn renew_model(&self) {
        self.model.renew(&self.bytes, self.index);
    }

    pub(crate) fn shape_plans(&self) -> &crate::shape::plans::ShapePlans {
        self.model.plans()
    }

    #[cfg(test)]
    pub(crate) fn kept_instances(&self) -> usize {
        self.model.kept_instances()
    }

    #[cfg(test)]
    pub(crate) fn retire_by_panic(&self) {
        probe::panic_on_call(0);
        assert!(
            self.model.call(|_| ()).is_none(),
            "the seam's panic retires the font"
        );
    }

    /// [`ColorFormat::Mono`] for a retired font.
    pub(crate) fn color_format(&self) -> ColorFormat {
        self.call(color_format_of).unwrap_or(ColorFormat::Mono)
    }
}

/// A face without these tables has no sound metrics and is refused. The units per em are read from
/// the table because the model replaces a 0 with a default.
fn core_tables_read(font: &read_fonts::model::Font) -> bool {
    use read_fonts::TableProvider;
    let tables = font.tables();
    let Ok(head) = tables.head() else {
        return false;
    };
    (16..=16384).contains(&head.units_per_em())
        && tables.hhea().is_ok()
        && tables.selected_maxp().is_ok()
}

/// The colour format of `font`'s tables: colour bitmaps first, then `COLR` layers, then `COLR`
/// paint graphs.
///
/// `sbix` also needs a readable `maxp`, because it is read by the glyph count. A paint that cannot
/// be read is found when its glyph is drawn, which then falls back to its outline.
fn color_format_of(font: &read_fonts::model::Font) -> ColorFormat {
    use read_fonts::{ReadError, TableProvider};
    // Whether the directory names the table, readable or not.
    fn there<T>(read: &Result<T, ReadError>) -> bool {
        !matches!(read, Err(ReadError::TableIsMissing(_)))
    }
    let tables = font.tables();
    let sbix = tables.selected_maxp().is_ok() && there(&tables.sbix());
    if sbix || (there(&tables.cbdt()) && there(&tables.cblc())) {
        return ColorFormat::Bitmap;
    }
    let colr = tables.colr();
    let cpal = tables.cpal();
    match &colr {
        Ok(colr) if there(&cpal) && (colr.version() == 0 || colr.num_base_glyph_records() > 0) => {
            ColorFormat::Layers
        }
        // Version 1 with paint graphs only.
        Ok(colr) if colr.version() == 1 && cpal.is_ok() && v1_lists_read(colr) => {
            ColorFormat::ColrV1
        }
        _ if there(&colr) => ColorFormat::UnreadableColr,
        _ => ColorFormat::Mono,
    }
}

/// The BaseGlyphList must be there. The other lists and the version 0 arrays may be absent, but not
/// broken.
fn v1_lists_read(colr: &read_fonts::tables::colr::Colr<'_>) -> bool {
    matches!(colr.base_glyph_list(), Some(Ok(_)))
        && !matches!(colr.layer_list(), Some(Err(_)))
        && !matches!(colr.clip_list(), Some(Err(_)))
        && !matches!(colr.base_glyph_records(), Some(Err(_)))
        && !matches!(colr.layer_records(), Some(Err(_)))
}

/// Runs a read of unchecked font bytes that no model guards. `None` when it panics. The reads keep
/// nothing, so a panic leaves nothing half made.
fn catch_read<R>(f: impl FnOnce() -> R) -> Option<R> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(test)]
        fire_read_seam();
        f()
    })) {
        Ok(answer) => Some(answer),
        Err(payload) => {
            crate::unwind::drop_panic_payload(payload);
            None
        }
    }
}

#[cfg(test)]
thread_local! {
    static PANIC_ON_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Makes the next [`catch_read`] on this thread panic, once.
#[cfg(test)]
pub(crate) fn panic_on_read() {
    PANIC_ON_READ.with(|p| p.set(true));
}

#[cfg(test)]
fn fire_read_seam() {
    if PANIC_ON_READ.with(|p| p.replace(false)) {
        panic!("the test seam made this read of font bytes panic");
    }
}

/// The units per em, or `None` outside 16..=16384, the range in the OpenType spec. Such a font
/// shapes to no glyphs.
pub(crate) fn units_per_em(font: &read_fonts::model::Font) -> Option<u16> {
    Some(font.units_per_em()).filter(|upem| (16..=16384).contains(upem))
}

/// The `OS/2` table, or `None` when it is shorter than its version's fields or its version is past
/// 5.
pub(crate) fn os2(font: &read_fonts::model::Font) -> Option<read_fonts::tables::os2::Os2<'_>> {
    use read_fonts::TableProvider;
    font.tables().os2().ok().filter(|os2| {
        let fields = match os2.version() {
            0 => 78,
            1 => 86,
            2..=4 => 96,
            5 => 100,
            _ => return false,
        };
        os2.offset_data().len() >= fields
    })
}

/// Most encoding records of a `cmap` or `DMAP` table. Real fonts have at most ten. This bounds the
/// walks over the records.
const MAX_CMAP_RECORDS: u16 = 64;

/// Whether the face offsets that a collection's header counts lie within the file. True for a file
/// that is no collection.
pub(crate) fn collection_fits(bytes: &[u8]) -> bool {
    bytes.get(..4) != Some(b"ttcf")
        || be32(bytes, 8)
            .is_none_or(|n| (n as usize).saturating_mul(4).saturating_add(12) <= bytes.len())
}

/// The tags whose tables are checked before a font is opened.
const CHECKED_TAGS: [&[u8; 4]; 11] = [
    b"cmap", b"DMAP", b"COLR", b"CFF ", b"CFF2", b"fvar", b"avar", b"HVAR", b"VVAR", b"MVAR",
    b"GDEF",
];

/// Whether face `index` has an SFNT directory whose tables pass every check.
fn tables_fit(bytes: &[u8], index: u32) -> bool {
    let directory = Directory::read(bytes, index);
    // read-fonts also opens a bare `CFF` table, which is not supported here.
    directory.is_read()
        && directory.few_of_each(&CHECKED_TAGS)
        && counts_fit(&directory)
        && variation_stores_fit(&directory)
        && locations_fit(&directory)
        && directory.tables(b"COLR").all(colr_regions_fit)
        && directory.tables(b"CFF2").all(cff2::table_fits)
        && directory.tables(b"CFF ").all(cff2::table_fits)
}

/// Whether the counts in the `cmap`, `DMAP` and `COLR` tables fit their tables.
/// [`Coverage::of`](crate::fallback) and the budget of [`crate::colr`] read those lists raw and
/// rely on it.
fn counts_fit(directory: &Directory<'_>) -> bool {
    directory.tables(b"cmap").all(cmap_counts_fit)
        && directory.tables(b"DMAP").all(cmap_counts_fit)
        && directory.tables(b"COLR").all(colr_counts_fit)
}

/// Checks the number of records and the counts of each subtable.
fn cmap_counts_fit(cmap: &[u8]) -> bool {
    let records = be16(cmap, 2).unwrap_or(0);
    if records > MAX_CMAP_RECORDS {
        return false;
    }
    (0..usize::from(records))
        .map_while(|i| be32(cmap, 4 + 8 * i + 4))
        .all(|at| subtable_counts_fit(cmap, at as usize))
}

fn colr_counts_fit(colr: &[u8]) -> bool {
    if be16(colr, 0) != Some(1) {
        return true;
    }
    // (header offset, bytes before the records, record size) of the BaseGlyphList, the LayerList
    // and the ClipList, which has a format byte before its count.
    [(14, 4, 6), (18, 4, 4), (22, 5, 7)]
        .into_iter()
        .all(|(field, head, stride)| {
            let at = be32(colr, field).unwrap_or(0) as usize;
            // 0 means no list. The readers handle an offset past the table.
            at == 0
                || be32(colr, at + head as usize - 4)
                    .is_none_or(|count| fits(colr, at, head, stride, count))
        })
}

/// Most work, in units of [`crate::raster::work`], for placing a font on its axes for one weight.
const MAX_LOCATION_WORK: u64 = 1_000_000;

/// Whether placing the face at a weight stays within [`MAX_LOCATION_WORK`]. read-fonts sorts the
/// `fvar` axes, searches each axis's `avar` map, and for `avar` version 2 computes a delta for each
/// axis from every region.
fn locations_fit(directory: &Directory<'_>) -> bool {
    use read_fonts::{FontRead, tables::avar::Avar};
    const AXIS_WORK: u64 = 32;
    /// One axis of a region.
    const REGION_AXIS_WORK: u64 = 4;
    /// A map record is 4 bytes and is read twice.
    const MAP_BYTES_A_UNIT: u64 = 2;
    let axes = directory.tables(b"fvar").filter_map(|t| be16(t, 8)).max();
    let axes = u64::from(axes.unwrap_or(0));
    axes * AXIS_WORK <= MAX_LOCATION_WORK
        && directory.tables(b"avar").all(|table| {
            let avar = Avar::read(table.into()).ok();
            let store = avar.and_then(|avar| avar.var_store()?.ok());
            let deltas = store.map_or(0, |store| {
                let list = store.variation_region_list();
                let region_axes = list.map_or(0, |list| u64::from(list.axis_count()));
                axes * cff2::most_regions(&store) * region_axes * REGION_AXIS_WORK
            });
            axes * AXIS_WORK + table.len() as u64 / MAP_BYTES_A_UNIT + deltas <= MAX_LOCATION_WORK
        })
}

/// Whether each data subtable of a version 1 `COLR`'s variation store names at most
/// [`MAX_REGION_INDEXES`] regions. Every number of a variable paint walks them, and the budget of a
/// colour glyph relies on the bound.
fn colr_regions_fit(colr: &[u8]) -> bool {
    let store = || {
        let at = be32(colr, 30).filter(|&at| at != 0 && be16(colr, 0) != Some(0))?;
        let store = colr.get(at as usize..)?;
        Some((store, be16(store, 6)?))
    };
    store().is_none_or(|(store, count)| cff2::region_indexes_fit(store, count))
}

/// Whether `at + head + stride * count` is within `t`.
fn fits(t: &[u8], at: usize, head: u64, stride: u64, count: u32) -> bool {
    (at as u64) + head + stride * u64::from(count) <= t.len() as u64
}

/// Whether the counts of the `cmap` subtable at `at` fit. A subtable whose header is cut off
/// passes, because read-fonts refuses it.
fn subtable_counts_fit(cmap: &[u8], at: usize) -> bool {
    match be16(cmap, at) {
        Some(12 | 13) => be32(cmap, at + 12).is_none_or(|count| fits(cmap, at, 16, 12, count)),
        Some(14) => format_14_counts_fit(cmap, at),
        _ => true,
    }
}

/// Checks the selector records of a format 14 subtable, then the count of each record's Default and
/// Non-Default UVS table. The records come first, so the walk is no longer than the table.
fn format_14_counts_fit(cmap: &[u8], at: usize) -> bool {
    let Some(records) = be32(cmap, at + 6) else {
        return true;
    };
    if !fits(cmap, at, 10, 11, records) {
        return false;
    }
    (0..records as usize).all(|i| {
        let record = at + 10 + 11 * i;
        // (offset of the table in the record, size of one of its entries)
        [(3, 4), (7, 5)].into_iter().all(|(field, stride)| {
            // 0 means no table.
            let Some(offset) = be32(cmap, record + field).filter(|&o| o != 0) else {
                return true;
            };
            let table = at.saturating_add(offset as usize);
            be32(cmap, table).is_none_or(|count| fits(cmap, table, 4, stride, count))
        })
    })
}

/// Whether the item variation stores of `HVAR`, `VVAR`, `MVAR`, `GDEF` and `COLR` keep to the
/// ranges of the OpenType spec. A font with a bad store is refused, so its text goes to the next
/// fallback font.
///
/// A store that is absent, cut short or of another format passes. The store of a `CFF2` table is
/// bounded by [`cff2`] instead.
fn variation_stores_fit(directory: &Directory<'_>) -> bool {
    // More axes make the check stricter, so the most of any `fvar` counts.
    let axes = directory
        .tables(b"fvar")
        .filter_map(|t| be16(t, 8))
        .max()
        .unwrap_or(0);
    // Each table and the offset of its store, `None` for no store.
    let mut stores: Vec<(&[u8], Option<usize>)> = Vec::new();
    for tag in [b"HVAR", b"VVAR"] {
        // Version 1.0, then the store's offset (read even when 0).
        for t in directory.tables(tag) {
            if be32(t, 0) == Some(0x0001_0000) {
                stores.push((t, be32(t, 4).map(|o| o as usize)));
            }
        }
    }
    for t in directory.tables(b"MVAR") {
        if be32(t, 0) == Some(0x0001_0000) {
            // A 16-bit offset after the record size and count. 0 means none.
            stores.push((t, be16(t, 10).filter(|&o| o != 0).map(usize::from)));
        }
    }
    for t in directory.tables(b"GDEF") {
        if be32(t, 0).is_some_and(|v| v > 0x0001_0002) {
            stores.push((t, be32(t, 14).filter(|&o| o != 0).map(|o| o as usize)));
        }
    }
    for t in directory.tables(b"COLR") {
        if be16(t, 0).is_some_and(|v| v >= 1) {
            stores.push((t, be32(t, 30).filter(|&o| o != 0).map(|o| o as usize)));
        }
    }
    stores
        .into_iter()
        .all(|(t, at)| at.is_none_or(|at| store_fits(t.get(at..).unwrap_or(&[]), axes)))
}

/// Checks one item variation store, which runs from its start to the table's end. `axes` is the
/// face's axis count.
///
/// Region coordinates must be within -1..=1, region indexes below the region count, and rows must
/// fit `u16` and the table. The data subtables must not overlap.
fn store_fits(s: &[u8], axes: u16) -> bool {
    const ONE: i16 = 16384;
    // No store to check.
    let (Some(1), Some(regions_at), Some(count)) = (be16(s, 0), be32(s, 2), be16(s, 6)) else {
        return true;
    };
    let Some(offsets) = s.get(8..8 + 4 * usize::from(count)) else {
        return true;
    };
    let regions_at = regions_at as usize;
    let (Some(region_axes), Some(region_count)) = (be16(s, regions_at), be16(s, regions_at + 2))
    else {
        return true;
    };
    // Such a list is not read.
    let records = u32::from(region_axes) * u32::from(region_count);
    if records > u32::from(u16::MAX) {
        return true;
    }
    let Some(list) = s.get(regions_at + 4..regions_at + 4 + 6 * records as usize) else {
        return true;
    };
    // Readers index a region's records in `u16`, with the face's axis count added.
    if records + u32::from(axes) > u32::from(u16::MAX) {
        return false;
    }
    let coords_fit = list
        .as_chunks::<2>()
        .0
        .iter()
        .all(|c| (-ONE..=ONE).contains(&i16::from_be_bytes(*c)));
    if !coords_fit {
        return false;
    }
    // Several offsets may name one subtable, because fontTools and hb-subset merge identical ones.
    // A partial overlap is refused. Checking each distinct subtable once keeps the work below the
    // store's length.
    let mut starts: Vec<usize> = offsets
        .as_chunks::<4>()
        .0
        .iter()
        .map(|o| u32::from_be_bytes(*o) as usize)
        .collect();
    starts.sort_unstable();
    starts.dedup();
    let mut next_free = 0u64;
    let mut index_bytes = 0u64;
    for at in starts {
        if (at as u64) < next_free {
            return false;
        }
        let (Some(items), Some(words), Some(indexes)) =
            (be16(s, at), be16(s, at + 2), be16(s, at + 4))
        else {
            return false;
        };
        let long = words & 0x8000 != 0;
        let words = words & 0x7FFF;
        if words > indexes {
            return false;
        }
        // The row length must fit `u16`.
        let row = (u32::from(words) + u32::from(indexes)) << u32::from(long);
        if row > u32::from(u16::MAX) {
            return false;
        }
        index_bytes += 2 * u64::from(indexes);
        if index_bytes > s.len() as u64 {
            return false;
        }
        let rows_at = at + 6 + 2 * usize::from(indexes);
        let Some(region_indexes) = s.get(at + 6..rows_at) else {
            return false;
        };
        let indexes_fit = region_indexes.as_chunks::<2>().0.iter().all(|i| {
            #[cfg(test)]
            INDEX_READS.with(|r| r.set(r.get() + 1));
            u16::from_be_bytes(*i) < region_count
        });
        let rows_end = rows_at as u64 + u64::from(items) * u64::from(row);
        if !indexes_fit || rows_end > s.len() as u64 {
            return false;
        }
        // An empty subtable still takes its 6-byte header.
        next_free = rows_end;
    }
    true
}

#[cfg(test)]
thread_local! {
    static INDEX_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The big-endian number at `at`, or `None` past the end of `t`.
pub(crate) fn be16(t: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        t.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

/// The big-endian number at `at`, or `None` past the end of `t`.
pub(crate) fn be32(t: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        t.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColorFormat {
    /// Outlines only.
    Mono,
    /// Colour bitmaps (`sbix`, or `CBDT` with `CBLC`).
    Bitmap,
    /// A `COLR` with version 0 records and a `CPAL`. A glyph is painted from its version 1 graph
    /// when it has one, else from its version 0 layers.
    Layers,
    /// A version 1 `COLR` without version 0 records, and a `CPAL`.
    ColrV1,
    /// A `COLR` that cannot be painted. Glyphs are drawn as outlines in the text colour.
    UnreadableColr,
}

impl Detached for ColorFormat {}

impl ColorFormat {
    pub(crate) fn has_color(self) -> bool {
        matches!(
            self,
            ColorFormat::Bitmap | ColorFormat::Layers | ColorFormat::ColrV1
        )
    }
}

mod probe;
#[cfg(test)]
thread_local! {
    static NAME_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn name_reads() -> u64 {
    NAME_READS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod fuzz_seeds;
