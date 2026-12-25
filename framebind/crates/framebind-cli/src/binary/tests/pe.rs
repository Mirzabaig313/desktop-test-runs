//! The PE reader on files built here: a DOS header, the PE headers with 16 data directories, and
//! one section that holds the import descriptors, their names, the delay import descriptors and
//! theirs, the load configuration and the root of the resource directory; each refusal by one
//! changed field.

use super::super::pe::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, MAX_IMPORTED_DLLS, MAX_RESOURCE_TYPES, MAX_SECTIONS, PeImage,
    PeMachine, SUBSYSTEM_CONSOLE, SUBSYSTEM_WINDOWS, read,
};
use super::super::{BinaryError, MAX_PIECE_BYTES};
use super::{Recording, field_of, overwrite_every_run, put_u16, put_u32};

const AMD64: u16 = 0x8664;
const ARM64: u16 = 0xAA64;
const PE_AT: usize = 0x40;
const OPTIONAL_AT: usize = PE_AT + 24;
const DIRECTORIES_AT: usize = OPTIONAL_AT + 112;
const SECTION_AT: usize = OPTIONAL_AT + 240;
/// Where the one section's data starts in the file, and its memory address.
const DATA_AT: usize = 0x200;
const DATA_ADDRESS: u32 = 0x1000;
const LOAD_CONFIG_BYTES: u32 = 0x140;

/// What a built exe holds.
struct Options<'a> {
    machine: u16,
    subsystem: u16,
    dlls: &'a [&'a str],
    /// The delay-imported DLLs; none means no delay import directory.
    delay_dlls: &'a [&'a str],
    /// The load configuration's own size and its `DependentLoadFlags`; none for no directory.
    load_config: Option<(u32, u16)>,
    /// The ids of the resource root's entries; none for no directory.
    resources: Option<&'a [u32]>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            machine: AMD64,
            subsystem: SUBSYSTEM_WINDOWS,
            dlls: &["KERNEL32.dll", "ntdll.dll"],
            delay_dlls: &[],
            load_config: Some((LOAD_CONFIG_BYTES, LOAD_LIBRARY_SEARCH_SYSTEM32)),
            resources: Some(&[3, 16, 24]),
        }
    }
}

/// A built exe and the file offsets of its parts in the section.
struct Fixture {
    bytes: Vec<u8>,
    imports_at: usize,
    delay_at: usize,
    load_config_at: usize,
    resources_at: usize,
}

impl Fixture {
    /// The memory address of file offset `at` in the section.
    fn address(at: usize) -> u32 {
        DATA_ADDRESS + (at - DATA_AT) as u32
    }
}

