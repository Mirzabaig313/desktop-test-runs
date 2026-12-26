//! The log sink's line builder: each line reaches the debugger's output whole, as NUL-ended
//! UTF-16 chunks, and standard error only when there is one.

use std::cell::RefCell;

use framebind_host::panic_hook::panic_line;
use framebind_host::testing::heap;

use super::{MAX_DEBUG_CHUNK_UNITS, debug_chunks, is_handle, panic_text, write_line_to};

/// The chunks `line` is handed over in.
fn chunks(line: &str) -> Vec<Vec<u16>> {
    let mut chunks = Vec::new();
    debug_chunks(line, |chunk| chunks.push(chunk.to_vec()));
    chunks
}

/// The text of `chunks`, each without its NUL.
fn joined(chunks: &[Vec<u16>]) -> String {
    let units: Vec<u16> = chunks
        .iter()
        .flat_map(|chunk| {
            assert_eq!(chunk.last(), Some(&0), "each chunk ends in a NUL");
            chunk[..chunk.len() - 1].iter().copied()
        })
        .collect();
    String::from_utf16(&units).expect("whole pairs")
}

#[test]
fn a_line_reaches_the_debug_output_whole() {
    let chunks = chunks("render_backend=Vulkan");
    assert_eq!(chunks.len(), 1);
    assert_eq!(joined(&chunks), "render_backend=Vulkan\n");
}

#[test]
fn a_long_line_comes_in_chunks() {
    let line = "x".repeat(600);
    let chunks = chunks(&line);
    assert!(chunks.len() > 1);
    assert!(chunks.iter().all(|c| c.len() <= MAX_DEBUG_CHUNK_UNITS));
    assert_eq!(joined(&chunks), format!("{line}\n"));
}

#[test]
fn a_surrogate_pair_is_never_split() {
    // The pair would take the last unit before the NUL.
    let line = format!("{}\u{1F600}", "a".repeat(MAX_DEBUG_CHUNK_UNITS - 2));
    let chunks = chunks(&line);
    assert_eq!(chunks.len(), 2);
    assert_eq!(
        chunks[0].len(),
        MAX_DEBUG_CHUNK_UNITS - 1,
        "the a's and the NUL"
    );
    assert_eq!(joined(&chunks), format!("{line}\n"));
}

#[test]
fn standard_error_gets_the_line_when_there_is_one() {
    let written = RefCell::new(Vec::new());
    let mut debug = Vec::new();
    write_line_to(
        "fonts=1",
        Some(|line: &str| written.borrow_mut().push(line.to_owned())),
        |chunk| debug.push(chunk.to_vec()),
    );
    assert_eq!(*written.borrow(), ["fonts=1"]);
    assert_eq!(joined(&debug), "fonts=1\n");

    let mut debug = Vec::new();
    write_line_to("fonts=1", None::<fn(&str)>, |chunk| {
        debug.push(chunk.to_vec());
    });
    assert_eq!(joined(&debug), "fonts=1\n", "the debug output always");
}

#[test]
fn a_null_or_invalid_handle_is_no_standard_error() {
    assert!(!is_handle(0));
    assert!(!is_handle(-1));
    assert!(is_handle(0x1F4));
}

#[test]
fn building_the_chunks_makes_no_heap_operation() {
    let line = "y".repeat(700);
    let _serial = heap::exclusive();
    let mut units = 0;
    let ops = heap::ops_here(|| debug_chunks(&line, |chunk| units += chunk.len()));
    assert_eq!(ops, 0);
    assert!(units > 700);
}

#[test]
fn a_panic_line_is_written_as_its_text() {
    let line = panic_line(Some(("src/window/state.rs", 42)));
    assert_eq!(panic_text(&line), "panic_at=state.rs:42");
}
