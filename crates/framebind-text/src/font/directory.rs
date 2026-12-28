use read_fonts::FontRef;
use read_fonts::types::Tag;

/// The table directory of one face. A hostile directory may name a tag more than once, so
/// [`Directory::tables`] gives every table of a tag and a check covers whichever one a reader
/// takes.
pub(super) struct Directory<'a> {
    bytes: &'a [u8],
    directory: Option<read_fonts::TableDirectory<'a>>,
}

impl<'a> Directory<'a> {
    pub(super) fn read(bytes: &'a [u8], index: u32) -> Directory<'a> {
        let directory = FontRef::from_index(bytes, index)
            .ok()
            .map(|font| font.table_directory);
        Directory { bytes, directory }
    }

    /// False for a file that is no SFNT, such as a bare `CFF` table or a Type 1 font.
    pub(super) fn is_read(&self) -> bool {
        self.directory.is_some()
    }

    /// Every table with `tag`, without those that run past the file.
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

    /// Whether the directory names each of `tags` at most [`MAX_TABLES_PER_TAG`] times, which
    /// bounds the work of checking them.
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

/// A font should name each table once. A few repeats are allowed because every reader opens such
/// fonts. Without a bound, 65,535 records could name one store and each would be checked.
pub(super) const MAX_TABLES_PER_TAG: usize = 4;