fn build(options: &Options<'_>) -> Fixture {
    let imports_at = DATA_AT;
    let mut names_at = imports_at + (options.dlls.len() + 1) * 20;
    let mut data = vec![0_u8; names_at - DATA_AT];
    for (index, name) in options.dlls.iter().enumerate() {
        let at = index * 20;
        data[at + 12..at + 16].copy_from_slice(&Fixture::address(names_at).to_le_bytes());
        // Both thunk lists point at the end descriptor's zeros: an empty list.
        let thunks = Fixture::address(imports_at + options.dlls.len() * 20).to_le_bytes();
        data[at..at + 4].copy_from_slice(&thunks);
        data[at + 16..at + 20].copy_from_slice(&thunks);
        data.extend_from_slice(name.as_bytes());
        data.push(0);
        names_at += name.len() + 1;
    }
    data.resize(data.len().next_multiple_of(8), 0);
    let delay_at = DATA_AT + data.len();
    delay_imports(&mut data, delay_at, options.delay_dlls);
    let load_config_at = DATA_AT + data.len();
    data.resize(data.len() + LOAD_CONFIG_BYTES as usize, 0);
    let resources_at = DATA_AT + data.len();
    let ids = options.resources.unwrap_or(&[]);
    // The root, then one empty directory every type entry points at.
    data.resize(data.len() + 16 + ids.len() * 8 + 16, 0);
    let mut bytes = vec![0_u8; DATA_AT];
    bytes.extend_from_slice(&data);
    headers(&mut bytes, options, data.len() as u32);
    let mut directory = |index: usize, at: usize, length: usize| {
        put_u32(&mut bytes, DIRECTORIES_AT + index * 8, Fixture::address(at));
        put_u32(&mut bytes, DIRECTORIES_AT + index * 8 + 4, length as u32);
    };
    directory(1, imports_at, (options.dlls.len() + 1) * 20);
    if !options.delay_dlls.is_empty() {
        directory(13, delay_at, (options.delay_dlls.len() + 1) * 32);
    }
    if options.load_config.is_some() {
        directory(10, load_config_at, LOAD_CONFIG_BYTES as usize);
    }
    if options.resources.is_some() {
        directory(2, resources_at, 16 + ids.len() * 8 + 16);
    }
    if let Some((size, flags)) = options.load_config {
        put_u32(&mut bytes, load_config_at, size);
        put_u16(&mut bytes, load_config_at + 0x4E, flags);
    }
    put_u16(&mut bytes, resources_at + 14, ids.len() as u16);
    for (index, id) in ids.iter().enumerate() {
        put_u32(&mut bytes, resources_at + 16 + index * 8, *id);
        let empty = (16 + ids.len() * 8) as u32;
        put_u32(
            &mut bytes,
            resources_at + 20 + index * 8,
            0x8000_0000 | empty,
        );
    }
    Fixture {
        bytes,
        imports_at,
        delay_at,
        load_config_at,
        resources_at,
    }
}

/// Appends to `data` the delay import descriptors of `dlls` at file offset `at`, the all-zero
/// end and the names: each descriptor offset-based (attributes 1), its tables pointing at the
/// end descriptor's zeros. Appends nothing for no DLL.
fn delay_imports(data: &mut Vec<u8>, at: usize, dlls: &[&str]) {
    if dlls.is_empty() {
        return;
    }
    let start = data.len();
    let end_descriptor = Fixture::address(at + dlls.len() * 32).to_le_bytes();
    data.resize(start + (dlls.len() + 1) * 32, 0);
    for (index, name) in dlls.iter().enumerate() {
        let entry = start + index * 32;
        let name_address = Fixture::address(DATA_AT + data.len()).to_le_bytes();
        data[entry..entry + 4].copy_from_slice(&1_u32.to_le_bytes());
        data[entry + 4..entry + 8].copy_from_slice(&name_address);
        data[entry + 12..entry + 16].copy_from_slice(&end_descriptor);
        data[entry + 16..entry + 20].copy_from_slice(&end_descriptor);
        data.extend_from_slice(name.as_bytes());
        data.push(0);
    }
    data.resize(data.len().next_multiple_of(8), 0);
}

/// The DOS header, the PE headers and the one section's entry, its data `data_bytes` long.
fn headers(bytes: &mut [u8], options: &Options<'_>, data_bytes: u32) {
    bytes[..2].copy_from_slice(b"MZ");
    put_u32(bytes, 0x3C, PE_AT as u32);
    bytes[PE_AT..PE_AT + 4].copy_from_slice(b"PE\0\0");
    put_u16(bytes, PE_AT + 4, options.machine);
    put_u16(bytes, PE_AT + 6, 1);
    put_u16(bytes, PE_AT + 20, 240);
    put_u16(bytes, OPTIONAL_AT, 0x20B);
    put_u32(bytes, OPTIONAL_AT + 32, 0x1000);
    put_u32(bytes, OPTIONAL_AT + 36, 0x200);
    put_u16(bytes, OPTIONAL_AT + 68, options.subsystem);
    put_u32(bytes, OPTIONAL_AT + 108, 16);
    bytes[SECTION_AT..SECTION_AT + 6].copy_from_slice(b".rdata");
    put_u32(bytes, SECTION_AT + 8, data_bytes);
    put_u32(bytes, SECTION_AT + 12, DATA_ADDRESS);
    put_u32(bytes, SECTION_AT + 16, data_bytes);
    put_u32(bytes, SECTION_AT + 20, DATA_AT as u32);
}

