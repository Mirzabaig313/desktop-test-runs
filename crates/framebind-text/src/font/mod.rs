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

/// Why a font or the font list could not be loaded. It is non-exhaustive: a `match`
/// outside this crate needs a wildcard arm.
#[derive(Debug)]
#[non_exhaustive]
pub enum TextError {
    /// The font file could not be read.
    Io(std::io::ErrorKind),
    /// The bytes are not a usable font: unparseable, no SFNT table directory (a bare `CFF` table
    /// or a Type 1 font), a face index past the file's faces, no readable `head`, `hhea` or
    /// `maxp`, units per em outside 16 to 16,384, table counts or variation data that do not fit
    /// the file, or tables on which a parser or the shaper panics while the font is opened (its
    /// font model built, a short text shaped once).
    BadFont,
    /// The font list a host read from its platform is malformed or names no usable default font,
    /// or the primary font of a chain
    /// ([`FontCollection::from_chain`](crate::FontCollection::from_chain)) cannot be read or
    /// names no face.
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

/// The bytes of a font file, shared by every face read from it and cheap to clone. They are
/// owned (`Vec<u8>`, see [`From`]) or held by another object ([`FontData::new`]), such as a
/// platform's read-only mapping of the file; that object is dropped with the last clone.
///
/// `Debug` prints the length only.
#[derive(Clone)]
pub struct FontData {
    owner: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// Where the owner's bytes were, and how many, when it was wrapped (see [`FontData::new`]).
    addr: usize,
    len: usize,
}

impl FontData {
    /// Bytes held by `bytes`. Its `as_ref` must return the same slice (same address, same
    /// length) every time, for as long as it lives: a [`Font`] checks its bytes once, when it
    /// is opened, and its parsers read them again on every use. An owner that broke this would
    /// leave the parsers memory-safe (they bounds-check whatever slice they get) but would get
    /// unchecked bytes past the hostile-font guard, so [`FontData::as_bytes`] refuses it.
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
    /// When the owner returns another slice than it did when wrapped (see [`FontData::new`]).
    /// Checked in release builds too: two compares per call, made when a face is built and on
    /// each table read of a font's model, not per byte read.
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

/// A font and the bytes it reads ([`FontData`]). It keeps one font model, built when it is
/// opened, which shaping, line metrics, coverage, the colour format, weight decisions, outlines,
/// `COLR` painting and color bitmaps read, and the model's instances at the weights it shaped or
/// drew at. Faces of one collection file (`.ttc`) share the file's bytes.
///
/// A call into the model that panics retires the font: from then on it parses nothing, shapes
/// every run to no glyphs and rasterises nothing.
pub struct Font {
    bytes: FontData,
    index: u32,
    model: probe::Model,
    /// Whether the face is Apple Color Emoji, read once ([`Font::is_apple_color_emoji`]).
    apple_color_emoji: std::sync::OnceLock<bool>,
}

impl Font {
    /// Face `index` (0 for a single-face file; a `.ttc` collection has more) of a font file's
    /// `bytes`. The bytes are checked before any parser reads them.
    ///
    /// # Errors
    /// [`TextError::BadFont`] when they are not a usable font or have no face `index`.
    pub fn from_bytes(bytes: Vec<u8>, index: u32) -> Result<Font, TextError> {
        Font::from_data(FontData::from(bytes), index)
    }

    /// Face `index` of `bytes`, which may be held by another object (see [`FontData::new`]).
    /// The bytes are checked as [`Font::from_bytes`] checks them, before any parser reads them.
    ///
    /// # Errors
    /// [`TextError::BadFont`] when they are not a usable font.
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

    /// The first face (index 0) of the font file at `path`, read whole into memory.
    ///
    /// # Errors
    /// [`TextError::Io`] when the file cannot be read, [`TextError::BadFont`] as
    /// [`Font::from_bytes`].
    pub fn load_file(path: &Path) -> Result<Font, TextError> {
        let bytes = std::fs::read(path).map_err(|e| TextError::Io(e.kind()))?;
        Font::from_bytes(bytes, 0)
    }

