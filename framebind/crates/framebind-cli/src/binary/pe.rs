//! The PE reader: processor, subsystem, imported DLLs, load flags, resources and the PDB path.
//! Addresses are resolved through the section table.
//!
//! Takes PE32+ (64-bit) files only. Layout: Microsoft's "PE Format",
//! <https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>. The `RSDS` record is not
//! documented there.
//!
//! A section alignment below the page size, which the format allows, is refused.

use super::{
    BinaryError, ByteSource, add, multiply, name_at, piece, to_u64, to_usize, u16_at, u32_at,
};

/// For the import and the delay import directory each.
pub(crate) const MAX_IMPORTED_DLLS: usize = 256;

/// Windows loads no file with more. A linker writes about a dozen.
pub(crate) const MAX_SECTIONS: u16 = 96;

/// Entries in the root of the resource directory, one per type.
pub(crate) const MAX_RESOURCE_TYPES: usize = 1_024;

/// A linker writes about five.
pub(crate) const MAX_DEBUG_ENTRIES: usize = 64;

/// `IMAGE_SUBSYSTEM_WINDOWS_GUI`: opens no console.
pub(crate) const SUBSYSTEM_WINDOWS: u16 = 2;

/// `IMAGE_SUBSYSTEM_WINDOWS_CUI`.
#[cfg(test)]
pub(crate) const SUBSYSTEM_CONSOLE: u16 = 3;

/// Imports load from `System32` only. Documented at `LoadLibraryExW`.
pub(crate) const LOAD_LIBRARY_SEARCH_SYSTEM32: u16 = 0x0800;

/// A page. With a smaller alignment the loader maps the file without the section table.
pub(crate) const MIN_SECTION_ALIGNMENT_BYTES: u32 = 0x1000;

/// The unit of `PointerToRawData`, and the smallest `FileAlignment`.
pub(crate) const RAW_DATA_ALIGNMENT_BYTES: u32 = 0x200;

/// The largest `FileAlignment`.
pub(crate) const MAX_FILE_ALIGNMENT_BYTES: u32 = 0x1_0000;

const DOS_HEADER_BYTES: usize = 64;
/// `e_lfanew`, the offset of the PE signature.
const PE_OFFSET_AT: usize = 0x3C;
/// The signature and the COFF file header.
const PE_HEADER_BYTES: usize = 24;
/// Without the data directories.
const OPTIONAL_FIXED_BYTES: usize = 112;
/// With all 16 data directories.
const OPTIONAL_HEADER_BYTES: usize = 240;
const DIRECTORY_BYTES: usize = 8;
const DIRECTORIES: u32 = 16;
const SECTION_BYTES: usize = 40;
const RESOURCE_HEADER_BYTES: usize = 16;
const RESOURCE_ENTRY_BYTES: usize = 8;

const SIGNATURE: [u8; 4] = *b"PE\0\0";
const MAGIC_PE32_PLUS: u16 = 0x20B;
const SECTION_ALIGNMENT_AT: usize = 32;
const FILE_ALIGNMENT_AT: usize = 36;
const SUBSYSTEM_AT: usize = 68;
const DIRECTORY_COUNT_AT: usize = 108;

const IMPORT_DIRECTORY: u32 = 1;
const RESOURCE_DIRECTORY: u32 = 2;
const DEBUG_DIRECTORY: u32 = 6;
const LOAD_CONFIG_DIRECTORY: u32 = 10;
const DELAY_IMPORT_DIRECTORY: u32 = 13;

/// The layout of an import directory.
struct ImportKind {
    descriptor_bytes: usize,
    /// Where a descriptor holds the address of the DLL's name.
    name_at: usize,
    field: &'static str,
    name_field: &'static str,
}

/// `IMAGE_IMPORT_DESCRIPTOR`.
const IMPORTS: ImportKind = ImportKind {
    descriptor_bytes: 20,
    name_at: 12,
    field: "import directory",
    name_field: "imported DLL name",
};

/// `IMAGE_DELAYLOAD_DESCRIPTOR`. An old descriptor holds absolute addresses, which are in no
/// section and are refused.
const DELAY_IMPORTS: ImportKind = ImportKind {
    descriptor_bytes: 32,
    name_at: 4,
    field: "delay import directory",
    name_field: "delay-imported DLL name",
};