fn usual() -> Fixture {
    build(&Options::default())
}

fn read_amd64(bytes: &[u8]) -> Result<PeImage, BinaryError> {
    read(bytes, PeMachine::X86_64)
}

fn refused_field(bytes: &[u8]) -> &'static str {
    field_of(read_amd64(bytes).expect_err("refused"))
}

#[test]
fn pe_imports_read_lower_case() {
    let image = read_amd64(&usual().bytes).expect("read");
    assert_eq!(image.imports, ["kernel32.dll", "ntdll.dll"]);
}

#[test]
fn the_subsystem_is_read() {
    assert_eq!(
        read_amd64(&usual().bytes).expect("read").subsystem,
        SUBSYSTEM_WINDOWS
    );
    let console = build(&Options {
        subsystem: SUBSYSTEM_CONSOLE,
        ..Options::default()
    });
    assert_eq!(
        read_amd64(&console.bytes).expect("read").subsystem,
        SUBSYSTEM_CONSOLE
    );
}

#[test]
fn the_load_flag_is_read() {
    let image = read_amd64(&usual().bytes).expect("read");
    assert_eq!(image.dependent_load_flags, Some(0x0800));
}

#[test]
fn a_missing_load_config_reads_no_flags() {
    let fixture = build(&Options {
        load_config: None,
        ..Options::default()
    });
    assert_eq!(
        read_amd64(&fixture.bytes)
            .expect("read")
            .dependent_load_flags,
        None
    );
}

#[test]
fn a_short_load_config_reads_no_flags() {
    let fixture = build(&Options {
        load_config: Some((0x4F, LOAD_LIBRARY_SEARCH_SYSTEM32)),
        ..Options::default()
    });
    assert_eq!(
        read_amd64(&fixture.bytes)
            .expect("read")
            .dependent_load_flags,
        None
    );
    let fixture = build(&Options {
        load_config: Some((0x50, LOAD_LIBRARY_SEARCH_SYSTEM32)),
        ..Options::default()
    });
    assert_eq!(
        read_amd64(&fixture.bytes)
            .expect("read")
            .dependent_load_flags,
        Some(0x0800)
    );
}

#[test]
fn a_load_config_past_its_section_is_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    // The section now ends 16 bytes into the load configuration; the file goes on.
    let held = (fixture.load_config_at + 0x10 - DATA_AT) as u32;
    put_u32(&mut bytes, SECTION_AT + 8, held);
    put_u32(&mut bytes, SECTION_AT + 16, held);
    assert_eq!(refused_field(&bytes), "load configuration");
}

#[test]
fn a_version_resource_is_found() {
    assert!(
        read_amd64(&usual().bytes)
            .expect("read")
            .has_version_resource
    );
    let fixture = build(&Options {
        resources: Some(&[3, 24]),
        ..Options::default()
    });
    assert!(
        !read_amd64(&fixture.bytes)
            .expect("read")
            .has_version_resource
    );
    let fixture = build(&Options {
        resources: None,
        ..Options::default()
    });
    assert!(
        !read_amd64(&fixture.bytes)
            .expect("read")
            .has_version_resource
    );
}

#[test]
fn a_named_entry_is_not_a_version() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    // One named entry, then the ids: the first entry, id 3, now counts as named.
    put_u16(&mut bytes, fixture.resources_at + 12, 1);
    put_u16(&mut bytes, fixture.resources_at + 14, 2);
    assert!(read_amd64(&bytes).expect("read").has_version_resource);
    put_u32(&mut bytes, fixture.resources_at + 16, 16);
    put_u32(&mut bytes, fixture.resources_at + 24, 3);
    assert!(!read_amd64(&bytes).expect("read").has_version_resource);
}

