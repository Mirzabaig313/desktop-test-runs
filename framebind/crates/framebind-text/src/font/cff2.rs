//! Bounds on the cost of the `CFF` and `CFF2` tables: the regions and axes a `blend` walks, and the
//! DICTs read before a glyph.
//!
//! A `blend` walks every region of its data subtable, even when it blends no value, and computes
//! the scalars of the regions past the first [`PRECOMPUTED_REGIONS`] again each time. This limits
//! time only. The readers themselves are bounds-checked.

use read_fonts::ps::cff::dict::{Entry, entries};
use read_fonts::ps::cff::{CffFontRef, index::Index};
use read_fonts::tables::variations::ItemVariationStore;
use read_fonts::tables::{cff::Cff, cff2::Cff2};
use read_fonts::{FontData, FontRead};

use super::{be16, be32};
use crate::raster::work::BlendWork;

/// Most region indexes of one data subtable of a `CFF2` or `COLR` store. Real fonts name about 5.
pub(crate) const MAX_REGION_INDEXES: u16 = 64;

/// Most axes of a `CFF2` store's regions. Real fonts have up to 4.
const MAX_REGION_AXES: u16 = 64;

/// Most work, in units of [`crate::raster::work`], for reading one DICT. read-fonts keeps only the
/// first 8 Private DICTs and reads another again for each glyph. The costliest one found in a real
/// font takes 2,072.
pub(crate) const MAX_DICT_WORK: u64 = 20_000;

/// Most work for all Font DICTs and Private DICTs of a font together. Real fonts take up to 8,028.
const MAX_DICTS_WORK: u64 = 2_000_000;

/// `MAX_PRECOMPUTED_SCALARS` in read-fonts' `ps/cff/blend.rs`: the regions whose scalars are
/// computed once per subtable.
pub(crate) const PRECOMPUTED_REGIONS: u64 = 16;

/// Whether a `CFF2` or `CFF` table is cheap enough to read. A table read-fonts cannot read passes,
/// because it draws nothing.
///
/// The first byte says which of the two it is, whatever its tag. The store is the one read-fonts
/// draws with, since a DICT can name several.
pub(super) fn table_fits(table: &[u8]) -> bool {
    let data = FontData::new(table);
    let top = match table.first() {
        Some(1) => Cff::read(data).ok().and_then(|cff| cff.top_dicts().get(0)),
        Some(2) => Cff2::read(data).ok().map(|cff| cff.top_dict_data()),
        _ => None,
    };
    let Some(top) = top else {
        return true;
    };
    if BlendWork::default().of_dict(top) > MAX_DICT_WORK {
        return false;
    }
    let Ok(font) = CffFontRef::new(table, 0, None) else {
        return true;
    };
    regions_fit(&font) && dicts_fit(&font, top)
}

/// Whether every data subtable of the variation store names at most [`MAX_REGION_INDEXES`] regions,
/// of at most [`MAX_REGION_AXES`] axes.
fn regions_fit(font: &CffFontRef<'_>) -> bool {
    let Some(store) = font.var_store() else {
        return true;
    };
    // Without a list of regions no subtable is walked.
    let axes = store
        .variation_region_list()
        .ok()
        .map(|list| list.axis_count());
    axes.is_none_or(|axes| axes <= MAX_REGION_AXES)
        && most_regions(store) <= u64::from(MAX_REGION_INDEXES)
}

pub(crate) fn most_regions(store: &ItemVariationStore<'_>) -> u64 {
    let subtables = store.item_variation_data();
    let regions = subtables.iter().flatten().flatten();
    let regions = regions.map(|data| u64::from(data.region_index_count()));
    regions.max().unwrap_or(0)
}

/// Whether each of the `count` data subtables of the raw item variation store `store` names at most
/// [`MAX_REGION_INDEXES`] regions.
pub(super) fn region_indexes_fit(store: &[u8], count: u16) -> bool {
    (0..usize::from(count)).all(|i| {
        let subtable = be32(store, 8 + 4 * i).map(|o| o as usize);
        // Item count, word delta count, then the region index count.
        subtable
            .and_then(|at| be16(store, at.checked_add(4)?))
            .is_none_or(|indexes| indexes <= MAX_REGION_INDEXES)
    })
}

/// The work of reading the top DICT, and of reading Font DICT `index` with its Private DICT, as for
/// a glyph whose DICTs are not kept. [`table_fits`] has bounded each DICT. `None` when there is no
/// such DICT.
pub(crate) fn subfont_work(font: &CffFontRef<'_>, index: u16) -> Option<(u64, u64)> {
    let (table, blend) = (font.data(), BlendWork::of(font));
    let top = match font.version() {
        1 => Cff::read(FontData::new(table)).ok()?.top_dicts().get(0)?,
        _ => Cff2::read(FontData::new(table)).ok()?.top_dict_data(),
    };
    let array = entries(top, None)
        .flatten()
        .filter_map(|entry| match entry {
            Entry::FdArrayOffset(at) => table.get(at..),
            _ => None,
        });
    let dicts = Index::new(array.last()?, font.version() == 2).ok()?;
    let dict = dicts.get(usize::from(index))?;
    let private = entries(dict, None)
        .flatten()
        .filter_map(|entry| match entry {
            Entry::PrivateDictRange(range) => table.get(range),
            _ => None,
        });
    let private = private.last().unwrap_or_default();
    let top = BlendWork::default().of_dict(top);
    Some((top, blend.of_dict(dict) + blend.of_dict(private)))
}

/// Whether the Font DICTs and Private DICTs take at most [`MAX_DICT_WORK`] each and
/// [`MAX_DICTS_WORK`] together.
fn dicts_fit(font: &CffFontRef<'_>, top: &[u8]) -> bool {
    let table = font.data();
    let blend = BlendWork::of(font);
    let mut left = MAX_DICTS_WORK;
    let mut read = |dict: &[u8]| {
        let work = blend.of_dict(dict);
        left = left.saturating_sub(work);
        work <= MAX_DICT_WORK && left > 0
    };
    let private = |entry: Entry| match entry {
        Entry::PrivateDictRange(range) => table.get(range),
        _ => None,
    };
    for entry in entries(top, None).flatten() {
        if let Entry::FdArrayOffset(at) = entry {
            let array = table.get(at..).unwrap_or_default();
            let Ok(dicts) = Index::new(array, font.version() == 2) else {
                continue;
            };
            // read-fonts numbers them in a `u16`.
            for i in 0..dicts.count().min(u32::from(u16::MAX)) {
                let Some(dict) = dicts.get(i as usize) else {
                    continue;
                };
                if !(read(dict)
                    && entries(dict, None)
                        .flatten()
                        .filter_map(private)
                        .all(&mut read))
                {
                    return false;
                }
            }
        } else if let Some(dict) = private(entry)
            && !read(dict)
        {
            return false;
        }
    }
    true
}
