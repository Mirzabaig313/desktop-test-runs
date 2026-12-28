//! The heap operations of a write to the app's reduce-motion choice. An effect in core keeps the
//! effective value up to date from it. That effect also reads the value, so a change runs it twice.

use framebind_core::{BuildCx, Env, effect};
use framebind_test::TestApp;
use framebind_test::heap::{self, CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The writes reuse their signals' boxes, and the effects' reruns touch no heap.
const OVERRIDE_CHANGE_OPS: u64 = 0;

/// A window with one effect that reads the effective value.
fn window() -> (TestApp, Env) {
    let made: std::rc::Rc<std::cell::Cell<Option<Env>>> = std::rc::Rc::default();
    let out = std::rc::Rc::clone(&made);
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            effect(move || env.reduce_motion.with(|_| ()));
            out.set(Some(env));
            cx.element()
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    (app, made.take().expect("built"))
}

#[test]
fn override_write_costs_its_pinned_count() {
    let (mut app, env) = window();
    // The first changes set up what a write uses.
    app.update(|| env.reduce_motion_override.set(Some(true)));
    app.update(|| env.reduce_motion_override.set(Some(false)));
    let (_, on) = count(|| app.update(|| env.reduce_motion_override.set(Some(true))));
    let (_, off) = count(|| app.update(|| env.reduce_motion_override.set(Some(false))));
    assert_eq!((on, off), (OVERRIDE_CHANGE_OPS, OVERRIDE_CHANGE_OPS));
}

#[test]
fn equal_writes_add_no_effective_rerun() {
    let (mut app, env) = window();
    app.update(|| env.reduce_motion_override.set(Some(true)));
    app.app_mut().set_reduce_motion(true);
    app.app_mut().set_reduce_motion(true);
    let (_, ops) = count(|| app.app_mut().set_reduce_motion(true));
    assert_eq!(
        ops, 0,
        "the host's call with the value it has costs nothing"
    );
}