/// `RT_MANIFEST` and `RT_VERSION`.
const MANIFEST_RESOURCE: u32 = 24;
const VERSION_RESOURCE: u32 = 16;

/// `DependentLoadFlags` in the 64-bit load configuration.
const LOAD_FLAGS_AT: usize = 0x4E;
/// Up to the end of `DependentLoadFlags`.
const LOAD_CONFIG_READ_BYTES: usize = 0x50;

/// `IMAGE_DEBUG_DIRECTORY`: its size, and its type, data length and data offset.
const DEBUG_ENTRY_BYTES: usize = 28;
const DEBUG_KIND_AT: usize = 12;
const DEBUG_LENGTH_AT: usize = 16;
const DEBUG_OFFSET_AT: usize = 24;
/// `IMAGE_DEBUG_TYPE_CODEVIEW`: the record that names the PDB file.
const CODEVIEW: u32 = 2;
/// The start of that record, and the bytes before the path: the start, an id and an age.
const PDB_RECORD_START: [u8; 4] = *b"RSDS";
const PDB_RECORD_HEADER_BYTES: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PeMachine {
    /// `IMAGE_FILE_MACHINE_AMD64`.
    X86_64,
    /// `IMAGE_FILE_MACHINE_ARM64`.
    Aarch64,
}

impl PeMachine {
    const fn code(self) -> u16 {
        match self {
            Self::X86_64 => 0x8664,
            Self::Aarch64 => 0xAA64,
        }
    }
}

/// What the build checks need of an exe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeImage {
    /// [`SUBSYSTEM_WINDOWS`] or another value.
    pub(crate) subsystem: u16,
    /// In lowercase, in the file's order.
    pub(crate) imports: Vec<String>,
    /// In lowercase, in the file's order.
    pub(crate) delay_imports: Vec<String>,
    /// `None` when the load configuration is missing or too short.
    pub(crate) dependent_load_flags: Option<u16>,
    pub(crate) has_version_resource: bool,
    pub(crate) has_manifest: bool,
    /// Whether the PDB file is named with a folder, which is one of the building machine.
    pub(crate) names_pdb_folder: bool,
}

#[derive(Debug, Clone, Copy)]
struct Section {
    address: u32,
    memory_bytes: u32,
    file_bytes: u32,
    offset: u32,
}

/// The parts of the headers that the directories need.
struct Layout {
    subsystem: u16,
    directories: Vec<(u32, u32)>,
    sections: Vec<Section>,
}

impl Layout {
    /// `None` when the directory is missing or its address is zero.
    fn directory(&self, index: u32) -> Option<u32> {
        let (address, _) = *self.directories.get(usize::try_from(index).ok()?)?;
        (address != 0).then_some(address)
    }

    /// The size of data directory `index`.
    fn directory_bytes(&self, index: u32) -> u32 {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.directories.get(index))
            .map_or(0, |(_, bytes)| *bytes)
    }

    /// The file offset of `address`, and how many bytes follow it in its section.
    fn locate(&self, address: u64, field: &'static str) -> Result<(u64, u64), BinaryError> {
        for section in &self.sections {
            let start = u64::from(section.address);
            let held = match section.memory_bytes {
                0 => section.file_bytes,
                bytes => bytes.min(section.file_bytes),
            };
            let Some(into) = address.checked_sub(start) else {
                continue;
            };
            if into < u64::from(held) {
                let offset = add(u64::from(section.offset), into, field)?;
                let rest = u64::from(held)
                    .checked_sub(into)
                    .ok_or(BinaryError::Overflow { field })?;
                return Ok((offset, rest));
            }
        }
        Err(BinaryError::Malformed { field })
    }

    /// Reads `length` bytes at memory `address`, all in one section.
    fn read<S: ByteSource + ?Sized>(
        &self,
        source: &S,
        address: u64,
        length: usize,
        field: &'static str,
    ) -> Result<Vec<u8>, BinaryError> {
        let (offset, rest) = self.locate(address, field)?;
        if to_u64(length, field)? > rest {
            return Err(BinaryError::Malformed { field });
        }
        piece(source, offset, length, field)
    }
}

