//! The heap operations of the app's glass level choice (rule 11): a write of the override that
//! changes the level runs the effect that keeps it, which writes the level and so runs again
//! (it reads the level too), and reruns what reads it: the runtime's cost for those three runs.
//! A write that leaves the level as it is runs only the keeping effect. The counting allocator
//! is this binary's global allocator, so it is its own test binary.

use framebind_core::{BuildCx, Env, GlassLevel, effect};
use framebind_test::TestApp;
use framebind_test::heap::{self, CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The heap operations of an override write that changes the level: none. The two
/// `Signal::set`s (the override's and the level's, which the keeping effect writes) reuse their
/// boxes, and the three effect runs (the keeping effect, the keeping effect again after its own
/// write, since it reads the level tracked, and one effect that reads it) touch no heap
/// (`docs/architecture.md` §8; the reduce-motion override pays the same; 24 before 2026-12-17,
/// then 4 before 2026-12-18; pinned so a change shows).
const LEVEL_CHANGE_OPS: u64 = 0;

/// The heap operations of an override write that leaves the level as it is: none (the
/// override's `Signal::set` reuses its box). The keeping effect runs once and writes nothing, so
/// nothing that reads the level reruns (measured 2026-12-18).
const EQUAL_WRITE_OPS: u64 = 0;

/// A window with one effect that reads the level, drawn and at rest.
fn window() -> (TestApp, Env) {
    let made: std::rc::Rc<std::cell::Cell<Option<Env>>> = std::rc::Rc::default();
    let out = std::rc::Rc::clone(&made);
    let app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            effect(move || env.glass_level.with(|_| ()));
            out.set(Some(env));
            cx.element()
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    (app, made.take().expect("built"))
}

#[test]
fn level_change_costs_its_pinned_count() {
    let (mut app, env) = window();
    let (clear, tinted) = (Some(GlassLevel::CLEAR), Some(GlassLevel::TINTED));
    // Warm: the first changes set up what a write uses.
    app.update(|| env.glass_level_override.set(tinted));
    app.update(|| env.glass_level_override.set(clear));
    let (_, to_tinted) = count(|| app.update(|| env.glass_level_override.set(tinted)));
    let (_, to_clear) = count(|| app.update(|| env.glass_level_override.set(clear)));
    assert_eq!((to_tinted, to_clear), (LEVEL_CHANGE_OPS, LEVEL_CHANGE_OPS));
}

#[test]
fn equal_write_reruns_only_the_keeper() {
    let (mut app, env) = window();
    let default = Some(GlassLevel::DEFAULT);
    // Warm, as above, ending on the default level with no override.
    app.update(|| env.glass_level_override.set(Some(GlassLevel::TINTED)));
    app.update(|| env.glass_level_override.set(None));
    let (_, ops) = count(|| app.update(|| env.glass_level_override.set(default)));
    assert_eq!(
        ops, EQUAL_WRITE_OPS,
        "the level stayed: only the keeper reran"
    );
}
