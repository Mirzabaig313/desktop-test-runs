//! The heap operations of a write to the app's glass level choice. An effect in core keeps the
//! level up to date from it. That effect also reads the level, so a change runs it twice.

use framebind_core::{BuildCx, Env, GlassLevel, effect};
use framebind_test::TestApp;
use framebind_test::heap::{self, CountingAllocator, count};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The writes reuse their signals' boxes, and the effects' reruns touch no heap.
const LEVEL_CHANGE_OPS: u64 = 0;

const EQUAL_WRITE_OPS: u64 = 0;

/// A window with one effect that reads the level.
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
    // The first changes set up what a write uses.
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
    // As above, ending on the default level with no override.
    app.update(|| env.glass_level_override.set(Some(GlassLevel::TINTED)));
    app.update(|| env.glass_level_override.set(None));
    let (_, ops) = count(|| app.update(|| env.glass_level_override.set(default)));
    assert_eq!(
        ops, EQUAL_WRITE_OPS,
        "the level stayed: only the keeper reran"
    );
}