/// Reads an exe that was built for `machine`.
pub(crate) fn read<S: ByteSource + ?Sized>(
    source: &S,
    machine: PeMachine,
) -> Result<PeImage, BinaryError> {
    let layout = read_layout(source, machine)?;
    let imports = match layout.directory(IMPORT_DIRECTORY) {
        Some(address) => read_imports(source, &layout, address, &IMPORTS)?,
        None => Vec::new(),
    };
    let delay_imports = match layout.directory(DELAY_IMPORT_DIRECTORY) {
        Some(address) => read_imports(source, &layout, address, &DELAY_IMPORTS)?,
        None => Vec::new(),
    };
    let dependent_load_flags = match layout.directory(LOAD_CONFIG_DIRECTORY) {
        Some(address) => read_load_flags(source, &layout, address)?,
        None => None,
    };
    let (has_version_resource, has_manifest) = match layout.directory(RESOURCE_DIRECTORY) {
        Some(address) => resource_types(source, &layout, address)?,
        None => (false, false),
    };
    let names_pdb_folder = match layout.directory(DEBUG_DIRECTORY) {
        Some(address) => names_pdb_folder(source, &layout, address)?,
        None => false,
    };
    Ok(PeImage {
        subsystem: layout.subsystem,
        imports,
        delay_imports,
        dependent_load_flags,
        has_version_resource,
        has_manifest,
        names_pdb_folder,
    })
}

/// Reads the headers and the section table.
fn read_layout<S: ByteSource + ?Sized>(
    source: &S,
    machine: PeMachine,
) -> Result<Layout, BinaryError> {
    let dos = piece(source, 0, DOS_HEADER_BYTES, "DOS header")?;
    if dos.get(..2) != Some(b"MZ".as_slice()) {
        return Err(BinaryError::NotPe);
    }
    let pe_offset = u64::from(u32_at(&dos, PE_OFFSET_AT, "DOS header")?);
    let header = piece(source, pe_offset, PE_HEADER_BYTES, "PE header")?;
    if header.get(..4) != Some(SIGNATURE.as_slice()) {
        return Err(BinaryError::NotPe);
    }
    if u16_at(&header, 4, "PE header")? != machine.code() {
        return Err(BinaryError::WrongMachine);
    }
    let section_count = u16_at(&header, 6, "PE header")?;
    if section_count > MAX_SECTIONS {
        return Err(BinaryError::TooMany {
            field: "section table",
            limit: usize::from(MAX_SECTIONS),
        });
    }
    let optional_bytes = u16_at(&header, 20, "PE header")?;
    let optional_offset = add(
        pe_offset,
        to_u64(PE_HEADER_BYTES, "optional header")?,
        "optional header",
    )?;
    let (subsystem, directories) = read_optional(source, optional_offset, optional_bytes)?;
    let table_offset = add(optional_offset, u64::from(optional_bytes), "section table")?;
    let sections = read_sections(source, table_offset, section_count)?;
    Ok(Layout {
        subsystem,
        directories,
        sections,
    })
}

