//! A small secret in a `Box` stays on the heap, where the global allocator frees it and
//! `ZeroOnFree` wipes it. forge 0.2.0's `heap2stack` pass moves a read, fixed-size heap block of
//! up to 512 bytes that does not escape into a stack slot and deletes its free, so the allocator
//! never sees it; forge builds turn the pass off with `FORGE_OPT_DISABLE=heap2stack`
//! (`scripts/forge-rustc.sh`, `scripts/forge-test-host.sh`). This test fails on a build that
//! moves the block. The pass runs at forge's optimised levels only, so the release run
//! (`cargo test --release -p framebind-test --test boxed_secret_freed`) is the one that can fail;
//! a debug build passes on every backend. The spy allocator is this binary's global allocator, so
//! the test is its own binary.

use framebind_test::free_spy::{FreeSpy, boxed_secret_frees};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

#[test]
fn a_boxed_secret_is_freed_through_the_allocator() {
    assert_eq!(
        boxed_secret_frees(),
        1,
        "the boxed secret was not freed through the global allocator: the compiler moved it off \
         the heap, so ZeroOnFree never wipes it (a forge build without FORGE_OPT_DISABLE=heap2stack?)"
    );
}
