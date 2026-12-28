//! The ELF reader: the dynamic loader, the needed libraries, search paths, audit and filter
//! libraries.
//!
//! Reads the program headers and their segments, as the kernel and the dynamic loader do. Section
//! headers are ignored, since the loader ignores them too and a strip may remove them. Takes 64-bit
//! little-endian executables only.
//!
//! Layout: System V gABI, <https://gabi.xinuos.com/>. `DT_VERNEED`, `DT_VERNEEDNUM`, `DT_AUDIT`,
//! `DT_DEPAUDIT`, `DT_AUXILIARY` and `DT_FILTER` are GNU and Sun additions that are not in it.

use super::elf_versions::newest_glibc;
use super::{
    BinaryError, ByteSource, add, multiply, name_at, piece, printable_name, to_u64, to_usize,
    u16_at, u32_at, u64_at,
};

/// A linker writes about a dozen. The limit also refuses `PN_XNUM` (`0xFFFF`), a count that is kept
/// elsewhere.
pub(crate) const MAX_PROGRAM_HEADERS: u16 = 256;

/// With the `DT_NULL` at the end. A linker writes a few dozen.
pub(crate) const MAX_DYNAMIC_ENTRIES: usize = 4_096;

/// With the zero byte at the end.
pub(crate) const MAX_INTERPRETER_BYTES: usize = 4_096;

const HEADER_BYTES: usize = 64;
const PROGRAM_HEADER_BYTES: usize = 56;
/// A tag and a value.
const DYNAMIC_ENTRY_BYTES: usize = 16;

const MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
const CLASS_64: u8 = 2;
const DATA_LITTLE_ENDIAN: u8 = 1;
const VERSION_CURRENT: u8 = 1;
const TYPE_EXECUTABLE: u16 = 2;
const TYPE_SHARED: u16 = 3;

const SEGMENT_LOAD: u32 = 1;
const SEGMENT_DYNAMIC: u32 = 2;
const SEGMENT_INTERPRETER: u32 = 3;

const TAG_NULL: u64 = 0;
const TAG_NEEDED: u64 = 1;
const TAG_STRING_TABLE: u64 = 5;
const TAG_STRING_TABLE_BYTES: u64 = 10;
const TAG_RPATH: u64 = 15;
const TAG_RUNPATH: u64 = 29;
/// `DT_VERNEED` and `DT_VERNEEDNUM`: the symbol versions the binary needs.
const TAG_VERSIONS: u64 = 0x6FFF_FFFE;
const TAG_VERSION_FILES: u64 = 0x6FFF_FFFF;
/// `DT_DEPAUDIT` and `DT_AUDIT`: libraries the loader loads before any other.
const TAG_DEPENDENCY_AUDIT: u64 = 0x6FFF_FEFB;
const TAG_AUDIT: u64 = 0x6FFF_FEFC;
/// `DT_AUXILIARY` and `DT_FILTER`: libraries whose symbols replace this one's.
const TAG_AUXILIARY: u64 = 0x7FFF_FFFD;
const TAG_FILTER: u64 = 0x7FFF_FFFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ElfMachine {
    /// `EM_X86_64`.
    X86_64,
    /// `EM_AARCH64`.
    Aarch64,
}

impl ElfMachine {
    const fn code(self) -> u16 {
        match self {
            Self::X86_64 => 62,
            Self::Aarch64 => 183,
        }
    }

    /// The largest page size of the processor's Linux kernels. AArch64 kernels use 4, 16 or 64 KiB.
    const fn page_bytes(self) -> u64 {
        match self {
            Self::X86_64 => 0x1000,
            Self::Aarch64 => 0x1_0000,
        }
    }
}

/// What a binary asks of the dynamic loader. A static binary asks for nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ElfLinks {
    /// The dynamic loader, from `PT_INTERP`.
    pub(crate) interpreter: Option<String>,
    /// The `DT_NEEDED` names, in the file's order.
    pub(crate) needed: Vec<String>,
    /// `DT_RPATH`.
    pub(crate) has_rpath: bool,
    /// `DT_RUNPATH`.
    pub(crate) has_runpath: bool,
    /// `DT_AUDIT` or `DT_DEPAUDIT`.
    pub(crate) has_audit: bool,
    /// `DT_FILTER` or `DT_AUXILIARY`.
    pub(crate) has_filter: bool,
    /// The oldest glibc the binary starts on, as `(major, minor)`. `None` when it names no version.
    pub(crate) glibc: Option<(u32, u32)>,
}

