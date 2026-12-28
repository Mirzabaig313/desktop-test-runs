//! Finds the face of a font file that has a given PostScript name, for platforms such as CoreText
//! that list fonts by name and do not say where a face sits in a collection.

use read_fonts::tables::name::{Name, NameRecord};
use read_fonts::types::{NameId, Tag};
use read_fonts::{FileRef, FontRead, FontRef};

/// Most faces of one file that are searched for a PostScript name. Later faces are ignored.
pub const MAX_COLLECTION_FACES: u32 = 256;

/// The index of the face of `data` called `name`, within the first [`MAX_COLLECTION_FACES`].
///
/// The first face with that PostScript name wins, else the first with a variation named instance of
/// that name. The instance's axis values are not applied: the weight comes from the text style.
///
/// `None` also when a read panics, since no font model guards these reads.
pub(crate) fn find_postscript(data: &[u8], name: &str) -> Option<u32> {
    if !super::collection_fits(data) {
        return None;
    }
    super::catch_read(|| scan(data, name))?
}

/// `len` counts the faces of the list they are read from, which in a 2.1 collection can be the
/// extended one.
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

/// Whether a family name (name id 1) reads `family`. Allocates nothing.
pub(crate) fn has_family_name(names: &Name<'_>, family: &str) -> bool {
    let strings = names.string_data().as_bytes();
    names.name_record().iter().any(|record| {
        record.name_id() == NameId::FAMILY_NAME && record_reads(strings, record, family)
    })
}

fn table<'a>(face: &FontRef<'a>, tag: &[u8; 4]) -> Option<&'a [u8]> {
    face.table_data(Tag::new(tag)).map(|data| data.as_bytes())
}

/// The sorted, distinct ids of the records that read `name`.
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

/// False for a record whose string runs past the table.
fn record_reads(strings: &[u8], record: &NameRecord, name: &str) -> bool {
    let at = record.string_offset().to_u32() as usize;
    let Some(text) = strings.get(at..at + usize::from(record.length())) else {
        return false;
    };
    match (record.platform_id(), record.encoding_id()) {
        // Unicode, and Windows' symbol and BMP encodings.
        (0, _) | (3, 0 | 1) => utf16_be_is(text, name),
        // PostScript names are ASCII, which Mac Roman shares.
        (1, _) => text == name.as_bytes(),
        _ => false,
    }
}

fn utf16_be_is(bytes: &[u8], name: &str) -> bool {
    let (pairs, rest) = bytes.as_chunks::<2>();
    rest.is_empty()
        && pairs
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .eq(name.encode_utf16())
}

/// Whether `fvar` has a named instance whose PostScript name id is in the sorted `ids`. A cut-off
/// table is read as far as it goes.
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
