//! The ELF reader: the dynamic loader a Linux binary names, the libraries it needs, and whether it
//! names a folder to search for them or an audit or filter library, read as the kernel and the
//! dynamic loader read them, from the program headers, the `PT_INTERP` segment and the
//! `PT_DYNAMIC` segment, never from the section headers (which the loader ignores and a strip may
//! remove).
//!
//! Only 64-bit little-endian files are read, of type `ET_EXEC` or `ET_DYN` (a position-independent
//! executable). The source of the layout is the System V gABI (<https://gabi.xinuos.com/>: the
//! ELF header, the program header, the dynamic section and the machine values). The values of
//! `DT_VERNEED`, `DT_VERNEEDNUM`, `DT_AUDIT`, `DT_DEPAUDIT`, `DT_AUXILIARY` and `DT_FILTER` are
//! GNU and Sun additions that the gABI does not list, and they were not compared with a
//! specification. The readings are also checked against `llvm-readelf -h -l -d` of real ELF files
//! on a Mac.

use super::elf_versions::newest_glibc;
use super::{
    BinaryError, ByteSource, add, multiply, name_at, piece, printable_name, to_u64, to_usize,
    u16_at, u32_at, u64_at,
};

/// The most program headers read. A linker writes about a dozen; `0xFFFF` (`PN_XNUM`, a count
/// kept elsewhere) is refused with any count over this.
pub(crate) const MAX_PROGRAM_HEADERS: u16 = 256;

/// The most entries of the dynamic segment read, its ending `DT_NULL` included. A linker writes
/// a few dozen.
pub(crate) const MAX_DYNAMIC_ENTRIES: usize = 4_096;

/// The most bytes of the `PT_INTERP` segment read, its ending zero byte included: the loader's
/// path. A linker writes about 30.
pub(crate) const MAX_INTERPRETER_BYTES: usize = 4_096;

/// The ELF header's length in a 64-bit file.
const HEADER_BYTES: usize = 64;
/// One program header's length in a 64-bit file.
const PROGRAM_HEADER_BYTES: usize = 56;
/// One dynamic entry's length in a 64-bit file: its tag and its value.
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
/// `DT_VERNEED` and `DT_VERNEEDNUM`: the versions of the libraries' symbols the binary was linked with.
const TAG_VERSIONS: u64 = 0x6FFF_FFFE;
const TAG_VERSION_FILES: u64 = 0x6FFF_FFFF;
/// `DT_DEPAUDIT` and `DT_AUDIT`: audit libraries the loader loads before every other one.
const TAG_DEPENDENCY_AUDIT: u64 = 0x6FFF_FEFB;
const TAG_AUDIT: u64 = 0x6FFF_FEFC;
/// `DT_AUXILIARY` and `DT_FILTER`: libraries whose symbols stand in for this one's.
const TAG_AUXILIARY: u64 = 0x7FFF_FFFD;
const TAG_FILTER: u64 = 0x7FFF_FFFF;

/// The processors a Linux build targets, by their `e_machine` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ElfMachine {
    /// `EM_X86_64`, 62.
    X86_64,
    /// `EM_AARCH64`, 183.
    Aarch64,
}

impl ElfMachine {
    const fn code(self) -> u16 {
        match self {
            Self::X86_64 => 62,
            Self::Aarch64 => 183,
        }
    }

    /// The largest page the processor's Linux kernels map with: 4 KiB on x86-64, 64 KiB on
    /// AArch64 (whose kernels run with 4, 16 or 64 KiB pages).
    const fn page_bytes(self) -> u64 {
        match self {
            Self::X86_64 => 0x1000,
            Self::Aarch64 => 0x1_0000,
        }
    }
}

