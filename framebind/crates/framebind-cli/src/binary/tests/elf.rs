//! The ELF reader on files built here: a header, a `PT_LOAD` segment over the whole file, a
//! `PT_DYNAMIC` segment, a third program header (`PT_INTERP` or unused), a string table, the
//! dynamic entries and the interpreter's path; each refusal by one changed field.

use super::super::elf::{
    ElfLinks, ElfMachine, MAX_DYNAMIC_ENTRIES, MAX_INTERPRETER_BYTES, MAX_PROGRAM_HEADERS, read,
};
use super::super::{BinaryError, MAX_PIECE_BYTES};
use super::{Recording, field_of, overwrite_every_run, put_u16, put_u32, put_u64};

const X86_64: u16 = 62;
const AARCH64: u16 = 183;
const NEEDED: u64 = 1;
const STRING_TABLE: u64 = 5;
const STRING_TABLE_BYTES: u64 = 10;
const RPATH: u64 = 15;
const RUNPATH: u64 = 29;
const AUDIT: u64 = 0x6FFF_FEFC;
const DEPENDENCY_AUDIT: u64 = 0x6FFF_FEFB;
const FILTER: u64 = 0x7FFF_FFFF;
const AUXILIARY: u64 = 0x7FFF_FFFD;
const VERSIONS: u64 = 0x6FFF_FFFE;
const VERSION_FILES: u64 = 0x6FFF_FFFF;
const LOAD: u32 = 1;
const INTERPRETER: u32 = 3;
const LOADER: &str = "/lib64/ld-linux-x86-64.so.2";
/// The memory address the fixture's one `PT_LOAD` segment starts at.
const BASE: u64 = 0x40_0000;
const PROGRAM_HEADERS_AT: usize = 64;
/// The second program header, the `PT_DYNAMIC` one.
const DYNAMIC_HEADER_AT: usize = PROGRAM_HEADERS_AT + 56;
/// The third program header: `PT_INTERP`, or type 0 (unused) when the file names no loader.
const THIRD_HEADER_AT: usize = PROGRAM_HEADERS_AT + 2 * 56;
const TABLE_AT: usize = PROGRAM_HEADERS_AT + 3 * 56;

/// A built file and where its parts start.
struct Fixture {
    bytes: Vec<u8>,
    dynamic_at: usize,
    interpreter_at: usize,
}

/// An `ET_DYN` file for `machine` that needs `needed`, with an entry of each tag in `extra`
/// (its value the first name's offset), and the string table, the dynamic entries and their
/// `DT_NULL` in that order.
fn build(machine: u16, needed: &[&str], extra: &[u64]) -> Fixture {
    build_with(machine, needed, extra, None)
}

/// A program for x86-64 that needs `needed` and starts with `interpreter`, with an entry of each tag
/// in `extra`, for the tests of the Linux build.
pub(crate) fn linux_program(needed: &[&str], extra: &[u64], interpreter: Option<&str>) -> Vec<u8> {
    build_with(X86_64, needed, extra, interpreter).bytes
}

/// [`linux_program`] linked with the symbol versions `versions` of its first library.
pub(crate) fn versioned_program(
    needed: &[&str],
    versions: &[&str],
    interpreter: Option<&str>,
) -> Vec<u8> {
    versioned(needed, versions, interpreter).0
}

/// A program with a version table, and where the table starts: one library's record, then one record
/// for each version.
fn versioned(needed: &[&str], versions: &[&str], interpreter: Option<&str>) -> (Vec<u8>, usize) {
    // The names join the string table as needed libraries do, and their entries are then made ones
    // the reader passes over.
    let names = [needed, versions].concat();
    let fixture = build_with(X86_64, &names, &[VERSIONS, VERSION_FILES], interpreter);
    let mut bytes = fixture.bytes;
    let table_at = bytes.len().next_multiple_of(8);
    let mut offsets = Vec::new();
    let name = |bytes: &[u8], index: usize| {
        let at = fixture.dynamic_at + index * 16 + 8;
        u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    };
    for index in needed.len()..names.len() {
        offsets.push(name(&bytes, index));
        put_u64(&mut bytes, fixture.dynamic_at + index * 16, 0x6FFF_FFFB);
    }
    let library = name(&bytes, 0);
    let first_extra = fixture.dynamic_at + (names.len() + 2) * 16 + 8;
    put_u64(&mut bytes, first_extra, BASE + table_at as u64);
    bytes.resize(table_at + (versions.len() + 1) * 16, 0);
    put_u16(&mut bytes, table_at, 1);
    put_u16(&mut bytes, table_at + 2, versions.len() as u16);
    put_u32(&mut bytes, table_at + 4, library);
    put_u32(&mut bytes, table_at + 8, 16);
    for (index, offset) in offsets.iter().enumerate() {
        let at = table_at + (index + 1) * 16;
        put_u32(&mut bytes, at + 8, *offset);
        let is_last = index + 1 == offsets.len();
        put_u32(&mut bytes, at + 12, if is_last { 0 } else { 16 });
    }
    let total = bytes.len() as u64;
    put_u64(&mut bytes, PROGRAM_HEADERS_AT + 32, total);
    put_u64(&mut bytes, PROGRAM_HEADERS_AT + 40, total);
    (bytes, table_at)
}