#[test]
fn too_many_resource_types_are_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    put_u16(
        &mut bytes,
        fixture.resources_at + 12,
        MAX_RESOURCE_TYPES as u16,
    );
    assert_eq!(
        read_amd64(&bytes),
        Err(BinaryError::TooMany {
            field: "resource directory",
            limit: MAX_RESOURCE_TYPES
        })
    );
    put_u16(&mut bytes, fixture.resources_at + 12, 4);
    assert_eq!(refused_field(&bytes), "resource directory");
}

#[test]
fn a_pe_offset_past_the_end_is_refused() {
    let mut bytes = usual().bytes;
    let length = bytes.len() as u32;
    put_u32(&mut bytes, 0x3C, length);
    assert_eq!(
        read_amd64(&bytes),
        Err(BinaryError::PastEnd { field: "PE header" })
    );
    put_u32(&mut bytes, 0x3C, u32::MAX);
    assert_eq!(refused_field(&bytes), "PE header");
}

#[test]
fn a_wrong_machine_is_refused() {
    assert_eq!(
        read(usual().bytes.as_slice(), PeMachine::Aarch64),
        Err(BinaryError::WrongMachine)
    );
    let arm = build(&Options {
        machine: ARM64,
        ..Options::default()
    });
    assert!(read(arm.bytes.as_slice(), PeMachine::Aarch64).is_ok());
}

#[test]
fn a_wrong_magic_is_refused() {
    let mut bytes = usual().bytes;
    bytes[0] = b'Z';
    assert_eq!(read_amd64(&bytes), Err(BinaryError::NotPe));
    let mut bytes = usual().bytes;
    bytes[PE_AT + 2] = b'X';
    assert_eq!(read_amd64(&bytes), Err(BinaryError::NotPe));
}

#[test]
fn a_pe32_file_is_refused() {
    let mut bytes = usual().bytes;
    put_u16(&mut bytes, OPTIONAL_AT, 0x10B);
    assert_eq!(
        read_amd64(&bytes),
        Err(BinaryError::Unsupported {
            field: "optional header magic"
        })
    );
}

#[test]
fn a_short_optional_header_is_refused() {
    let mut bytes = usual().bytes;
    put_u16(&mut bytes, PE_AT + 20, 111);
    assert_eq!(refused_field(&bytes), "optional header size");
}

#[test]
fn a_directory_count_past_the_header_is_refused() {
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, OPTIONAL_AT + 108, 17);
    assert_eq!(refused_field(&bytes), "data directory count");
    put_u32(&mut bytes, OPTIONAL_AT + 108, u32::MAX);
    assert_eq!(refused_field(&bytes), "data directory count");
}

#[test]
fn a_short_directory_count_leaves_directories_absent() {
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, OPTIONAL_AT + 108, 2);
    let image = read_amd64(&bytes).expect("read");
    assert_eq!(image.imports, ["kernel32.dll", "ntdll.dll"]);
    assert_eq!(image.dependent_load_flags, None);
    assert!(!image.has_version_resource);
    put_u32(&mut bytes, OPTIONAL_AT + 108, 0);
    assert!(read_amd64(&bytes).expect("read").imports.is_empty());
}

#[test]
fn too_many_sections_are_refused() {
    let mut bytes = usual().bytes;
    put_u16(&mut bytes, PE_AT + 6, MAX_SECTIONS + 1);
    assert_eq!(
        read_amd64(&bytes),
        Err(BinaryError::TooMany {
            field: "section table",
            limit: 96
        })
    );
}

#[test]
fn a_section_table_past_the_end_is_refused() {
    let mut bytes = usual().bytes;
    put_u16(&mut bytes, PE_AT + 6, MAX_SECTIONS);
    assert_eq!(refused_field(&bytes), "section table");
}

