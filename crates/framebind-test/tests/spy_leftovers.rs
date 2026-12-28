//! A block freed with the marker in it while nobody watches leaves the marker at its address. The
//! next block there must not be counted for it.

use framebind_test::free_spy::{FreeSpy, watch};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

const MARKER: &str = "a-left-over-marker";

#[test]
fn a_leftover_is_not_counted() {
    for size in [64, 256, 4_096, 65_536] {
        for _ in 0..64 {
            let mut earlier = Vec::with_capacity(size);
            while earlier.len() + MARKER.len() <= size {
                earlier.extend_from_slice(MARKER.as_bytes());
            }
            drop(std::hint::black_box(earlier));
            let ((), freed) = watch(MARKER, || {
                let mut next: Vec<u8> = Vec::with_capacity(size);
                next.push(1);
                drop(std::hint::black_box(next));
            });
            assert_eq!(freed, 0, "{size} bytes, one of them written");
        }
    }
}

#[test]
fn a_marker_that_was_written_is_counted() {
    let ((), freed) = watch(MARKER, || {
        drop(std::hint::black_box(MARKER.as_bytes().to_vec()))
    });
    assert_eq!(freed, 1);
}
