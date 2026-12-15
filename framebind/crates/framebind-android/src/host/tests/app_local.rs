//! `framebind_core::app_local` on the UI thread: a read after the first touches no heap (rule
//! 11), counted exactly with the counting allocator, which this crate's tests install.

use super::*;
use crate::test_support::heap;
use framebind_core::app_local;

#[derive(Default)]
struct First(Cell<u32>);

#[derive(Default)]
struct Second;

/// A host whose app is one plain element.
fn plain_host() -> Host {
    host_with(AppConfig::new(|| |cx: &mut BuildCx| cx.element())).0
}

#[test]
fn an_app_local_read_after_the_first_allocates_nothing() {
    let mut host = plain_host();
    let ops = host.core.app.update(|| {
        app_local::<First>().0.set(1);
        heap::ops_here(|| {
            let _ = app_local::<First>();
        })
    });
    assert_eq!(ops, 0);
}

/// The counter sees this path at all: the first read of a type makes its value, one `Rc`.
#[test]
fn the_first_app_local_read_allocates() {
    let mut host = plain_host();
    let ops = host.core.app.update(|| {
        app_local::<First>().0.set(1);
        // Exactly 1 because the list `App::new` and `First` left still has room: a core
        // extension added later that fills it makes this 2 (the list's growth).
        heap::ops_here(|| {
            let _ = app_local::<Second>();
        })
    });
    assert_eq!(ops, 1, "one `Rc` for the value");
}
