//! The read of a keymap's file: exactly the size the compositor sent, which the file must have.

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

#[test]
fn a_keymap_is_read_at_its_size() {
    let contents = b"xkb_keymap { };\0";
    let keymap = read_keymap(file(contents), size(contents.len())).expect("it fits");
    assert_eq!(keymap, contents);
    // A file may be longer than the keymap, and its offset, at the end after the write, is not
    // where the read starts.
    let shorter = read_keymap(file(contents), 10).expect("it fits");
    assert_eq!(shorter, contents[..10]);
}

#[test]
fn a_keymap_of_the_wrong_size_is_refused() {
    let contents = b"xkb_keymap { };\0";
    for wrong in [0, size(contents.len()) + 1, MAX_KEYMAP_BYTES, u32::MAX] {
        assert!(read_keymap(file(contents), wrong).is_none(), "{wrong}");
    }
    assert!(read_keymap(file(b""), 1).is_none());
}

#[test]
fn a_keymap_past_the_bound_is_refused() {
    let longest = usize::try_from(MAX_KEYMAP_BYTES).expect("it fits");
    let contents = vec![b' '; longest + 1];
    assert!(read_keymap(file(&contents), MAX_KEYMAP_BYTES).is_some());
    assert!(read_keymap(file(&contents), MAX_KEYMAP_BYTES + 1).is_none());
}

#[test]
fn a_descriptor_of_no_file_is_refused() {
    let (reader, mut writer) = std::io::pipe().expect("a pipe");
    writer.write_all(b"xkb_keymap { };").expect("it has room");
    assert!(read_keymap(OwnedFd::from(reader), 4).is_none());
}