/// Where a segment is in the file and in memory.
#[derive(Debug, Clone, Copy)]
pub(super) struct Segment {
    offset: u64,
    address: u64,
    file_bytes: u64,
    memory_bytes: u64,
}

/// The segments that are read.
#[derive(Debug, Default)]
struct Segments {
    loads: Vec<Segment>,
    dynamic: Option<Segment>,
    interpreter: Option<Segment>,
}

/// The entries of the dynamic segment that are used.
#[derive(Debug, Default)]
pub(super) struct Dynamic {
    /// `DT_VERNEED`, the address of the version table.
    pub(super) versions: Option<u64>,
    pub(super) version_files: Option<u64>,
    needed: Vec<u64>,
    pub(super) string_table: Option<u64>,
    pub(super) string_table_bytes: Option<u64>,
    has_rpath: bool,
    has_runpath: bool,
    has_audit: bool,
    has_filter: bool,
}

/// Reads a binary that was built for `machine`.
pub(crate) fn read<S: ByteSource + ?Sized>(
    source: &S,
    machine: ElfMachine,
) -> Result<ElfLinks, BinaryError> {
    let (table_offset, count) = read_header(source, machine)?;
    let segments = read_segments(source, table_offset, count)?;
    check_loads(&segments.loads, machine.page_bytes())?;
    let interpreter = match segments.interpreter {
        Some(segment) => Some(read_interpreter(source, segment)?),
        None => None,
    };
    let Some(dynamic) = segments.dynamic else {
        return Ok(ElfLinks {
            interpreter,
            ..ElfLinks::default()
        });
    };
    let entries = read_dynamic(source, &segments.loads, dynamic)?;
    let needed = read_needed(source, &segments.loads, &entries)?;
    let glibc = newest_glibc(source, &segments.loads, &entries)?;
    Ok(ElfLinks {
        glibc,
        interpreter,
        needed,
        has_rpath: entries.has_rpath,
        has_runpath: entries.has_runpath,
        has_audit: entries.has_audit,
        has_filter: entries.has_filter,
    })
}

/// Checks the ELF header. Returns the offset and the length of the program header table.
fn read_header<S: ByteSource + ?Sized>(
    source: &S,
    machine: ElfMachine,
) -> Result<(u64, u16), BinaryError> {
    const FIELD: &str = "ELF header";
    let header = piece(source, 0, HEADER_BYTES, FIELD)?;
    if header.get(..4) != Some(MAGIC.as_slice()) {
        return Err(BinaryError::NotElf);
    }
    let identity = |at: usize, field: &'static str, wanted: u8| match header.get(at) {
        Some(value) if *value == wanted => Ok(()),
        _ => Err(BinaryError::Unsupported { field }),
    };
    identity(4, "ELF class", CLASS_64)?;
    identity(5, "ELF byte order", DATA_LITTLE_ENDIAN)?;
    identity(6, "ELF version", VERSION_CURRENT)?;
    if !matches!(u16_at(&header, 16, FIELD)?, TYPE_EXECUTABLE | TYPE_SHARED) {
        return Err(BinaryError::Unsupported {
            field: "ELF file type",
        });
    }
    if u16_at(&header, 18, FIELD)? != machine.code() {
        return Err(BinaryError::WrongMachine);
    }
    if usize::from(u16_at(&header, 52, FIELD)?) != HEADER_BYTES {
        return Err(BinaryError::Malformed {
            field: "ELF header size",
        });
    }
    if usize::from(u16_at(&header, 54, FIELD)?) != PROGRAM_HEADER_BYTES {
        return Err(BinaryError::Malformed {
            field: "program header size",
        });
    }
    let count = u16_at(&header, 56, FIELD)?;
    if count > MAX_PROGRAM_HEADERS {
        return Err(BinaryError::TooMany {
            field: "program header table",
            limit: usize::from(MAX_PROGRAM_HEADERS),
        });
    }
    Ok((u64_at(&header, 32, FIELD)?, count))
}

