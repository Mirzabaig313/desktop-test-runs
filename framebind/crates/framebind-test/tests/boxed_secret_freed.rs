//! A small secret in a `Box` must stay on the heap, where a wiping allocator reaches it. forge's
//! `heap2stack` pass moves small blocks that do not escape to the stack;
//! `FORGE_OPT_DISABLE=heap2stack` turns it off.
//!
//! The pass runs in optimised builds only, so this test can fail only with `cargo test --release -p
//! framebind-test --test boxed_secret_freed`.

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