#[test]
fn too_many_imports_are_refused() {
    let names: Vec<String> = (0..=MAX_IMPORTED_DLLS)
        .map(|n| format!("d{n}.dll"))
        .collect();
    let dlls: Vec<&str> = names.iter().map(String::as_str).collect();
    let fixture = build(&Options {
        dlls: &dlls,
        ..Options::default()
    });
    assert_eq!(
        read_amd64(&fixture.bytes),
        Err(BinaryError::TooMany {
            field: "import directory",
            limit: MAX_IMPORTED_DLLS
        })
    );
    let fixture = build(&Options {
        dlls: &dlls[..MAX_IMPORTED_DLLS],
        ..Options::default()
    });
    assert_eq!(
        read_amd64(&fixture.bytes).expect("read").imports.len(),
        MAX_IMPORTED_DLLS
    );
}

#[test]
fn an_import_list_leaving_its_section_is_refused() {
    let fixture = usual();
    let mut bytes = fixture.bytes;
    // One descriptor in the section's last 20 bytes, naming the first DLL: the next one, which
    // would end the list, lies past the section.
    let at = bytes.len() - 20;
    bytes[at..].fill(0);
    let first_name = Fixture::address(fixture.imports_at + 3 * 20);
    put_u32(&mut bytes, at + 12, first_name);
    put_u32(&mut bytes, DIRECTORIES_AT + 8, Fixture::address(at));
    assert_eq!(
        read_amd64(&bytes),
        Err(BinaryError::Malformed {
            field: "import directory"
        })
    );
}

#[test]
fn an_import_outside_every_section_is_refused() {
    let refused = Err(BinaryError::Malformed {
        field: "import directory",
    });
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, DIRECTORIES_AT + 8, 0x10);
    assert_eq!(read_amd64(&bytes), refused);
    put_u32(&mut bytes, DIRECTORIES_AT + 8, u32::MAX);
    assert_eq!(read_amd64(&bytes), refused);
}

#[test]
fn a_name_outside_every_section_is_refused() {
    let refused = Err(BinaryError::Malformed {
        field: "imported DLL name",
    });
    let fixture = usual();
    let mut bytes = fixture.bytes;
    put_u32(&mut bytes, fixture.imports_at + 12, 0x10);
    assert_eq!(read_amd64(&bytes), refused);
    put_u32(&mut bytes, fixture.imports_at + 12, u32::MAX);
    assert_eq!(read_amd64(&bytes), refused);
}

#[test]
fn a_section_past_the_end_is_refused() {
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, SECTION_AT + 20, u32::MAX - 0x1FF);
    assert_eq!(refused_field(&bytes), "import directory");
}

#[test]
fn no_refusal_prints_a_byte_it_read() {
    let fixture = build(&Options {
        dlls: &["evil name.dll"],
        ..Options::default()
    });
    let error = read_amd64(&fixture.bytes).expect_err("refused");
    assert_eq!(
        error,
        BinaryError::Malformed {
            field: "imported DLL name"
        }
    );
    assert!(!error.to_string().contains("evil"));
}

#[test]
fn delay_imports_read_lower_case() {
    let fixture = build(&Options {
        delay_dlls: &["USER32.dll", "Dwmapi.DLL"],
        ..Options::default()
    });
    let image = read_amd64(&fixture.bytes).expect("read");
    assert_eq!(image.delay_imports, ["user32.dll", "dwmapi.dll"]);
    assert_eq!(image.imports, ["kernel32.dll", "ntdll.dll"]);
    assert!(
        read_amd64(&usual().bytes)
            .expect("read")
            .delay_imports
            .is_empty()
    );
}