/// What a Linux binary asks of the dynamic loader. A binary with no `PT_DYNAMIC` segment (a
/// static one) needs nothing and names no folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ElfLinks {
    /// The `PT_INTERP` path, the dynamic loader the kernel starts; none in a binary without one.
    pub(crate) interpreter: Option<String>,
    /// Every `DT_NEEDED` name, in the order of the dynamic segment.
    pub(crate) needed: Vec<String>,
    /// Whether a `DT_RPATH` entry is present.
    pub(crate) has_rpath: bool,
    /// Whether a `DT_RUNPATH` entry is present.
    pub(crate) has_runpath: bool,
    /// Whether a `DT_AUDIT` or `DT_DEPAUDIT` entry is present.
    pub(crate) has_audit: bool,
    /// Whether a `DT_FILTER` or `DT_AUXILIARY` entry is present.
    pub(crate) has_filter: bool,
    /// The newest version of glibc a symbol the binary uses came with, as `(major, minor)`: the
    /// binary starts on no older one. None when it names no version.
    pub(crate) glibc: Option<(u32, u32)>,
}

/// One segment's place in the file and in memory.
#[derive(Debug, Clone, Copy)]
pub(super) struct Segment {
    offset: u64,
    address: u64,
    file_bytes: u64,
    memory_bytes: u64,
}

/// The segments the reader uses.
#[derive(Debug, Default)]
struct Segments {
    loads: Vec<Segment>,
    dynamic: Option<Segment>,
    interpreter: Option<Segment>,
}

/// The entries of the dynamic segment the checks need, before their names are read.
#[derive(Debug, Default)]
pub(super) struct Dynamic {
    /// `DT_VERNEED` and `DT_VERNEEDNUM`: where the table of needed versions is, and its length.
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

/// What the binary in `source`, built for `machine`, asks of the dynamic loader.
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

/// The ELF header's checks; answers the program header table's offset and count.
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

/// The `PT_LOAD` segments, and the one `PT_DYNAMIC` and one `PT_INTERP` segment if there are; a
/// second of either is refused, since the loader would read only one of them.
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

/// Sets `slot` to `segment`, refusing a second segment of the same kind.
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

/// The `PT_LOAD` segments come in address order, and two that share a page of `page_bytes` map
/// the same file bytes there (their offset minus address is equal). The loader maps a later
/// segment over an earlier one's last page, so without this the bytes `file_offset` finds for an
/// address could differ from the bytes the process holds there.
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

/// The pages a `PT_LOAD` segment covers in memory, and what it maps there.
struct LoadPages {
    address: u64,
    /// The first page's index.
    first: u64,
    /// The index after the last page.
    end: u64,
    /// The offset minus the address, wrapped: equal for two segments that map the same file
    /// bytes at the same addresses.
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

/// The `PT_INTERP` path: at most [`MAX_INTERPRETER_BYTES`], read from the segment's file bytes as
/// the kernel reads it, printable ASCII ending in one zero byte.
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

/// The file offset of the `length` bytes at memory `address`: the `PT_LOAD` segment whose file
/// bytes hold all of them, as the loader maps them. An address no segment holds is refused.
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

/// The dynamic segment's entries up to `DT_NULL`. The segment must be whole entries, at most
/// [`MAX_DYNAMIC_ENTRIES`] of them, and mapped where its header says, so the entries read here
/// are the ones the loader reads in memory.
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

/// Sets `slot` to `value`, refusing a second entry of the same tag.
fn set_once(slot: &mut Option<u64>, value: u64, field: &'static str) -> Result<(), BinaryError> {
    if slot.replace(value).is_some() {
        return Err(BinaryError::Malformed { field });
    }
    Ok(())
}

/// The `DT_NEEDED` names, each inside the string table that `DT_STRTAB` and `DT_STRSZ` give.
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

/// The string table's place in the file.
pub(super) struct StringTable {
    offset: u64,
    bytes: u64,
}

impl StringTable {
    /// The name that starts `offset` bytes into the table and ends inside it.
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

/// The table `DT_STRTAB` and `DT_STRSZ` give, inside the file.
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