    pub(crate) fn shared_bytes(&self) -> &FontData {
        &self.bytes
    }

    /// Whether a call into the font's model panicked, which retires the font: it parses
    /// nothing again, and a fallback slot that holds it counts as missing.
    pub(crate) fn is_retired(&self) -> bool {
        self.model.is_retired()
    }

    /// `f` on the font's model at its default location, in the per-call panic boundary
    /// (`probe::Model::call`): `None` when the font is retired, and when `f` panics, which
    /// retires it.
    pub(crate) fn call<R: Detached>(
        &self,
        f: impl FnOnce(&read_fonts::model::Font) -> R,
    ) -> Option<R> {
        self.model.call(f)
    }

    /// `f` on the font's model at `weight`: the instance at that weight on a face with a
    /// usable `wght` axis ([`crate::weight::has_wght_axis`]), the model as it is otherwise. In
    /// the same panic boundary as [`Font::call`].
    pub(crate) fn call_at<R: Detached>(
        &self,
        weight: u16,
        f: impl FnOnce(&read_fonts::model::Font) -> R,
    ) -> Option<R> {
        self.model.call_at(weight, crate::weight::has_wght_axis, f)
    }

    /// Whether a family name record of the face reads "Apple Color Emoji", the font the `sbix`
    /// placement rule of `raster/strike.rs` is for. Read from the `name` table once, in the
    /// model's panic boundary, then kept: `false` for a retired font and for a call that
    /// panics.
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

    /// Parses the font's model again and drops its weight instances (see `probe::Model::renew`).
    pub(crate) fn renew_model(&self) {
        self.model.renew(&self.bytes, self.index);
    }

    /// The shape plans the font keeps ([`crate::shape::plans`]).
    pub(crate) fn shape_plans(&self) -> &crate::shape::plans::ShapePlans {
        self.model.plans()
    }

    /// How many weight instances the font keeps.
    #[cfg(test)]
    pub(crate) fn kept_instances(&self) -> usize {
        self.model.kept_instances()
    }

    /// Retires the font as a panic in a call into its model does, for tests of what meets a
    /// retired font.
    #[cfg(test)]
    pub(crate) fn retire_by_panic(&self) {
        probe::panic_on_call(0);
        assert!(
            self.model.call(|_| ()).is_none(),
            "the seam's panic retires the font"
        );
    }