/// [`build`], with `interpreter` as the `PT_INTERP` path after the dynamic entries.
fn build_with(machine: u16, needed: &[&str], extra: &[u64], interpreter: Option<&str>) -> Fixture {
    let mut table = vec![0_u8];
    let mut offsets = Vec::new();
    for name in needed {
        offsets.push(table.len() as u64);
        table.extend_from_slice(name.as_bytes());
        table.push(0);
    }
    let mut entries: Vec<(u64, u64)> = offsets.iter().map(|at| (NEEDED, *at)).collect();
    entries.push((STRING_TABLE, BASE + TABLE_AT as u64));
    entries.push((STRING_TABLE_BYTES, table.len() as u64));
    entries.extend(extra.iter().map(|tag| (*tag, 1)));
    entries.push((0, 0));
    let dynamic_at = (TABLE_AT + table.len()).next_multiple_of(8);
    let interpreter_at = dynamic_at + entries.len() * 16;
    let path = interpreter
        .map(|path| format!("{path}\0"))
        .unwrap_or_default();
    let total = interpreter_at + path.len();
    let mut bytes = vec![0_u8; total];
    bytes[..4].copy_from_slice(b"\x7FELF");
    bytes[4..7].copy_from_slice(&[2, 1, 1]);
    put_u16(&mut bytes, 16, 3);
    put_u16(&mut bytes, 18, machine);
    put_u32(&mut bytes, 20, 1);
    put_u64(&mut bytes, 32, PROGRAM_HEADERS_AT as u64);
    put_u16(&mut bytes, 52, 64);
    put_u16(&mut bytes, 54, 56);
    put_u16(&mut bytes, 56, 3);
    program_header(&mut bytes, PROGRAM_HEADERS_AT, LOAD, 0, total as u64);
    program_header(
        &mut bytes,
        DYNAMIC_HEADER_AT,
        2,
        dynamic_at as u64,
        (entries.len() * 16) as u64,
    );
    if interpreter.is_some() {
        program_header(
            &mut bytes,
            THIRD_HEADER_AT,
            INTERPRETER,
            interpreter_at as u64,
            path.len() as u64,
        );
        bytes[interpreter_at..].copy_from_slice(path.as_bytes());
    }
    bytes[TABLE_AT..TABLE_AT + table.len()].copy_from_slice(&table);
    for (index, (tag, value)) in entries.iter().enumerate() {
        put_u64(&mut bytes, dynamic_at + index * 16, *tag);
        put_u64(&mut bytes, dynamic_at + index * 16 + 8, *value);
    }
    Fixture {
        bytes,
        dynamic_at,
        interpreter_at,
    }
}

/// A program header of `kind` at `at`, its file offset `offset` mapped at `BASE + offset`.
fn program_header(bytes: &mut [u8], at: usize, kind: u32, offset: u64, length: u64) {
    put_u32(bytes, at, kind);
    put_u64(bytes, at + 8, offset);
    put_u64(bytes, at + 16, BASE + offset);
    put_u64(bytes, at + 24, BASE + offset);
    put_u64(bytes, at + 32, length);
    put_u64(bytes, at + 40, length);
}

/// The template app's needs on x86-64.
fn usual() -> Fixture {
    build(
        X86_64,
        &[
            "libgcc_s.so.1",
            "libm.so.6",
            "libc.so.6",
            "ld-linux-x86-64.so.2",
        ],
        &[],
    )
}

/// The template app's needs on x86-64, with the loader's path.
fn with_loader() -> Fixture {
    build_with(X86_64, &["libc.so.6"], &[], Some(LOADER))
}

