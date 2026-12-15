//! The mapping of a keymap's file: exactly the size the compositor sent, which the file must
//! have, and unmapped at the end.

use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

/// An open file of `contents`, with no name left in the temporary folder.
fn file(contents: &[u8]) -> OwnedFd {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        "framebind-keymap-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let path = std::env::temp_dir().join(name);
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .expect("the temporary folder takes a file");
    std::fs::remove_file(&path).expect("it was just made");
    file.write_all(contents).expect("the file takes its text");
    OwnedFd::from(file)
}

fn size(bytes: usize) -> u32 {
    u32::try_from(bytes).expect("a small size")
}

fn text(keymap: &MappedKeymap) -> &[u8] {
    // SAFETY: the mapping has `len` readable bytes from `start` while it is borrowed, and nothing
    // writes to the test's file.
    unsafe { std::slice::from_raw_parts(keymap.start().cast(), keymap.len()) }
}

#[test]
fn a_keymap_is_mapped_at_its_size() {
    let contents = b"xkb_keymap { };\0";
    let keymap = MappedKeymap::open(file(contents), size(contents.len())).expect("it fits");
    assert_eq!(text(&keymap), contents);
    // A file may be longer than the keymap.
    let shorter = MappedKeymap::open(file(contents), 10).expect("it fits");
    assert_eq!(text(&shorter), &contents[..10]);
}

#[test]
fn a_keymap_of_the_wrong_size_is_refused() {
    let contents = b"xkb_keymap { };\0";
    for wrong in [0, size(contents.len()) + 1, MAX_KEYMAP_BYTES, u32::MAX] {
        let keymap = MappedKeymap::open(file(contents), wrong);
        assert!(keymap.is_none(), "{wrong}");
    }
    assert!(MappedKeymap::open(file(b""), 1).is_none());
    assert_eq!(MAPPED.get(), 0);
}

#[test]
fn a_keymap_past_the_bound_is_refused() {
    let longest = usize::try_from(MAX_KEYMAP_BYTES).expect("it fits");
    let contents = vec![b' '; longest + 1];
    assert!(MappedKeymap::open(file(&contents), MAX_KEYMAP_BYTES).is_some());
    assert!(MappedKeymap::open(file(&contents), MAX_KEYMAP_BYTES + 1).is_none());
}

#[test]
fn a_descriptor_of_no_file_is_refused() {
    let (reader, mut writer) = std::io::pipe().expect("a pipe");
    writer.write_all(b"xkb_keymap { };").expect("it has room");
    assert!(MappedKeymap::open(OwnedFd::from(reader), 4).is_none());
}

#[test]
fn a_keymap_is_unmapped_when_it_drops() {
    let keymap = MappedKeymap::open(file(b"xkb"), 3).expect("it fits");
    assert_eq!(MAPPED.get(), 1);
    drop(keymap);
    assert_eq!(MAPPED.get(), 0);
}
