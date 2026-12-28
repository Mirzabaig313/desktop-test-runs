//! A read of an `app_local` after the first touches no heap.

use super::*;
use crate::test_support::heap;
use framebind_core::app_local;

#[derive(Default)]
struct First(Cell<u32>);

#[derive(Default)]
struct Second;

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

#[test]
fn the_first_app_local_read_allocates() {
    let mut host = plain_host();
    let ops = host.core.app.update(|| {
        app_local::<First>().0.set(1);
        // One `Rc`. A core extension that fills the list of values would add the list's growth.
        heap::ops_here(|| {
            let _ = app_local::<Second>();
        })
    });
    assert_eq!(ops, 1, "one `Rc` for the value");
}
