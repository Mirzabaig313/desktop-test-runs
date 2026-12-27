//! The PE reader: a Windows executable's processor, subsystem, imported and delay-imported DLLs,
//! the load flags of its load configuration, whether it carries a version resource and whether its
//! debug record names a folder, every address read through the section table.
//!
//! Only PE32+ files (64-bit, optional header magic `0x20B`) are read. The source of the layout is
//! Microsoft's "PE Format" page
//! (<https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>). The headers, the data
//! directories, the section table, the import and delay import descriptors, the debug directory's
//! entry, the resource directory and the place of `DependentLoadFlags` were compared with it.
//! One name differs: the page calls the load configuration's first four bytes `Characteristics`,
//! and this reader takes them as the structure's size, which `winnt.h` calls `Size`. The resource
//! types are those of Microsoft's "Resource Types" page, and `LOAD_LIBRARY_SEARCH_SYSTEM32` is
//! the value on its `LoadLibraryExW` page. The `RSDS` record is on none of these pages. The
//! readings are also checked against `llvm-readobj` of real PE32+ files on a Mac.
//!
//! The alignment rules are this reader's own bounds. The page gives `FileAlignment` 512 to 64 KiB,
//! `PointerToRawData` a multiple of it and `SectionAlignment` no smaller than it. It allows a
//! `SectionAlignment` under the page size, by other rules; this reader refuses one.

use super::{
    BinaryError, ByteSource, add, multiply, name_at, piece, to_u64, to_usize, u16_at, u32_at,
};

/// The most DLLs read from the import directory, and from the delay import directory; each
/// directory's all-zero end must come within them.
pub(crate) const MAX_IMPORTED_DLLS: usize = 256;

/// The most sections read: Windows' loader takes no more (Microsoft's "PE Format" page). A linker
/// writes about a dozen.
pub(crate) const MAX_SECTIONS: u16 = 96;

/// The most entries read from the root of the resource directory (one per resource type).
pub(crate) const MAX_RESOURCE_TYPES: usize = 1_024;

/// The most entries read from the debug directory; a linker writes about five.
pub(crate) const MAX_DEBUG_ENTRIES: usize = 64;

/// The subsystem of an exe that opens no console (`IMAGE_SUBSYSTEM_WINDOWS_GUI`).
pub(crate) const SUBSYSTEM_WINDOWS: u16 = 2;

/// The subsystem of an exe that runs in a console (`IMAGE_SUBSYSTEM_WINDOWS_CUI`).
#[cfg(test)]
pub(crate) const SUBSYSTEM_CONSOLE: u16 = 3;

/// `LOAD_LIBRARY_SEARCH_SYSTEM32`: the exe's imports load from System32 only.
pub(crate) const LOAD_LIBRARY_SEARCH_SYSTEM32: u16 = 0x0800;

/// The smallest `SectionAlignment` read: a page. A smaller one makes the loader map the file
/// as it lies, by other rules than the section table's.
pub(crate) const MIN_SECTION_ALIGNMENT_BYTES: u32 = 0x1000;

/// The unit of `PointerToRawData`, and the smallest `FileAlignment`.
pub(crate) const RAW_DATA_ALIGNMENT_BYTES: u32 = 0x200;

/// The largest `FileAlignment`.
pub(crate) const MAX_FILE_ALIGNMENT_BYTES: u32 = 0x1_0000;

const DOS_HEADER_BYTES: usize = 64;
/// Where the DOS header keeps `e_lfanew`, the PE signature's offset.
const PE_OFFSET_AT: usize = 0x3C;
/// The `PE\0\0` signature and the COFF file header.
const PE_HEADER_BYTES: usize = 24;
/// The optional header up to its data directories.
const OPTIONAL_FIXED_BYTES: usize = 112;
/// The optional header with its 16 data directories.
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

/// How one kind of import directory lays out its descriptors.
struct ImportKind {
    descriptor_bytes: usize,
    /// Where a descriptor keeps its DLL name's address.
    name_at: usize,
    field: &'static str,
    name_field: &'static str,
}

/// The import directory: `IMAGE_IMPORT_DESCRIPTOR`s of 20 bytes, the name's address at 12.
const IMPORTS: ImportKind = ImportKind {
    descriptor_bytes: 20,
    name_at: 12,
    field: "import directory",
    name_field: "imported DLL name",
};

/// The delay import directory: `IMAGE_DELAYLOAD_DESCRIPTOR`s of 32 bytes, the name's address at
/// 4. An old descriptor whose attributes say it holds addresses, not offsets from the image base,
/// names no address a section holds and is refused.
const DELAY_IMPORTS: ImportKind = ImportKind {
    descriptor_bytes: 32,
    name_at: 4,
    field: "delay import directory",
    name_field: "delay-imported DLL name",
};

/// The resource types of a version resource and of a manifest (`RT_VERSION`, `RT_MANIFEST`).
const MANIFEST_RESOURCE: u32 = 24;
const VERSION_RESOURCE: u32 = 16;

