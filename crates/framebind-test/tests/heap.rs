//! The counting allocator, installed as this test binary's global allocator. It is its
//! own binary: a binary holds one global allocator, and the harness's other tests run on the
//! system's.

use std::hint::black_box;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use framebind_core::{BuildCx, Dimension, LayoutStyle, PaintRect, Rgba};
use framebind_test::heap::{CountingAllocator, MUTEX_BOX_OPS, count, is_installed};
use framebind_test::{FRAME_NS, TestApp};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// A screen with one filled box, which does nothing between frames.
fn quiet_app() -> TestApp {
    TestApp::new(|| {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let canvas = cx.canvas(
                LayoutStyle {
                    width: Dimension::Dp(100.0),
                    height: Dimension::Dp(50.0),
                    ..LayoutStyle::default()
                },
                |p| {
                    let (w, h) = p.size();
                    p.fill_rect(PaintRect::new(0.0, 0.0, w, h), [0.0; 4], Rgba(0, 0, 0, 255));
                },
            );
            cx.set_children(root, &[canvas]);
            root
        }
    })
}

/// A screen whose canvas allocates in its paint callback, as a callback that builds a `Vec` or
/// a `String` every paint would.
fn allocating_app() -> TestApp {
    TestApp::new(|| {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let canvas = cx.canvas(
                LayoutStyle {
                    width: Dimension::Dp(100.0),
                    height: Dimension::Dp(50.0),
                    ..LayoutStyle::default()
                },
                |_| {
                    black_box(Vec::<u8>::with_capacity(8));
                },
            );
            cx.set_children(root, &[canvas]);
            root
        }
    })
}

/// The constant the exact counts of other tests are built with, measured on the system the test
/// runs on: a `Mutex` costs it at its first lock, nothing at the next, and again at its drop.
#[test]
fn a_mutex_costs_its_box() {
    let (mutex, made) = count(|| Mutex::new(0_u32));
    let lock = || {
        drop(black_box(
            mutex.lock().unwrap_or_else(PoisonError::into_inner),
        ))
    };
    let ((), first) = count(lock);
    let ((), second) = count(lock);
    let ((), dropped) = count(move || {
        let _ends_here = mutex;
    });
    assert_eq!(
        [made, first, second, dropped],
        [0, MUTEX_BOX_OPS, 0, MUTEX_BOX_OPS]
    );
}

#[test]
fn the_allocator_knows_it_is_installed() {
    black_box(Box::new(1_u8));
    assert!(is_installed());
}

#[test]
fn a_vec_with_capacity_counts_one() {
    let (v, ops) = count(|| Vec::<u8>::with_capacity(1));
    assert_eq!(ops, 1);
    assert_eq!(v.capacity(), 1);
}

#[test]
fn a_zeroed_allocation_counts_one() {
    let (v, ops) = count(|| vec![0_u8; 16]);
    assert_eq!(ops, 1);
    assert_eq!(v.len(), 16);
}

#[test]
fn a_free_counts_one() {
    let v = black_box(Vec::<u8>::with_capacity(8));
    let ((), ops) = count(|| drop(v));
    assert_eq!(ops, 1);
}

#[test]
fn a_growing_vec_counts_its_reallocation() {
    let mut v = Vec::<u8>::with_capacity(1);
    v.push(1);
    let ((), ops) = count(|| v.extend([0_u8; 64]));
    assert_eq!(ops, 1, "one realloc");
}

#[test]
fn nothing_to_do_counts_nothing() {
    let (n, ops) = count(|| black_box(2 + 2));
    assert_eq!((n, ops), (4, 0));
}

/// How far the other thread's allocations get: 0 before it starts, 1 to let it allocate, 2 when
/// it is done.
static STAGE: AtomicU32 = AtomicU32::new(0);

/// Yields until `STAGE` reaches `stage`, a bounded number of times (a hang guard, not a wait on
/// a clock). Atomics and yields allocate nothing, which a lock or a channel may on first use.
fn wait_for_stage(stage: u32) {
    for _ in 0..100_000_000_u32 {
        if STAGE.load(Ordering::Acquire) >= stage {
            return;
        }
        std::thread::yield_now();
    }
    panic!("the other thread never reached stage {stage}");
}

#[test]
fn counting_is_per_thread() {
    let worker = std::thread::spawn(|| {
        wait_for_stage(1);
        for _ in 0..100 {
            black_box(Box::new(1_u8));
        }
        STAGE.store(2, Ordering::Release);
    });
    // The worker allocates 100 times while this thread's window is open.
    let ((), ops) = count(|| {
        STAGE.store(1, Ordering::Release);
        wait_for_stage(2);
    });
    worker.join().expect("the worker ends");
    assert_eq!(ops, 0, "only this thread's operations count");
}

#[test]
fn a_steady_frame_counts_nothing() {
    let mut app = quiet_app();
    // Each repainted frame goes through `TestApp::frame`, which hands the old scene back to
    // the app, so the measured frame is built in a kept scene, as a host's is.
    for _ in 0..3 {
        app.app_mut().repaint_all();
        assert!(app.frame(), "the repainted frame is drawn");
    }
    app.app_mut().repaint_all();
    let now = app.now_ns() + FRAME_NS;
    let (drawn, ops) = count(|| app.app_mut().frame(now));
    assert!(drawn.is_some(), "the frame was drawn");
    assert_eq!(ops, 0, "a steady frame makes no heap operation");
}

#[test]
fn assert_steady_passes_on_a_quiet_screen() {
    quiet_app().assert_steady();
}

#[test]
#[should_panic(expected = "heap operations")]
fn a_canvas_allocating_every_paint_is_not_steady() {
    allocating_app().assert_steady();
}

#[test]
fn the_allocating_callback_counts_at_least_one() {
    let mut app = allocating_app();
    app.frames(2);
    app.app_mut().repaint_all();
    let now = app.now_ns() + FRAME_NS;
    let (_, ops) = count(|| app.app_mut().frame(now));
    assert!(ops >= 1, "the paint callback's Vec was counted: {ops}");
}

#[test]
#[should_panic(expected = "heap::count calls do not nest")]
fn a_nested_count_panics() {
    count(|| count(|| ()));
}

#[test]
#[should_panic(expected = "heap::count calls do not nest")]
fn a_count_around_assert_steady_panics() {
    let mut app = quiet_app();
    count(|| app.assert_steady());
}

#[test]
fn a_panic_in_count_leaves_no_count_running() {
    let caught = std::panic::catch_unwind(|| count(|| panic!("inside the count")));
    assert!(caught.is_err());
    let (v, ops) = count(|| Vec::<u8>::with_capacity(1));
    assert_eq!((v.capacity(), ops), (1, 1), "the next count starts clean");
}

#[test]
fn taking_the_counts_allocates_nothing() {
    let app = quiet_app();
    let (_, ops) = count(|| app.counts());
    assert_eq!(ops, 0);
}