#[test]
fn too_many_delay_imports_are_refused() {
    let names: Vec<String> = (0..=MAX_IMPORTED_DLLS)
        .map(|n| format!("d{n}.dll"))
        .collect();
    let dlls: Vec<&str> = names.iter().map(String::as_str).collect();
    let fixture = build(&Options {
        delay_dlls: &dlls,
        ..Options::default()
    });
    assert_eq!(
        read_amd64(&fixture.bytes),
        Err(BinaryError::TooMany {
            field: "delay import directory",
            limit: MAX_IMPORTED_DLLS
        })
    );
    let fixture = build(&Options {
        delay_dlls: &dlls[..MAX_IMPORTED_DLLS],
        ..Options::default()
    });
    assert_eq!(
        read_amd64(&fixture.bytes)
            .expect("read")
            .delay_imports
            .len(),
        MAX_IMPORTED_DLLS
    );
}

#[test]
fn a_delay_name_outside_every_section_is_refused() {
    let fixture = build(&Options {
        delay_dlls: &["USER32.dll"],
        ..Options::default()
    });
    let mut bytes = fixture.bytes;
    put_u32(&mut bytes, fixture.delay_at + 4, u32::MAX);
    assert_eq!(
        read_amd64(&bytes),
        Err(BinaryError::Malformed {
            field: "delay-imported DLL name"
        })
    );
}

#[test]
fn a_delay_directory_outside_every_section_is_refused() {
    let fixture = build(&Options {
        delay_dlls: &["USER32.dll"],
        ..Options::default()
    });
    let mut bytes = fixture.bytes;
    put_u32(&mut bytes, DIRECTORIES_AT + 13 * 8, 0x10);
    assert_eq!(refused_field(&bytes), "delay import directory");
}

#[test]
fn a_small_section_alignment_is_refused() {
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, OPTIONAL_AT + 32, 0x800);
    assert_eq!(
        read_amd64(&bytes),
        Err(BinaryError::Malformed {
            field: "section alignment"
        })
    );
    put_u32(&mut bytes, OPTIONAL_AT + 32, 0x1_0000);
    assert!(read_amd64(&bytes).is_ok());
}

#[test]
fn a_bad_file_alignment_is_refused() {
    for alignment in [0, 0x100, 0x300, 0x2_0000] {
        let mut bytes = usual().bytes;
        put_u32(&mut bytes, OPTIONAL_AT + 36, alignment);
        assert_eq!(refused_field(&bytes), "file alignment", "{alignment:#x}");
    }
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, OPTIONAL_AT + 36, 0x1_0000);
    assert!(read_amd64(&bytes).is_ok());
}

#[test]
fn an_unaligned_section_offset_is_refused() {
    let mut bytes = usual().bytes;
    put_u32(&mut bytes, SECTION_AT + 20, DATA_AT as u32 + 1);
    assert_eq!(
        read_amd64(&bytes),
        Err(BinaryError::Malformed {
            field: "section file offset"
        })
    );
}

#[test]
fn every_truncation_is_refused() {
    let fixture = usual();
    // The reader reads up to the root's last entry; the empty directory after it is not read.
    let read_end = fixture.resources_at + 16 + 3 * 8;
    for length in 0..read_end {
        let cut = &fixture.bytes[..length];
        assert!(read_amd64(cut).is_err(), "cut at {length}");
    }
    assert!(read_amd64(&fixture.bytes[..read_end]).is_ok());
}

#[test]
fn every_overwrite_returns_cleanly() {
    overwrite_every_run(&usual().bytes, read_amd64);
    let delayed = build(&Options {
        delay_dlls: &["USER32.dll"],
        ..Options::default()
    });
    overwrite_every_run(&delayed.bytes, read_amd64);
    let arm = build(&Options {
        machine: ARM64,
        load_config: Some((0x50, 0)),
        ..Options::default()
    });
    overwrite_every_run(&arm.bytes, |bytes| read(bytes, PeMachine::Aarch64));
}

#[test]
fn every_read_fits_one_piece() {
    let fixture = usual();
    let source = Recording::new(&fixture.bytes);
    read(&source, PeMachine::X86_64).expect("read");
    assert!(source.longest() <= MAX_PIECE_BYTES);
    assert!(source.longest() > 0);
}