/// Makes the third program header a `PT_LOAD` of `length` bytes from file offset `offset`,
/// mapped at `address`.
fn third_load(bytes: &mut [u8], offset: u64, address: u64, length: u64) {
    program_header(bytes, THIRD_HEADER_AT, LOAD, offset, length);
    put_u64(bytes, THIRD_HEADER_AT + 16, address);
}

fn read_x86(bytes: &[u8]) -> Result<ElfLinks, BinaryError> {
    read(bytes, ElfMachine::X86_64)
}

fn refused_field(bytes: &[u8]) -> &'static str {
    field_of(read_x86(bytes).expect_err("refused"))
}

#[test]
fn a_needed_list_reads_in_order() {
    let links = read_x86(&usual().bytes).expect("read");
    assert_eq!(
        links.needed,
        [
            "libgcc_s.so.1",
            "libm.so.6",
            "libc.so.6",
            "ld-linux-x86-64.so.2"
        ]
    );
    assert!(!links.has_rpath && !links.has_runpath);
}

#[test]
fn an_aarch64_file_reads_for_aarch64() {
    let fixture = build(AARCH64, &["libc.so.6"], &[]);
    let links = read(fixture.bytes.as_slice(), ElfMachine::Aarch64).expect("read");
    assert_eq!(links.needed, ["libc.so.6"]);
}

#[test]
fn a_runpath_entry_is_found() {
    let links = read_x86(&build(X86_64, &["libc.so.6"], &[RUNPATH]).bytes).expect("read");
    assert!(links.has_runpath && !links.has_rpath);
}

#[test]
fn an_rpath_entry_is_found() {
    let links = read_x86(&build(X86_64, &["libc.so.6"], &[RPATH]).bytes).expect("read");
    assert!(links.has_rpath && !links.has_runpath);
}

#[test]
fn a_static_binary_needs_nothing() {
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, DYNAMIC_HEADER_AT, 4);
    assert_eq!(read_x86(&bytes), Ok(ElfLinks::default()));
}

#[test]
fn a_truncated_dynamic_segment_is_refused() {
    let fixture = usual();
    let cut = &fixture.bytes[..fixture.bytes.len() - 8];
    // The `PT_LOAD` segment still claims the whole file, so the map check passes and the read
    // of the segment's bytes is what fails.
    assert_eq!(
        read_x86(cut),
        Err(BinaryError::PastEnd {
            field: "dynamic segment"
        })
    );
}

#[test]
fn an_offset_past_the_end_is_refused() {
    let mut bytes = usual().bytes;
    let length = bytes.len() as u64;
    put_u64(&mut bytes, 32, length);
    assert_eq!(refused_field(&bytes), "program header table");
}

#[test]
fn an_overflowing_offset_is_refused() {
    let mut bytes = usual().bytes;
    put_u64(&mut bytes, 32, u64::MAX - 8);
    assert_eq!(
        read_x86(&bytes),
        Err(BinaryError::Overflow {
            field: "program header table"
        })
    );
}

#[test]
fn a_wrong_machine_is_refused() {
    let fixture = usual();
    assert_eq!(
        read(fixture.bytes.as_slice(), ElfMachine::Aarch64),
        Err(BinaryError::WrongMachine)
    );
}

#[test]
fn a_wrong_magic_is_refused() {
    let mut bytes = usual().bytes;
    bytes[1] = b'X';
    assert_eq!(read_x86(&bytes), Err(BinaryError::NotElf));
    assert_eq!(
        read_x86(b"MZ".as_slice()),
        Err(BinaryError::PastEnd {
            field: "ELF header"
        })
    );
}

#[test]
fn other_elf_kinds_are_refused() {
    for (at, value, field) in [
        (4, 1, "ELF class"),
        (5, 2, "ELF byte order"),
        (6, 0, "ELF version"),
    ] {
        let mut bytes = usual().bytes;
        bytes[at] = value;
        assert_eq!(read_x86(&bytes), Err(BinaryError::Unsupported { field }));
    }
}

#[test]
fn an_object_file_is_refused() {
    let mut bytes = usual().bytes;
    put_u16(&mut bytes, 16, 1);
    assert_eq!(refused_field(&bytes), "ELF file type");
    put_u16(&mut bytes, 16, 2);
    assert!(read_x86(&bytes).is_ok());
}

