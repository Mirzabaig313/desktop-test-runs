//! `ZeroOnFree` on Linux asks for huge pages in exactly the whole huge pages of a large block: read
//! from the flags the kernel shows for each mapping (`/proc/self/smaps`). A binary of its own, so
//! no other test's blocks lie beside this one's.
#![cfg(target_os = "linux")]

use std::alloc::{GlobalAlloc, Layout};
use std::path::Path;

use framebind_host::ZeroOnFree;

const MIB: usize = 1 << 20;
const HUGE_PAGE: usize = 2 * MIB;
/// The smallest block that asks.
const LEAST: usize = 8 * MIB;

static ALLOCATOR: ZeroOnFree = ZeroOnFree::system();

/// The parts of `start..end` whose mapping asks for huge pages (the flag `hg`), joined where they
/// touch.
fn asked_in(start: usize, end: usize) -> Vec<(usize, usize)> {
    let text = std::fs::read_to_string("/proc/self/smaps").expect("the process's mappings");
    let mut asked: Vec<(usize, usize)> = Vec::new();
    let mut mapping = (0, 0);
    for line in text.lines() {
        if let Some(flags) = line.strip_prefix("VmFlags:") {
            let (from, to) = (mapping.0.max(start), mapping.1.min(end));
            if from < to && flags.split_whitespace().any(|flag| flag == "hg") {
                match asked.last_mut() {
                    Some(last) if last.1 == from => last.1 = to,
                    _ => asked.push((from, to)),
                }
            }
        } else if let Some((from, to)) = line.split(' ').next().and_then(|r| r.split_once('-'))
            && let (Ok(from), Ok(to)) = (
                usize::from_str_radix(from, 16),
                usize::from_str_radix(to, 16),
            )
        {
            mapping = (from, to);
        }
    }
    asked
}

/// Checks a live block of `len` bytes: every whole huge page in it is asked for when `asks`, and
/// nothing else of it.
fn check(block: *mut u8, len: usize, asks: bool) {
    assert!(!block.is_null());
    let (start, end) = (block.addr(), block.addr() + len);
    let whole = (
        start.next_multiple_of(HUGE_PAGE),
        end / HUGE_PAGE * HUGE_PAGE,
    );
    let expected = if asks { vec![whole] } else { Vec::new() };
    assert_eq!(asked_in(start, end), expected, "a block of {len} bytes");
}

#[test]
fn a_large_block_asks_for_its_whole_huge_pages() {
    if !Path::new("/sys/kernel/mm/transparent_hugepage").exists() {
        eprintln!("not checked: this kernel has no huge pages");
        return;
    }
    let layout = |len| Layout::from_size_align(len, 16).expect("a layout");
    for (len, asks) in [(LEAST - 1, false), (LEAST, true), (17 * MIB + 3, true)] {
        // No large block is freed: glibc then maps each by itself, and none has flags an older one
        // left.
        // SAFETY: the sizes are not zero, and `small` has the layout it is handed over with.
        unsafe {
            check(ALLOCATOR.alloc(layout(len)), len, asks);
            check(ALLOCATOR.alloc_zeroed(layout(len)), len, asks);
            let small = ALLOCATOR.alloc_zeroed(layout(MIB));
            check(ALLOCATOR.realloc(small, layout(MIB), len), len, asks);
        }
    }
}