/// Where the 64-bit load configuration keeps `DependentLoadFlags`, a `u16`.
const LOAD_FLAGS_AT: usize = 0x4E;
/// The load configuration bytes read: up to the end of `DependentLoadFlags`.
const LOAD_CONFIG_READ_BYTES: usize = 0x50;

/// An entry of the debug directory, and where it keeps its kind, its data's length and the data's
/// place in the file.
const DEBUG_ENTRY_BYTES: usize = 28;
const DEBUG_KIND_AT: usize = 12;
const DEBUG_LENGTH_AT: usize = 16;
const DEBUG_OFFSET_AT: usize = 24;
/// `IMAGE_DEBUG_TYPE_CODEVIEW`: the record that names the PDB file.
const CODEVIEW: u32 = 2;
/// How such a record starts, and its bytes before the PDB's path: the start, an id and an age.
const PDB_RECORD_START: [u8; 4] = *b"RSDS";
const PDB_RECORD_HEADER_BYTES: usize = 24;

/// The processors a Windows build targets, by their COFF machine value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PeMachine {
    /// `IMAGE_FILE_MACHINE_AMD64`, `0x8664`.
    X86_64,
    /// `IMAGE_FILE_MACHINE_ARM64`, `0xAA64`.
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

/// What the build checks read from a Windows exe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PeImage {
    /// The optional header's subsystem: [`SUBSYSTEM_WINDOWS`], 3 for a console, or another.
    pub(crate) subsystem: u16,
    /// The import directory's DLL names, lower-cased, in its order.
    pub(crate) imports: Vec<String>,
    /// The delay import directory's DLL names, lower-cased, in its order.
    pub(crate) delay_imports: Vec<String>,
    /// The load configuration's `DependentLoadFlags`; none when the exe has no load
    /// configuration or one too short to hold the field.
    pub(crate) dependent_load_flags: Option<u16>,
    /// Whether the resource directory holds a version resource.
    pub(crate) has_version_resource: bool,
    /// Whether it holds a manifest.
    pub(crate) has_manifest: bool,
    /// Whether the debug record names its PDB file with a folder, which is one of the machine that
    /// built the exe, and not by its name alone.
    pub(crate) names_pdb_folder: bool,
}

/// One section's place in memory and in the file.
#[derive(Debug, Clone, Copy)]
struct Section {
    address: u32,
    memory_bytes: u32,
    file_bytes: u32,
    offset: u32,
}

/// The headers' parts the directories are read through.
struct Layout {
    subsystem: u16,
    directories: Vec<(u32, u32)>,
    sections: Vec<Section>,
}

impl Layout {
    /// The address of data directory `index`; none when the header has fewer directories or the
    /// directory's address is zero.
    fn directory(&self, index: u32) -> Option<u32> {
        let (address, _) = *self.directories.get(usize::try_from(index).ok()?)?;
        (address != 0).then_some(address)
    }

    /// The length in bytes that the header gives data directory `index`.
    fn directory_bytes(&self, index: u32) -> u32 {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.directories.get(index))
            .map_or(0, |(_, bytes)| *bytes)
    }

    /// The file offset of memory address `address`, and the bytes from it to the end of its
    /// section's data in the file. An address no section's file data holds is refused.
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

    /// The `length` bytes at memory address `address`, all inside one section's file data.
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

/// What the build checks read from the exe in `source`, built for `machine`.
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

/// The DOS header, the PE signature, the COFF header, the optional header and the section
/// table, with their checks.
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

/// The optional header's subsystem and data directories. The header must be PE32+, hold its
/// fixed part, align sections to at least [`MIN_SECTION_ALIGNMENT_BYTES`] and the file to a power
/// of two from [`RAW_DATA_ALIGNMENT_BYTES`] to [`MAX_FILE_ALIGNMENT_BYTES`], and hold every
/// directory its count names; a count under 16 leaves the rest absent, and directories past the
/// 16th are not read.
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

/// The section table's `count` entries at `offset`; each one's data must start at a multiple of
/// [`RAW_DATA_ALIGNMENT_BYTES`], the place the loader reads it from.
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

/// The DLL names of `kind`'s descriptors from `address` to the all-zero descriptor, which must
/// come within [`MAX_IMPORTED_DLLS`] descriptors. The directory's own size is not read: the walk
/// stops only at the all-zero descriptor, so it reads every name a loader that stops sooner
/// reads, and may read more, or refuses.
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

/// The load configuration's `DependentLoadFlags`, when the structure's own size covers it.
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

/// Whether the root of the resource directory at `address` holds an entry with the id
/// `RT_VERSION`, and one with `RT_MANIFEST`. Named entries come first and are skipped; the root holds at most
/// [`MAX_RESOURCE_TYPES`] entries.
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
        // An id entry's name is the id itself; a named entry's has its top bit set.
        match u32_at(entry, 0, FIELD)? {
            VERSION_RESOURCE => found.0 = true,
            MANIFEST_RESOURCE => found.1 = true,
            _ => {}
        }
    }
    Ok(found)
}

/// Whether a debug record of the directory at `address` names a PDB file with a folder: a `\` or a
/// `/` in its path.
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