/// Reads the subsystem and the data directories. A file may have fewer than 16. Any after the 16th
/// are ignored.
fn read_optional<S: ByteSource + ?Sized>(
    source: &S,
    offset: u64,
    declared_bytes: u16,
) -> Result<(u16, Vec<(u32, u32)>), BinaryError> {
    const FIELD: &str = "optional header";
    let declared = usize::from(declared_bytes);
    if declared < OPTIONAL_FIXED_BYTES {
        return Err(BinaryError::Malformed {
            field: "optional header size",
        });
    }
    let header = piece(source, offset, declared.min(OPTIONAL_HEADER_BYTES), FIELD)?;
    if u16_at(&header, 0, FIELD)? != MAGIC_PE32_PLUS {
        return Err(BinaryError::Unsupported {
            field: "optional header magic",
        });
    }
    if u32_at(&header, SECTION_ALIGNMENT_AT, FIELD)? < MIN_SECTION_ALIGNMENT_BYTES {
        return Err(BinaryError::Malformed {
            field: "section alignment",
        });
    }
    let file_alignment = u32_at(&header, FILE_ALIGNMENT_AT, FIELD)?;
    if !file_alignment.is_power_of_two()
        || !(RAW_DATA_ALIGNMENT_BYTES..=MAX_FILE_ALIGNMENT_BYTES).contains(&file_alignment)
    {
        return Err(BinaryError::Malformed {
            field: "file alignment",
        });
    }
    let count = u32_at(&header, DIRECTORY_COUNT_AT, FIELD)?;
    let needed = add(
        to_u64(OPTIONAL_FIXED_BYTES, FIELD)?,
        multiply(u64::from(count), to_u64(DIRECTORY_BYTES, FIELD)?, FIELD)?,
        FIELD,
    )?;
    if needed > u64::from(declared_bytes) {
        return Err(BinaryError::Malformed {
            field: "data directory count",
        });
    }
    let mut directories = Vec::new();
    let directory_bytes = header
        .get(OPTIONAL_FIXED_BYTES..)
        .ok_or(BinaryError::PastEnd { field: FIELD })?;
    for directory in directory_bytes
        .as_chunks::<DIRECTORY_BYTES>()
        .0
        .iter()
        .take(to_usize(u64::from(count.min(DIRECTORIES)), FIELD)?)
    {
        directories.push((u32_at(directory, 0, FIELD)?, u32_at(directory, 4, FIELD)?));
    }
    Ok((u16_at(&header, SUBSYSTEM_AT, FIELD)?, directories))
}

/// The loader rounds an offset that is no multiple of [`RAW_DATA_ALIGNMENT_BYTES`], so one is
/// refused.
fn read_sections<S: ByteSource + ?Sized>(
    source: &S,
    offset: u64,
    count: u16,
) -> Result<Vec<Section>, BinaryError> {
    const FIELD: &str = "section table";
    let length = to_usize(
        multiply(u64::from(count), to_u64(SECTION_BYTES, FIELD)?, FIELD)?,
        FIELD,
    )?;
    let table = piece(source, offset, length, FIELD)?;
    table
        .as_chunks::<SECTION_BYTES>()
        .0
        .iter()
        .map(|entry| {
            let offset = u32_at(entry, 20, FIELD)?;
            if offset.checked_rem(RAW_DATA_ALIGNMENT_BYTES) != Some(0) {
                return Err(BinaryError::Malformed {
                    field: "section file offset",
                });
            }
            Ok(Section {
                memory_bytes: u32_at(entry, 8, FIELD)?,
                address: u32_at(entry, 12, FIELD)?,
                file_bytes: u32_at(entry, 16, FIELD)?,
                offset,
            })
        })
        .collect()
}

/// Reads the DLL names up to the all-zero descriptor. The directory's size is ignored: a loader
/// that stops there would read fewer names, never others.
fn read_imports<S: ByteSource + ?Sized>(
    source: &S,
    layout: &Layout,
    address: u32,
    kind: &ImportKind,
) -> Result<Vec<String>, BinaryError> {
    let descriptor_bytes = to_u64(kind.descriptor_bytes, kind.field)?;
    let mut names = Vec::new();
    for index in 0..=MAX_IMPORTED_DLLS {
        let at = add(
            u64::from(address),
            multiply(to_u64(index, kind.field)?, descriptor_bytes, kind.field)?,
            kind.field,
        )?;
        let descriptor = layout.read(source, at, kind.descriptor_bytes, kind.field)?;
        if descriptor.iter().all(|byte| *byte == 0) {
            return Ok(names);
        }
        if index == MAX_IMPORTED_DLLS {
            break;
        }
        let name_address = u64::from(u32_at(&descriptor, kind.name_at, kind.field)?);
        let (offset, rest) = layout.locate(name_address, kind.name_field)?;
        let name = name_at(source, offset, rest, kind.name_field)?;
        names.push(name.to_ascii_lowercase());
    }
    Err(BinaryError::TooMany {
        field: kind.field,
        limit: MAX_IMPORTED_DLLS,
    })
}

