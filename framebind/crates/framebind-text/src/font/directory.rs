//! A face's table directory as the pre-pass reads it: every table of a tag, so a check of a tag
//! covers whichever one a reader takes.

use read_fonts::FontRef;
use read_fonts::types::Tag;

use super::{be16, be32};

/// The table directory of one face of a font file, as read-fonts (the font model) reads it. The
/// readers find a table in different ways: ttf-parser's directory lookup and swash
/// binary-search the records, ttf-parser's face takes the last record of a tag, and read-fonts
/// the first of a directory that is not sorted. So [`Directory::tables`] gives every table of
/// a tag. The other readers take a face from the same directory: [`lists_agree`] refuses a
/// collection where they would not.
pub(super) struct Directory<'a> {
    bytes: &'a [u8],
    directory: Option<read_fonts::TableDirectory<'a>>,
}

impl<'a> Directory<'a> {
    /// The directory of face `index` of `bytes`; none when it cannot be read. One read serves
    /// every check of a load.
    pub(super) fn read(bytes: &'a [u8], index: u32) -> Directory<'a> {
        let directory = FontRef::from_index(bytes, index)
            .ok()
            .map(|font| font.table_directory);
        Directory { bytes, directory }
    }

    /// Every table with `tag` in the directory, in its order; a record whose table runs past
    /// the file has none.
    pub(super) fn tables(&self, tag: &[u8; 4]) -> impl Iterator<Item = &'a [u8]> + '_ {
        let tag = Tag::new(tag);
        let bytes = self.bytes;
        self.records()
            .filter(move |record| record.tag() == tag)
            .filter_map(move |record| {
                let start = record.offset() as usize;
                bytes.get(start..start.checked_add(record.length() as usize)?)
            })
    }

    /// Whether the directory names each of `tags` at most [`MAX_TABLES_PER_TAG`] times: a check
    /// runs once per table of its tag, so this bounds its work at that many times the file.
    pub(super) fn few_of_each(&self, tags: &[&[u8; 4]]) -> bool {
        tags.iter().all(|tag| {
            let tag = Tag::new(tag);
            self.records().filter(|record| record.tag() == tag).count() <= MAX_TABLES_PER_TAG
        })
    }

    /// Whether the directory has a table with `tag`.
    pub(super) fn has(&self, tag: &[u8; 4]) -> bool {
        self.tables(tag).next().is_some()
    }

    fn records(&self) -> impl Iterator<Item = &'a read_fonts::TableRecord> + '_ {
        self.directory
            .iter()
            .flat_map(|directory| directory.table_records().iter())
    }
}

/// The most tables of one checked tag a face's directory may name (see
/// [`Directory::few_of_each`]). A font names each table once. The bound is 4, not 1, so a font
/// with a few repeated records, which every reader opens, still loads; more refuse the font, so
/// the pre-pass reads each table it checks at most this many times: 65,535 records naming one
/// store would otherwise make its check 65,535 times as long.
pub(super) const MAX_TABLES_PER_TAG: usize = 4;

/// Whether every reader takes face `index` of `bytes` from one directory. read-fonts takes a
/// version 1.1 or 2.1 collection's faces from its extended offset list, ttf-parser and swash
/// from its first list. Such a file whose two lists name different directories for the face
/// (or one list has no such face) is refused: shaping would read one face and rasterising
/// another. Each list's entry is read within its own face count. Any other file passes. The
/// check goes when ttf-parser and swash, which read the first list, leave the crate.
pub(super) fn lists_agree(bytes: &[u8], index: u32) -> bool {
    if !reads_extended_list(bytes) {
        return true;
    }
    // Entry `index` of the offset list whose count is at `count_at`.
    let entry = |count_at: usize| -> Option<u32> {
        let count = be32(bytes, count_at)?;
        let at = (index < count).then(|| (index as usize).checked_mul(4))??;
        be32(bytes, count_at.checked_add(4)?.checked_add(at)?)
    };
    let extended_count_at = be32(bytes, 8).and_then(|fonts| {
        // The DSIG fields of a version 2 header come between the two lists.
        let dsig = if be16(bytes, 4) == Some(2) { 12 } else { 0 };
        (fonts as usize).checked_mul(4)?.checked_add(12 + dsig)
    });
    let first = entry(8);
    first.is_some() && extended_count_at.and_then(entry) == first
}

/// Whether `bytes` is a collection read-fonts reads from its extended offset list (version 1.1
/// or 2.1 or later, by its major and minor version), where ttf-parser and swash read the first.
fn reads_extended_list(bytes: &[u8]) -> bool {
    bytes.get(..4) == Some(b"ttcf")
        && matches!(be16(bytes, 4), Some(1 | 2))
        && be16(bytes, 6).is_some_and(|minor| minor >= 1)
}