    /// How the font's color glyphs can be drawn, read from its model's tables in its panic
    /// boundary: [`ColorFormat::Mono`] for a retired font.
    pub(crate) fn color_format(&self) -> ColorFormat {
        self.call(color_format_of).unwrap_or(ColorFormat::Mono)
    }
}

/// Whether `head`, `hhea` and `maxp` read and `head`'s units per em are within 16..=16384, the
/// range of [`units_per_em`] (which the model answers with a default of its own where `head`
/// says 0, so the table is read here). Every face the framework opened needed these while
/// ttf-parser read the fonts, and a face without them has no sound metrics: it is refused.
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

/// The colour format of `font`'s tables, in this order: color bitmaps (`sbix`, or `CBDT` with
/// `CBLC`), a `COLR` with version 0 records and a `CPAL`, `COLR` version 1 that read-fonts reads
/// with a `CPAL` it reads, a `COLR` that cannot be painted, none. Which of a glyph's records is
/// painted is decided per glyph ([`crate::colr::Records`]).
///
/// A table counts as there when the directory names it within the file, read or not; `sbix`
/// also needs a `maxp` that reads (read-fonts reads `sbix` by the glyph count, and a `maxp` it
/// cannot read would hide whether the `sbix` record is there). `COLR` must read for layers and
/// paint graphs: read-fonts reads its header (14 bytes) and version, and for paint graphs the
/// version 1 lists (see [`v1_lists_read`]).
///
/// The `COLR` painter reads the table through read-fonts, so a table read-fonts reads is
/// painted: a `CPAL` of any version it reads, with no palettes or with palette indices or colour
/// records past the table, and a variation store or delta set index map past the table. A paint
/// that cannot be read where a glyph is drawn leaves that glyph to its outline.
fn color_format_of(font: &read_fonts::model::Font) -> ColorFormat {
    use read_fonts::{ReadError, TableProvider};
    // Whether a read of a table found it, and what it needs, in the directory.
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
        // Version 1 with only paint graphs, which `colr` paints from the graphs, with palette 0
        // from the `CPAL`; a font with version 0 records is `Layers`, as above.
        Ok(colr) if colr.version() == 1 && cpal.is_ok() && v1_lists_read(colr) => {
            ColorFormat::ColrV1
        }
        _ if there(&colr) => ColorFormat::UnreadableColr,
        _ => ColorFormat::Mono,
    }
}

/// Whether read-fonts reads a version 1 `COLR`'s BaseGlyphList, and its LayerList, ClipList and
/// version 0 arrays where the table names them.
fn v1_lists_read(colr: &read_fonts::tables::colr::Colr<'_>) -> bool {
    matches!(colr.base_glyph_list(), Some(Ok(_)))
        && !matches!(colr.layer_list(), Some(Err(_)))
        && !matches!(colr.clip_list(), Some(Err(_)))
        && !matches!(colr.base_glyph_records(), Some(Err(_)))
        && !matches!(colr.layer_records(), Some(Err(_)))
}

/// `f`, which reads font bytes that no font model guards (the pre-pass, the scan for a
/// PostScript name), in `catch_unwind`: `None` when it panics, its payload dropped by
/// [`drop_panic_payload`](crate::unwind::drop_panic_payload). These reads keep nothing, so a
/// panic leaves nothing half made. With `panic = "abort"` in a profile, `catch_unwind` catches
/// nothing; no profile sets it.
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
    /// Set by [`panic_on_read`]: the next [`catch_read`] on this thread panics.
    static PANIC_ON_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Makes the next read in [`catch_read`] on this thread panic, once.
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

/// The units per em of `font`'s `head`, when they are within 16..=16384, the range the
/// OpenType spec gives and ttf-parser required of every face it parsed; `None` otherwise, and
/// such a font shapes to no glyphs.
pub(crate) fn units_per_em(font: &read_fonts::model::Font) -> Option<u16> {
    Some(font.units_per_em()).filter(|upem| (16..=16384).contains(upem))
}

/// `font`'s `OS/2` table as ttf-parser 0.25.1 read it, which line metrics and weight decisions
/// followed before the font model: absent when it is shorter than its version's fields, or of a
/// version past 5.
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

/// The most encoding records each `cmap` and `DMAP` table of a usable font may have (`DMAP`
/// has `cmap`'s format, and the shaper maps through it first). Real fonts have at most ten
/// (one per platform and encoding). A work bound, not a guard against a panic: with the check
/// off, `cmap` tables of 65, 2,000 and 65,535 records open and shape with no panic in
/// read-fonts and harfrust (checked 2026-12-12). It keeps the walks over the records of both
/// tables short: read-fonts' choice of a subtable, made for the shaper and again for the
/// coverage scan ([`crate::fallback`]).
const MAX_CMAP_RECORDS: u16 = 64;

/// Whether the face count of a font collection's header fits the file: its list of face
/// offsets (4 bytes each, after a 12-byte header) lies within `bytes`. A file that is no
/// collection fits. Read from the raw header, so it runs before any parser reads a collection's
/// directory, and before the scan for a PostScript name. With the check off, a count of
/// `u32::MAX` is refused by read-fonts without a panic (checked 2026-12-12): the check is a
/// cheap refusal of a header that lies, before read-fonts reads the file, and guards no known
/// panic.
pub(crate) fn collection_fits(bytes: &[u8]) -> bool {
    bytes.get(..4) != Some(b"ttcf")
        || be32(bytes, 8)
            .is_none_or(|n| (n as usize).saturating_mul(4).saturating_add(12) <= bytes.len())
}

/// The tags whose tables the pre-pass checks.
const CHECKED_TAGS: [&[u8; 4]; 11] = [
    b"cmap", b"DMAP", b"COLR", b"CFF ", b"CFF2", b"fvar", b"avar", b"HVAR", b"VVAR", b"MVAR",
    b"GDEF",
];

/// Whether face `index` of `bytes` has an SFNT directory that names each checked tag at most
/// [`directory::MAX_TABLES_PER_TAG`] times, and whose tables pass [`counts_fit`],
/// [`variation_stores_fit`], [`locations_fit`], [`colr_regions_fit`] and [`cff2::table_fits`],
/// from one read of the directory.
fn tables_fit(bytes: &[u8], index: u32) -> bool {
    let directory = Directory::read(bytes, index);
    // read-fonts also opens a bare `CFF` table as a font, which is no format the framework
    // reads: a face needs its SFNT directory.
    directory.is_read()
        && directory.few_of_each(&CHECKED_TAGS)
        && counts_fit(&directory)
        && variation_stores_fit(&directory)
        && locations_fit(&directory)
        && directory.tables(b"COLR").all(colr_regions_fit)
        && directory.tables(b"CFF2").all(cff2::table_fits)
        && directory.tables(b"CFF ").all(cff2::table_fits)
}

/// Whether every `cmap` and `DMAP` table has at most [`MAX_CMAP_RECORDS`] encoding records,
/// and the 32-bit counts of the variable-length lists we read fit their tables:
/// the groups of each format 12 and 13 subtable of either table, the selector records and the
/// two kinds of UVS table of each format 14 subtable, and the BaseGlyphList, LayerList and
/// ClipList of a version 1 `COLR` table. Checked on every table of the tag in the face's
/// [`Directory`], before any parser sees the tables (the collection header's own count is
/// checked first, by [`collection_fits`]). A face whose directory cannot be read is refused
/// before this runs, by [`tables_fit`].
///
/// What each count protects (each fixture read with its check off, 2026-12-12): read-fonts and
/// harfrust read every fixture without a panic, a count near `u32::MAX` included. The checks
/// keep the counts the raw readers rely on within their tables: `Coverage::of` reads the groups
/// of formats 12 and 13, and the `COLR` budget ([`crate::colr`]) reads the lists raw. The
/// format 14 and the other counts are refusals of tables that lie about their size.
fn counts_fit(directory: &Directory<'_>) -> bool {
    directory.tables(b"cmap").all(cmap_counts_fit)
        && directory.tables(b"DMAP").all(cmap_counts_fit)
        && directory.tables(b"COLR").all(colr_counts_fit)
}

/// [`counts_fit`] for one `cmap` table.
fn cmap_counts_fit(cmap: &[u8]) -> bool {
    let records = be16(cmap, 2).unwrap_or(0);
    if records > MAX_CMAP_RECORDS {
        return false;
    }
    (0..usize::from(records))
        .map_while(|i| be32(cmap, 4 + 8 * i + 4))
        .all(|at| subtable_counts_fit(cmap, at as usize))
}

/// [`counts_fit`] for one `COLR` table: a version 1 table's lists.
fn colr_counts_fit(colr: &[u8]) -> bool {
    if be16(colr, 0) != Some(1) {
        return true;
    }
    // (header offset, bytes before the records, record size): the BaseGlyphList, the
    // LayerList, and the ClipList (a format byte, then the count).
    [(14, 4, 6), (18, 4, 4), (22, 5, 7)]
        .into_iter()
        .all(|(field, head, stride)| {
            let at = be32(colr, field).unwrap_or(0) as usize;
            // An offset of 0 is no list, and one past the table leaves the list unreadable,
            // which the readers handle.
            at == 0
                || be32(colr, at + head as usize - 4)
                    .is_none_or(|count| fits(colr, at, head, stride, count))
        })
}

/// The most work, in units of [`crate::raster::work`], that placing a font on its axes for one
/// weight may take. It is done for the first glyph at the weight, shaped or drawn.
const MAX_LOCATION_WORK: u64 = 1_000_000;

/// Whether read-fonts places the face at a weight within [`MAX_LOCATION_WORK`]: it puts the axes
/// of `fvar` in order, looks through the map `avar` has for each, and with an `avar` of version 2
/// works out a delta for each axis, from every region its row names on every axis of the region.
fn locations_fit(directory: &Directory<'_>) -> bool {
    use read_fonts::{FontRead, tables::avar::Avar};
    const AXIS_WORK: u64 = 32;
    /// One axis of a region, as in [`crate::raster::work`].
    const REGION_AXIS_WORK: u64 = 4;
    /// A record of a map is 4 bytes, looked at twice.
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

/// Whether each data subtable of a version 1 `COLR` table's variation store names at most
/// [`MAX_REGION_INDEXES`] regions: read-fonts walks them for every number of a variable paint, so
/// the budget of a colour glyph counts on the bound.
fn colr_regions_fit(colr: &[u8]) -> bool {
    let store = || {
        let at = be32(colr, 30).filter(|&at| at != 0 && be16(colr, 0) != Some(0))?;
        let store = colr.get(at as usize..)?;
        Some((store, be16(store, 6)?))
    };
    store().is_none_or(|(store, count)| cff2::region_indexes_fit(store, count))
}

/// `at + head + stride * count` within `t`, without overflow.
fn fits(t: &[u8], at: usize, head: u64, stride: u64, count: u32) -> bool {
    (at as u64) + head + stride * u64::from(count) <= t.len() as u64
}

/// Whether the counts of the `cmap` subtable at `at` fit `cmap`: the groups of a format 12 or
/// 13 subtable, or the lists of a format 14 one. Another format has no count checked here, and
/// a subtable whose header is cut off passes: read-fonts refuses it.
fn subtable_counts_fit(cmap: &[u8], at: usize) -> bool {
    match be16(cmap, at) {
        Some(12 | 13) => be32(cmap, at + 12).is_none_or(|count| fits(cmap, at, 16, 12, count)),
        Some(14) => format_14_counts_fit(cmap, at),
        _ => true,
    }
}

/// Whether the counts of the format 14 (Unicode variation sequences) subtable at `at` fit
/// `cmap`: its selector records (11 bytes each, after a 10-byte header), and for each record the
/// count of its Default UVS table (4-byte ranges) and of its Non-Default UVS table (5-byte
/// mappings), both counted from the subtable's start. The records are checked first, so the walk
/// is as long as the table is, and nothing is allocated.
fn format_14_counts_fit(cmap: &[u8], at: usize) -> bool {
    let Some(records) = be32(cmap, at + 6) else {
        return true;
    };
    if !fits(cmap, at, 10, 11, records) {
        return false;
    }
    (0..records as usize).all(|i| {
        let record = at + 10 + 11 * i;
        // (offset of the table in the record, size of one of its entries.)
        [(3, 4), (7, 5)].into_iter().all(|(field, stride)| {
            // An offset of 0 means no table.
            let Some(offset) = be32(cmap, record + field).filter(|&o| o != 0) else {
                return true;
            };
            let table = at.saturating_add(offset as usize);
            be32(cmap, table).is_none_or(|count| fits(cmap, table, 4, stride, count))
        })
    })
}

/// Whether the item variation stores of every `HVAR` and `VVAR` (advances), `MVAR` (metrics),
/// `GDEF` (variable positioning) and `COLR` (variable paints) in the face's [`Directory`] are
/// within the spec's ranges: a store that adds a row's word and byte delta counts and doubles
/// them for long words past `u16`, multiplies a region index by the region list's axis count
/// past `u16`, or has region coordinates that subtract past `i16`, is refused whole, as
/// [`counts_fit`] refuses a font, so text in it goes to the next fallback font.
///
/// Each of these stores overflowed the `u16` and `i16` arithmetic of ttf-parser, the reader the
/// check was written for. With the check off (2026-12-12), read-fonts and harfrust read each
/// overflowing store and shape at 100 to 900 with no panic, so it refuses fonts that break the
/// spec and no longer keeps a known panic out.
///
/// A store is checked against the spec, which keeps all of that in range: region coordinates
/// within -1..=1, a region list whose regions times axes (plus the face's axes, which the walk
/// adds) fits `u16`, and for each data subtable at most as many word deltas as region indexes,
/// region indexes below the region count, and rows that fit `u16` and the table. Each distinct
/// data subtable is checked once, and they must not overlap, which keeps the work within the
/// store's length. A store the checked tables do not read (a table too short, an offset of 0 or
/// past the table, another format) passes. The store of a `CFF2` table, in its top DICT, is not
/// checked against these ranges: read-fonts' CFF reader (`ps/cff`) reads it, inside the font
/// model's panic boundary, and [`cff2`] bounds the region indexes it names.
fn variation_stores_fit(directory: &Directory<'_>) -> bool {
    // The most axes any `fvar` names: the store check is the stricter for more.
    let axes = directory
        .tables(b"fvar")
        .filter_map(|t| be16(t, 8))
        .max()
        .unwrap_or(0);
    // Each table a store is read from, and where in it the store starts (none for an offset of
    // 0, which is no store).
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
            // A 16-bit offset after the record size and count; 0 means none.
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

/// Whether one item variation store (`s`, from its start to the table's end) is within the
/// spec's ranges (see [`variation_stores_fit`]). `axes` is the face's axis count.
fn store_fits(s: &[u8], axes: u16) -> bool {
    const ONE: i16 = 16384;
    // These hold no store to check.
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
    // A list whose regions times axes overflow u16, or that runs past the store, is no list.
    let records = u32::from(region_axes) * u32::from(region_count);
    if records > u32::from(u16::MAX) {
        return true;
    }
    let Some(list) = s.get(regions_at + 4..regions_at + 4 + 6 * records as usize) else {
        return true;
    };
    // A region's records start at its index times the axis count, and the walk adds up to the
    // face's axis count to that, in u16.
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
    // Each distinct subtable once, in order. Two offsets may name the same subtable (fontTools
    // and hb-subset merge identical ones), but no compiler starts one inside another, so a
    // partial overlap is refused. Then the region indexes checked add up to less than the
    // store's length. Read once per offset, aliased subtables would cost offsets times indexes
    // (4.3 billion reads).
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
        // A row's length, as the spec gives it: it must fit u16.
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
    /// Region indexes [`store_fits`] has read on this thread, for tests of its work bound.
    static INDEX_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The big-endian `u16` at `at` in `t`, if it is there.
fn be16(t: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(t.get(at..at + 2)?.try_into().ok()?))
}

/// The big-endian `u32` at `at` in `t`, if it is there.
fn be32(t: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(t.get(at..at + 4)?.try_into().ok()?))
}

/// What a font has for color glyphs, as far as drawing goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColorFormat {
    /// Outlines only.
    Mono,
    /// Color bitmaps (`sbix`, or `CBDT` with `CBLC`): PNG or raw RGBA strikes, scaled to size.
    Bitmap,
    /// A `COLR` with version 0 records and a `CPAL` palette (in a version 0 table, or in a later
    /// one that also has version 0 records): each glyph is painted from its version 1 paint
    /// graph where it has one, else from its version 0 layers.
    Layers,
    /// `COLR` version 1 with no version 0 records, a `CPAL` and no color bitmaps: its paint
    /// graphs are drawn by [`crate::colr`].
    ColrV1,
    /// A `COLR` table that cannot be painted (no palette, or a table or palette read-fonts
    /// cannot read) and no color bitmaps: the glyphs are drawn from their plain outlines, in
    /// the text color.
    UnreadableColr,
}

impl Detached for ColorFormat {}

impl ColorFormat {
    /// Whether glyphs of this font may come out in color.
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
    /// How many times this thread read a font's family name for the Apple test.
    static NAME_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The reads of a font's family name for the Apple test on this thread.
#[cfg(test)]
pub(crate) fn name_reads() -> u64 {
    NAME_READS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod fuzz_seeds;