#[test]
fn a_wrong_header_size_is_refused() {
    let mut bytes = usual().bytes;
    put_u16(&mut bytes, 52, 52);
    assert_eq!(refused_field(&bytes), "ELF header size");
    let mut bytes = usual().bytes;
    put_u16(&mut bytes, 54, 32);
    assert_eq!(refused_field(&bytes), "program header size");
}

#[test]
fn too_many_program_headers_are_refused() {
    let mut bytes = usual().bytes;
    put_u16(&mut bytes, 56, MAX_PROGRAM_HEADERS + 1);
    assert_eq!(
        read_x86(&bytes),
        Err(BinaryError::TooMany {
            field: "program header table",
            limit: 256
        })
    );
    put_u16(&mut bytes, 56, 0xFFFF);
    assert_eq!(refused_field(&bytes), "program header table");
}

#[test]
fn too_many_dynamic_entries_are_refused() {
    let mut bytes = usual().bytes;
    put_u64(
        &mut bytes,
        DYNAMIC_HEADER_AT + 32,
        (MAX_DYNAMIC_ENTRIES as u64 + 1) * 16,
    );
    assert_eq!(
        read_x86(&bytes),
        Err(BinaryError::TooMany {
            field: "dynamic segment",
            limit: MAX_DYNAMIC_ENTRIES
        })
    );
}

#[test]
fn a_dynamic_size_off_sixteen_is_refused() {
    let mut bytes = usual().bytes;
    put_u64(&mut bytes, DYNAMIC_HEADER_AT + 32, 8 * 16 + 8);
    assert_eq!(refused_field(&bytes), "dynamic segment size");
}

#[test]
fn a_second_dynamic_segment_is_refused() {
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, PROGRAM_HEADERS_AT, 2);
    assert_eq!(refused_field(&bytes), "dynamic segment count");
}

#[test]
fn a_moved_dynamic_segment_is_refused() {
    let mut bytes = usual().bytes;
    let address = BASE + TABLE_AT as u64;
    put_u64(&mut bytes, DYNAMIC_HEADER_AT + 16, address);
    assert_eq!(refused_field(&bytes), "dynamic segment address");
}

#[test]
fn an_unmapped_dynamic_segment_is_refused() {
    let mut bytes = usual().bytes;
    put_u64(&mut bytes, DYNAMIC_HEADER_AT + 16, 0x10);
    assert_eq!(refused_field(&bytes), "dynamic segment address");
}

#[test]
fn a_missing_end_tag_is_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    let last = bytes.len() - 16;
    put_u64(&mut bytes, last, 0x6FFF_FFFB);
    assert_eq!(refused_field(&bytes), "dynamic segment end");
    assert!(fixture.dynamic_at < last);
}

#[test]
fn a_second_string_table_is_refused() {
    let mut fixture = build(X86_64, &["libc.so.6"], &[STRING_TABLE]);
    assert_eq!(refused_field(&fixture.bytes), "string table");
    fixture = build(X86_64, &["libc.so.6"], &[STRING_TABLE_BYTES]);
    assert_eq!(refused_field(&fixture.bytes), "string table size");
}

#[test]
fn a_missing_string_table_is_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    // The string table's entry follows the four `DT_NEEDED` entries.
    put_u64(&mut bytes, fixture.dynamic_at + 4 * 16, 0x6FFF_FFFB);
    assert_eq!(refused_field(&bytes), "string table");
}

#[test]
fn an_unmapped_string_table_is_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    put_u64(&mut bytes, fixture.dynamic_at + 4 * 16 + 8, 0x10);
    assert_eq!(refused_field(&bytes), "string table address");
    put_u64(&mut bytes, fixture.dynamic_at + 4 * 16 + 8, u64::MAX - 4);
    assert_eq!(refused_field(&bytes), "string table address");
}

#[test]
fn an_oversized_string_table_is_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    put_u64(&mut bytes, fixture.dynamic_at + 5 * 16 + 8, 1 << 40);
    assert_eq!(refused_field(&bytes), "string table address");
}

#[test]
fn a_string_table_past_the_end_is_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    // The `PT_LOAD` segment claims more than the file holds, and so does `DT_STRSZ`.
    put_u64(&mut bytes, PROGRAM_HEADERS_AT + 32, 1 << 32);
    put_u64(&mut bytes, fixture.dynamic_at + 5 * 16 + 8, 1 << 20);
    assert_eq!(
        read_x86(&bytes),
        Err(BinaryError::PastEnd {
            field: "string table"
        })
    );
}

