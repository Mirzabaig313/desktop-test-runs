//! Finding the face of a font file that has a given PostScript name.
//!
//! A platform that lists its fonts by name (Apple's CoreText) does not know where a face sits
//! inside a collection file. The scan reads each face's `name` table and its `fvar` named
//! instances, so a chain entry can say "the face called `.PingFangUITextSC-Regular`".

use read_fonts::tables::name::{Name, NameRecord};
use read_fonts::types::{NameId, Tag};
use read_fonts::{FileRef, FontRead, FontRef};

/// The most faces of one font file read for a PostScript name. The largest collection read on
/// the Mac this was written on, `PingFangUI.ttc`, has 32. A file that claims more has its first
/// 256 faces scanned and the rest left alone.
pub const MAX_COLLECTION_FACES: u32 = 256;

/// The index of the face of `data` called `name`, or `None` when no face within
/// [`MAX_COLLECTION_FACES`] carries it.
///
/// The first face whose `name` table gives `name` as its PostScript name (name id 6) wins; else
/// the first face with a variation named instance (`fvar`) whose PostScript name is `name`.
/// A match on an instance gives its face and applies none of the instance's axis values: the
/// weight axis is set per text style.
///
/// No font model guards these reads (the scan runs before a face is chosen), so they run in
/// their own `catch_unwind` ([`super::catch_read`]): a panic finds no face.
pub(crate) fn find_postscript(data: &[u8], name: &str) -> Option<u32> {
    if !super::collection_fits(data) {
        return None;
    }
    super::catch_read(|| scan(data, name))?
}

/// [`find_postscript`]'s scan. read-fonts counts a collection's faces from the list it reads
/// them from: the first offset list, or the extended one of a version 1.1 or 2.1 collection.
fn scan(data: &[u8], name: &str) -> Option<u32> {
    let file = FileRef::new(data).ok()?;
    let faces = match &file {
        FileRef::Font(_) => 1,
        FileRef::Collection(collection) => collection.len().min(MAX_COLLECTION_FACES),
    };
    let mut by_instance = None;
    for index in 0..faces {
        let face = match &file {
            FileRef::Font(font) => font.clone(),
            FileRef::Collection(collection) => match collection.get(index) {
                Ok(face) => face,
                Err(_) => continue,
            },
        };
        let Some(names) = table(&face, b"name").and_then(|t| Name::read(t.into()).ok()) else {
            continue;
        };
        let matching = matching_ids(&names, name);
        if matching.is_empty() {
            continue;
        }
        if matching
            .binary_search(&NameId::POSTSCRIPT_NAME.to_u16())
            .is_ok()
        {
            return Some(index);
        }
        if by_instance.is_none()
            && table(&face, b"fvar").is_some_and(|fvar| has_instance_named(fvar, &matching))
        {
            by_instance = Some(index);
        }
    }
    by_instance
}

/// Whether a family name record (name id 1) of `names` reads `family`. It allocates nothing.
pub(crate) fn has_family_name(names: &Name<'_>, family: &str) -> bool {
    let strings = names.string_data().as_bytes();
    names.name_record().iter().any(|record| {
        record.name_id() == NameId::FAMILY_NAME && record_reads(strings, record, family)
    })
}

/// The bytes of `face`'s table `tag`, if it has one.
fn table<'a>(face: &FontRef<'a>, tag: &[u8; 4]) -> Option<&'a [u8]> {
    face.table_data(Tag::new(tag)).map(|data| data.as_bytes())
}

/// The sorted, distinct name ids of the records whose string is `name`. A record whose string
/// runs past the table names nothing.
fn matching_ids(names: &Name<'_>, name: &str) -> Vec<u16> {
    let strings = names.string_data().as_bytes();
    let mut ids: Vec<u16> = names
        .name_record()
        .iter()
        .filter(|record| record_reads(strings, record, name))
        .map(|record| record.name_id().to_u16())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Whether `record`'s string in the table's `strings` is `name`. A record whose string runs past
/// the table reads nothing.
fn record_reads(strings: &[u8], record: &NameRecord, name: &str) -> bool {
    let at = record.string_offset().to_u32() as usize;
    let Some(text) = strings.get(at..at + usize::from(record.length())) else {
        return false;
    };
    match (record.platform_id(), record.encoding_id()) {
        // Unicode, and Windows' symbol and BMP encodings: UTF-16BE.
        (0, _) | (3, 0 | 1) => utf16_be_is(text, name),
        // PostScript names are ASCII, which Mac Roman shares.
        (1, _) => text == name.as_bytes(),
        _ => false,
    }
}

/// Whether the UTF-16BE `bytes` spell `name`.
fn utf16_be_is(bytes: &[u8], name: &str) -> bool {
    let (pairs, rest) = bytes.as_chunks::<2>();
    rest.is_empty()
        && pairs
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .eq(name.encode_utf16())
}

/// Whether the `fvar` table has a named instance whose PostScript name id is in `ids`
/// (sorted). Instances without the optional PostScript name id have none to match, and a table
/// whose axes or instances run past its end is read as far as it goes.
fn has_instance_named(fvar: &[u8], ids: &[u16]) -> bool {
    let u16_at = |at: usize| -> Option<usize> {
        let bytes = fvar.get(at..at.checked_add(2)?)?;
        Some(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])))
    };
    let (Some(axes_at), Some(axis_count), Some(axis_size), Some(count), Some(size)) =
        (u16_at(4), u16_at(8), u16_at(10), u16_at(12), u16_at(14))
    else {
        return false;
    };
    // subfamilyNameID and flags, a Fixed per axis, then the optional postScriptNameID.
    let id_at = 4 + 4 * axis_count;
    if size < id_at + 2 {
        return false;
    }
    let Some(first) = axes_at.checked_add(axis_count * axis_size) else {
        return false;
    };
    (0..count)
        .map_while(|i| u16_at(first.checked_add(i * size)?.checked_add(id_at)?))
        .any(|id| u16::try_from(id).is_ok_and(|id| ids.binary_search(&id).is_ok()))
}
