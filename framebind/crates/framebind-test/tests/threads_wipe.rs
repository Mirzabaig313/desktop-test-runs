//! `free_spy::watch_every_thread` counts what another thread frees, and nothing once it returned. A
//! binary of its own, since it installs the allocator.

use framebind_test::free_spy::{FreeSpy, watch, watch_every_thread};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

fn drop_elsewhere(text: String) {
    let thread = std::thread::spawn(move || drop(text));
    thread.join().expect("the thread ends");
}

#[test]
fn a_block_that_another_thread_frees_is_counted() {
    let marked = || drop_elsewhere(String::from("a threads marker"));
    assert_eq!(
        watch("threads marker", marked).1,
        0,
        "one thread sees its own"
    );
    assert_eq!(watch_every_thread("threads marker", marked).1, 1);
    let wiped = || drop_elsewhere(String::from("a threads marke_"));
    assert_eq!(watch_every_thread("threads marker", wiped).1, 0);
}

#[test]
fn a_panic_ends_the_watch() {
    let panicked = std::panic::catch_unwind(|| {
        watch_every_thread("panic marker", || panic!("a test's own"));
    });
    assert!(panicked.is_err());
    let after = || drop_elsewhere(String::from("a panic marker"));
    assert_eq!(watch_every_thread("another marker", after).1, 0);
}