#[test]
fn a_name_past_the_string_table_is_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    put_u64(&mut bytes, fixture.dynamic_at + 8, 4096);
    assert_eq!(refused_field(&bytes), "needed library name");
    put_u64(&mut bytes, fixture.dynamic_at + 8, u64::MAX);
    assert_eq!(refused_field(&bytes), "needed library name");
}

#[test]
fn a_name_cut_by_the_table_is_refused() {
    let fixture = build(X86_64, &["libc.so.6"], &[]);
    let mut bytes = fixture.bytes;
    // `DT_STRSZ` of 5 ends the table inside "libc.so.6".
    put_u64(&mut bytes, fixture.dynamic_at + 2 * 16 + 8, 5);
    assert_eq!(refused_field(&bytes), "needed library name");
}

#[test]
fn no_refusal_prints_a_byte_it_read() {
    let fixture = build(X86_64, &["evil\x1bname"], &[]);
    let error = read_x86(&fixture.bytes).expect_err("refused");
    assert_eq!(
        error,
        BinaryError::Malformed {
            field: "needed library name"
        }
    );
    assert!(!error.to_string().contains("evil"));
}

#[test]
fn an_interpreter_is_read() {
    let links = read_x86(&with_loader().bytes).expect("read");
    assert_eq!(links.interpreter.as_deref(), Some(LOADER));
    assert_eq!(read_x86(&usual().bytes).expect("read").interpreter, None);
}

#[test]
fn a_second_interpreter_is_refused() {
    let mut bytes = with_loader().bytes;
    put_u32(&mut bytes, DYNAMIC_HEADER_AT, INTERPRETER);
    assert_eq!(refused_field(&bytes), "interpreter segment count");
}

#[test]
fn an_interpreter_without_its_end_is_refused() {
    let mut bytes = with_loader().bytes;
    let last = bytes.len() - 1;
    bytes[last] = b'x';
    assert_eq!(
        read_x86(&bytes),
        Err(BinaryError::Malformed {
            field: "interpreter"
        })
    );
}

#[test]
fn an_unprintable_interpreter_is_refused() {
    for path in ["/lib64/ld linux.so.2", "/lib64/ld\x01.so", ""] {
        let fixture = build_with(X86_64, &["libc.so.6"], &[], Some(path));
        assert_eq!(refused_field(&fixture.bytes), "interpreter", "{path:?}");
    }
}

#[test]
fn an_oversized_interpreter_is_refused() {
    let mut bytes = with_loader().bytes;
    put_u64(
        &mut bytes,
        THIRD_HEADER_AT + 32,
        MAX_INTERPRETER_BYTES as u64 + 1,
    );
    assert_eq!(
        read_x86(&bytes),
        Err(BinaryError::TooLarge {
            field: "interpreter"
        })
    );
}

#[test]
fn an_interpreter_past_the_end_is_refused() {
    let fixture = with_loader();
    let mut bytes = fixture.bytes;
    put_u64(
        &mut bytes,
        THIRD_HEADER_AT + 8,
        fixture.interpreter_at as u64 + 8,
    );
    assert_eq!(
        read_x86(&bytes),
        Err(BinaryError::PastEnd {
            field: "interpreter"
        })
    );
}

#[test]
fn audit_and_filter_entries_are_found() {
    for (tag, audit, filter) in [
        (AUDIT, true, false),
        (DEPENDENCY_AUDIT, true, false),
        (FILTER, false, true),
        (AUXILIARY, false, true),
    ] {
        let links = read_x86(&build(X86_64, &["libc.so.6"], &[tag]).bytes).expect("read");
        assert_eq!(
            (links.has_audit, links.has_filter),
            (audit, filter),
            "{tag:#x}"
        );
    }
    let links = read_x86(&usual().bytes).expect("read");
    assert!(!links.has_audit && !links.has_filter);
}

#[test]
fn loads_out_of_address_order_are_refused() {
    let mut bytes = usual().bytes;
    third_load(&mut bytes, 0, BASE - 0x2_0000, 0x10);
    assert_eq!(refused_field(&bytes), "load segment order");
}

#[test]
fn loads_sharing_a_page_differently_are_refused() {
    let mut bytes = usual().bytes;
    let end = BASE + bytes.len() as u64;
    // The next bytes of the same page, mapped from file offset 0 instead of the first load's.
    third_load(&mut bytes, 0, end, 0x10);
    assert_eq!(
        read_x86(&bytes),
        Err(BinaryError::Malformed {
            field: "load segment"
        })
    );
}

