//! A face's table directory as the pre-pass reads it: every table of a tag, so a check of a tag
//! covers whichever one a reader takes.

use read_fonts::FontRef;
use read_fonts::types::Tag;

/// The table directory of one face of a font file, as read-fonts (the font model) reads it. A
/// hostile directory may name a tag more than once, so [`Directory::tables`] gives every table
/// of a tag and a check covers whichever record a reader takes.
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

    /// Whether a directory was read: a font file that is no SFNT (a bare `CFF` table, a Type 1
    /// or CID-keyed font) has none.
    pub(super) fn is_read(&self) -> bool {
        self.directory.is_some()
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