/// `None` when the structure's own size does not reach the field.
fn read_load_flags<S: ByteSource + ?Sized>(
    source: &S,
    layout: &Layout,
    address: u32,
) -> Result<Option<u16>, BinaryError> {
    const FIELD: &str = "load configuration";
    let size = layout.read(source, u64::from(address), 4, FIELD)?;
    let declared = to_usize(u64::from(u32_at(&size, 0, FIELD)?), FIELD)?;
    if declared < LOAD_CONFIG_READ_BYTES {
        return Ok(None);
    }
    let config = layout.read(source, u64::from(address), LOAD_CONFIG_READ_BYTES, FIELD)?;
    u16_at(&config, LOAD_FLAGS_AT, FIELD).map(Some)
}

/// Whether there is a version resource, and whether there is a manifest. Named entries come before
/// the ids and are skipped.
fn resource_types<S: ByteSource + ?Sized>(
    source: &S,
    layout: &Layout,
    address: u32,
) -> Result<(bool, bool), BinaryError> {
    const FIELD: &str = "resource directory";
    let root = layout.read(source, u64::from(address), RESOURCE_HEADER_BYTES, FIELD)?;
    let named = usize::from(u16_at(&root, 12, FIELD)?);
    let ids = usize::from(u16_at(&root, 14, FIELD)?);
    let count = named
        .checked_add(ids)
        .ok_or(BinaryError::Overflow { field: FIELD })?;
    if count > MAX_RESOURCE_TYPES {
        return Err(BinaryError::TooMany {
            field: FIELD,
            limit: MAX_RESOURCE_TYPES,
        });
    }
    let entries_at = add(
        u64::from(address),
        to_u64(RESOURCE_HEADER_BYTES, FIELD)?,
        FIELD,
    )?;
    let length = count
        .checked_mul(RESOURCE_ENTRY_BYTES)
        .ok_or(BinaryError::Overflow { field: FIELD })?;
    let entries = layout.read(source, entries_at, length, FIELD)?;
    let mut found = (false, false);
    for entry in entries
        .as_chunks::<RESOURCE_ENTRY_BYTES>()
        .0
        .iter()
        .skip(named)
    {
        // The name field of an id entry is the id. That of a named entry has the top bit set.
        match u32_at(entry, 0, FIELD)? {
            VERSION_RESOURCE => found.0 = true,
            MANIFEST_RESOURCE => found.1 = true,
            _ => {}
        }
    }
    Ok(found)
}

/// Whether a debug record names the PDB file with a folder.
fn names_pdb_folder<S: ByteSource + ?Sized>(
    source: &S,
    layout: &Layout,
    address: u32,
) -> Result<bool, BinaryError> {
    const FIELD: &str = "debug directory";
    const RECORD: &str = "debug record";
    let length = to_usize(u64::from(layout.directory_bytes(DEBUG_DIRECTORY)), FIELD)?;
    if length.checked_rem(DEBUG_ENTRY_BYTES) != Some(0) {
        return Err(BinaryError::Malformed { field: FIELD });
    }
    let most = MAX_DEBUG_ENTRIES
        .checked_mul(DEBUG_ENTRY_BYTES)
        .ok_or(BinaryError::Overflow { field: FIELD })?;
    if length > most {
        return Err(BinaryError::TooMany {
            field: FIELD,
            limit: MAX_DEBUG_ENTRIES,
        });
    }
    let entries = layout.read(source, u64::from(address), length, FIELD)?;
    for entry in entries.as_chunks::<DEBUG_ENTRY_BYTES>().0 {
        if u32_at(entry, DEBUG_KIND_AT, FIELD)? != CODEVIEW {
            continue;
        }
        let record_bytes = to_usize(u64::from(u32_at(entry, DEBUG_LENGTH_AT, FIELD)?), RECORD)?;
        let offset = u64::from(u32_at(entry, DEBUG_OFFSET_AT, FIELD)?);
        let record = piece(source, offset, record_bytes, RECORD)?;
        let path = record
            .get(PDB_RECORD_HEADER_BYTES..)
            .filter(|_| record.starts_with(&PDB_RECORD_START))
            .ok_or(BinaryError::Malformed { field: RECORD })?;
        if path.iter().any(|byte| matches!(byte, b'\\' | b'/')) {
            return Ok(true);
        }
    }
    Ok(false)
}