#[test]
fn loads_sharing_a_page_alike_are_read() {
    let mut bytes = usual().bytes;
    third_load(&mut bytes, 0x40, BASE + 0x40, 0x10);
    assert!(read_x86(&bytes).is_ok());
}

#[test]
fn aarch64_pages_are_64_kib() {
    let mut x86 = usual().bytes;
    third_load(&mut x86, 0, BASE + 0x2000, 0x10);
    assert!(read_x86(&x86).is_ok());
    let mut arm = build(AARCH64, &["libc.so.6"], &[]).bytes;
    third_load(&mut arm, 0, BASE + 0x2000, 0x10);
    assert_eq!(
        read(arm.as_slice(), ElfMachine::Aarch64),
        Err(BinaryError::Malformed {
            field: "load segment"
        })
    );
}

#[test]
fn every_truncation_is_refused() {
    let bytes = usual().bytes;
    for length in 0..bytes.len() {
        assert!(read_x86(&bytes[..length]).is_err(), "cut at {length}");
    }
}

#[test]
fn every_overwrite_returns_cleanly() {
    overwrite_every_run(&usual().bytes, read_x86);
    overwrite_every_run(&with_loader().bytes, read_x86);
    let fixture = build(AARCH64, &["libc.so.6"], &[RUNPATH, RPATH]);
    overwrite_every_run(&fixture.bytes, |bytes| read(bytes, ElfMachine::Aarch64));
}

#[test]
fn every_read_fits_one_piece() {
    let fixture = usual();
    let source = Recording::new(&fixture.bytes);
    read(&source, ElfMachine::X86_64).expect("read");
    assert!(source.longest() <= MAX_PIECE_BYTES);
    assert!(source.longest() > 0);
}

#[test]
fn the_newest_glibc_version_is_read() {
    for (versions, newest) in [
        (
            &["GLIBC_2.2.5", "GLIBC_2.34", "GLIBC_2.9"][..],
            Some((2, 34)),
        ),
        (&["GCC_3.0", "GLIBC_ABI_DT_RELR", "GLIBC_PRIVATE"][..], None),
        (&["GLIBC_3.1", "GLIBC_2.40"][..], Some((3, 1))),
    ] {
        let program = versioned_program(&["libc.so.6"], versions, Some(LOADER));
        let links = read_x86(&program).expect("read");
        assert_eq!(links.glibc, newest, "{versions:?}");
        assert_eq!(links.needed, ["libc.so.6"]);
    }
    assert_eq!(read_x86(&usual().bytes).expect("read").glibc, None);
}

#[test]
fn a_broken_version_table_is_refused() {
    let (good, at) = versioned(&["libc.so.6"], &["GLIBC_2.34", "GLIBC_2.2"], Some(LOADER));
    assert!(read_x86(&good).is_ok());
    for (place, value) in [
        // A next record inside this one, a name past the string table, a record past the file.
        (at + 16 + 12, 8),
        (at + 16 + 8, 0x00FF_FFFF),
        (at + 8, 0x00FF_FFFF),
    ] {
        let mut bytes = good.clone();
        put_u32(&mut bytes, place, value);
        assert_eq!(refused_field(&bytes), "version table", "{place}");
    }
    let alone = build(X86_64, &["libc.so.6"], &[VERSIONS]);
    assert_eq!(refused_field(&alone.bytes), "version table");
    let mut many = good.clone();
    let count_at = many
        .windows(8)
        .position(|window| window == VERSION_FILES.to_le_bytes())
        .expect("the entry")
        + 8;
    put_u64(&mut many, count_at, 257);
    assert_eq!(refused_field(&many), "version table's libraries");
}

#[test]
fn too_many_versions_are_refused() {
    let versions = vec!["GLIBC_2.2"; 1_025];
    let program = versioned_program(&["libc.so.6"], &versions, Some(LOADER));
    assert_eq!(refused_field(&program), "version table");
    let program = versioned_program(&["libc.so.6"], &versions[1..], Some(LOADER));
    assert!(read_x86(&program).is_ok());
}

#[test]
fn every_overwrite_of_a_version_table_returns_cleanly() {
    let (program, _) = versioned(&["libc.so.6"], &["GLIBC_2.34"], Some(LOADER));
    overwrite_every_run(&program, read_x86);
}