/// A second `PT_DYNAMIC` or `PT_INTERP` is refused, since the loader would read only one of them.
fn read_segments<S: ByteSource + ?Sized>(
    source: &S,
    offset: u64,
    count: u16,
) -> Result<Segments, BinaryError> {
    const FIELD: &str = "program header table";
    let length = to_usize(
        multiply(
            u64::from(count),
            to_u64(PROGRAM_HEADER_BYTES, FIELD)?,
            FIELD,
        )?,
        FIELD,
    )?;
    let table = piece(source, offset, length, FIELD)?;
    let mut segments = Segments::default();
    for header in table.as_chunks::<PROGRAM_HEADER_BYTES>().0 {
        let segment = Segment {
            offset: u64_at(header, 8, FIELD)?,
            address: u64_at(header, 16, FIELD)?,
            file_bytes: u64_at(header, 32, FIELD)?,
            memory_bytes: u64_at(header, 40, FIELD)?,
        };
        match u32_at(header, 0, FIELD)? {
            SEGMENT_LOAD => segments.loads.push(segment),
            SEGMENT_DYNAMIC => {
                set_segment(&mut segments.dynamic, segment, "dynamic segment count")?
            }
            SEGMENT_INTERPRETER => {
                set_segment(
                    &mut segments.interpreter,
                    segment,
                    "interpreter segment count",
                )?;
            }
            _ => {}
        }
    }
    Ok(segments)
}

/// Refuses a second segment of the same kind.
fn set_segment(
    slot: &mut Option<Segment>,
    segment: Segment,
    field: &'static str,
) -> Result<(), BinaryError> {
    if slot.replace(segment).is_some() {
        return Err(BinaryError::Malformed { field });
    }
    Ok(())
}

/// Checks that the `PT_LOAD` segments are in address order, and that two on the same page map the
/// same file bytes there.
///
/// The loader maps a later segment over the last page of an earlier one. Without this check, the
/// bytes [`file_offset`] finds could differ from those in memory.
fn check_loads(loads: &[Segment], page_bytes: u64) -> Result<(), BinaryError> {
    let pages = loads
        .iter()
        .map(|load| LoadPages::of(load, page_bytes))
        .collect::<Result<Vec<_>, _>>()?;
    for (index, earlier) in pages.iter().enumerate() {
        for later in pages.iter().skip(index.saturating_add(1)) {
            if later.address < earlier.address {
                return Err(BinaryError::Malformed {
                    field: "load segment order",
                });
            }
            let shared = later.first < earlier.end && earlier.first < later.end;
            if shared && later.shift != earlier.shift {
                return Err(BinaryError::Malformed {
                    field: "load segment",
                });
            }
        }
    }
    Ok(())
}

/// The pages a `PT_LOAD` segment covers.
struct LoadPages {
    address: u64,
    /// The index of the first page.
    first: u64,
    /// The index after the last page.
    end: u64,
    /// Offset minus address, wrapped. Equal for segments that map the same file bytes to the same
    /// addresses.
    shift: u64,
}

impl LoadPages {
    fn of(load: &Segment, page_bytes: u64) -> Result<Self, BinaryError> {
        const FIELD: &str = "load segment";
        let overflow = BinaryError::Overflow { field: FIELD };
        let end = add(load.address, load.memory_bytes.max(load.file_bytes), FIELD)?;
        Ok(Self {
            address: load.address,
            first: load.address.checked_div(page_bytes).ok_or(overflow)?,
            end: end
                .checked_add(page_bytes.saturating_sub(1))
                .and_then(|rounded| rounded.checked_div(page_bytes))
                .ok_or(overflow)?,
            shift: load.offset.wrapping_sub(load.address),
        })
    }
}

/// Reads the path in `PT_INTERP`, which ends in one zero byte.
fn read_interpreter<S: ByteSource + ?Sized>(
    source: &S,
    segment: Segment,
) -> Result<String, BinaryError> {
    const FIELD: &str = "interpreter";
    if segment.file_bytes > to_u64(MAX_INTERPRETER_BYTES, FIELD)? {
        return Err(BinaryError::TooLarge { field: FIELD });
    }
    let bytes = piece(
        source,
        segment.offset,
        to_usize(segment.file_bytes, FIELD)?,
        FIELD,
    )?;
    let Some((0, path)) = bytes.split_last() else {
        return Err(BinaryError::Malformed { field: FIELD });
    };
    printable_name(path, FIELD)
}

/// The file offset of `length` bytes at memory `address`. One `PT_LOAD` segment must hold them all.
pub(super) fn file_offset(
    loads: &[Segment],
    address: u64,
    length: u64,
    field: &'static str,
) -> Result<u64, BinaryError> {
    let end = add(address, length, field)?;
    for load in loads {
        let load_end = add(load.address, load.file_bytes, field)?;
        if load.address <= address && end <= load_end {
            let into = address
                .checked_sub(load.address)
                .ok_or(BinaryError::Overflow { field })?;
            return add(load.offset, into, field);
        }
    }
    Err(BinaryError::Malformed { field })
}

