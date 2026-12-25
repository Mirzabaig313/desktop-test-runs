//! The heap operations of the app's reduce-motion choice (rule 11): a write of the override
//! that changes the effective value runs the effect that keeps it, which writes the value and
//! so runs again (it reads the value too), and reruns what reads it: the runtime's cost for
//! those three runs; the host's call with the value it has pays
//! nothing. The counting allocator is this binary's global allocator, so it is its own test
//! binary.

use framebind_core::{BuildCx, Env, effect};
use framebind_test::TestApp;
use framebind_test::heap::{self, CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The heap operations of an override write that flips the effective value: none. The two
/// `Signal::set`s (the override's and the effective value's, which the keeping effect writes)
/// reuse their boxes, and the three effect runs (the keeping effect, the keeping effect again
/// after its own write, since it reads the value tracked, and one effect that reads it) touch
/// no heap (`docs/architecture.md` §8; 24 before 2026-12-17, then 4 before 2026-12-18; pinned
/// so a change shows).
const OVERRIDE_CHANGE_OPS: u64 = 0;

/// A window with one effect that reads the effective value, drawn and at rest.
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
    // Warm: the first flips set up what a write uses.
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
