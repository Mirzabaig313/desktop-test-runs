use std::path::Path;

use super::read_font;
use crate::testing::heap;

#[test]
fn a_font_is_read_whole_within_its_bound() {
    let path = std::env::temp_dir().join(format!("framebind-read-font-{}", std::process::id()));
    let bytes: Vec<u8> = (0..=255).collect();
    std::fs::write(&path, &bytes).expect("temp file");
    let exact = read_font(&path, 256);
    let over = read_font(&path, 255);
    std::fs::remove_file(&path).expect("removed");
    assert_eq!(exact, Some(bytes), "exactly at the bound");
    assert_eq!(over, None, "over the bound");
    assert_eq!(read_font(&path, 256), None, "missing");
}

#[test]
fn only_regular_files_are_read() {
    assert_eq!(read_font(&std::env::temp_dir(), 1 << 20), None, "a folder");
    if cfg!(unix) {
        assert_eq!(read_font(Path::new("/dev/null"), 1 << 20), None, "a device");
    }
}

#[test]
fn a_font_is_read_into_one_block() {
    let path = std::env::temp_dir().join(format!("framebind-read-once-{}", std::process::id()));
    std::fs::write(&path, vec![7; 200_000]).expect("temp file");
    let mut read = None;
    let ops = heap::ops_here(|| read = read_font(&path, 1 << 20));
    std::fs::remove_file(&path).expect("removed");
    let read = read.expect("read");
    assert_eq!(read.len(), 200_000);
    // One block of the file's size and a byte, never grown.
    assert_eq!(read.capacity(), 200_001);
    // Windows' open makes two more operations, which this test does not name.
    let expected = if cfg!(windows) { 3 } else { 1 };
    assert_eq!(ops, expected);
}