/// Reads the entries up to `DT_NULL`. The segment must be mapped where its header says, so that the
/// loader reads the same entries.
fn read_dynamic<S: ByteSource + ?Sized>(
    source: &S,
    loads: &[Segment],
    segment: Segment,
) -> Result<Dynamic, BinaryError> {
    const FIELD: &str = "dynamic segment";
    let entry_bytes = to_u64(DYNAMIC_ENTRY_BYTES, FIELD)?;
    if segment.file_bytes.checked_rem(entry_bytes) != Some(0) {
        return Err(BinaryError::Malformed {
            field: "dynamic segment size",
        });
    }
    if segment.file_bytes > multiply(to_u64(MAX_DYNAMIC_ENTRIES, FIELD)?, entry_bytes, FIELD)? {
        return Err(BinaryError::TooMany {
            field: FIELD,
            limit: MAX_DYNAMIC_ENTRIES,
        });
    }
    let mapped = file_offset(
        loads,
        segment.address,
        segment.file_bytes,
        "dynamic segment address",
    )?;
    if mapped != segment.offset {
        return Err(BinaryError::Malformed {
            field: "dynamic segment address",
        });
    }
    let bytes = piece(
        source,
        segment.offset,
        to_usize(segment.file_bytes, FIELD)?,
        FIELD,
    )?;
    let mut dynamic = Dynamic::default();
    for entry in bytes.as_chunks::<DYNAMIC_ENTRY_BYTES>().0 {
        let value = u64_at(entry, 8, FIELD)?;
        match u64_at(entry, 0, FIELD)? {
            TAG_NULL => return Ok(dynamic),
            TAG_NEEDED => dynamic.needed.push(value),
            TAG_STRING_TABLE => set_once(&mut dynamic.string_table, value, "string table")?,
            TAG_STRING_TABLE_BYTES => {
                set_once(&mut dynamic.string_table_bytes, value, "string table size")?;
            }
            TAG_VERSIONS => set_once(&mut dynamic.versions, value, "version table")?,
            TAG_VERSION_FILES => {
                set_once(&mut dynamic.version_files, value, "version table length")?;
            }
            TAG_RPATH => dynamic.has_rpath = true,
            TAG_RUNPATH => dynamic.has_runpath = true,
            TAG_AUDIT | TAG_DEPENDENCY_AUDIT => dynamic.has_audit = true,
            TAG_FILTER | TAG_AUXILIARY => dynamic.has_filter = true,
            _ => {}
        }
    }
    Err(BinaryError::Malformed {
        field: "dynamic segment end",
    })
}

/// Refuses a second entry of the same tag.
fn set_once(slot: &mut Option<u64>, value: u64, field: &'static str) -> Result<(), BinaryError> {
    if slot.replace(value).is_some() {
        return Err(BinaryError::Malformed { field });
    }
    Ok(())
}

/// The `DT_NEEDED` names from the string table.
fn read_needed<S: ByteSource + ?Sized>(
    source: &S,
    loads: &[Segment],
    dynamic: &Dynamic,
) -> Result<Vec<String>, BinaryError> {
    const FIELD: &str = "needed library name";
    if dynamic.needed.is_empty() {
        return Ok(Vec::new());
    }
    let table = string_table(source, loads, dynamic)?;
    dynamic
        .needed
        .iter()
        .map(|offset| table.name(source, *offset, FIELD))
        .collect()
}

/// Where the string table is in the file.
pub(super) struct StringTable {
    offset: u64,
    bytes: u64,
}

impl StringTable {
    /// The name at `offset` in the table. It must end inside the table.
    pub(super) fn name<S: ByteSource + ?Sized>(
        &self,
        source: &S,
        offset: u64,
        field: &'static str,
    ) -> Result<String, BinaryError> {
        let available = self
            .bytes
            .checked_sub(offset)
            .filter(|rest| *rest > 0)
            .ok_or(BinaryError::Malformed { field })?;
        name_at(source, add(self.offset, offset, field)?, available, field)
    }
}

/// The table `DT_STRTAB` and `DT_STRSZ` name.
pub(super) fn string_table<S: ByteSource + ?Sized>(
    source: &S,
    loads: &[Segment],
    dynamic: &Dynamic,
) -> Result<StringTable, BinaryError> {
    let (Some(address), Some(bytes)) = (dynamic.string_table, dynamic.string_table_bytes) else {
        return Err(BinaryError::Malformed {
            field: "string table",
        });
    };
    let offset = file_offset(loads, address, bytes, "string table address")?;
    if add(offset, bytes, "string table")? > source.size() {
        return Err(BinaryError::PastEnd {
            field: "string table",
        });
    }
    Ok(StringTable { offset, bytes })
}
