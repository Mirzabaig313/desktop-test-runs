//! The heap operations of `App::set_viewport` with the window size in `Env` (rule 11): a host
//! calls it with the same viewport again and again, and that costs what it cost before the
//! window size existed, none. A changed viewport writes the signal and pays that write. The
//! counting allocator is this binary's global allocator, so it is its own test binary.

use framebind_core::{BuildCx, Env, WindowSize, effect};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::{TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The heap operations of a signal write that reruns one binding: none. The new value takes the
/// old one's place in its box (`Signal::set`), and the write's walk and the binding's rerun
/// touch no heap, as the runtime keeps its lists' room (`reactive_heap.rs`,
/// `docs/architecture.md` §8; 10 before 2026-12-17, then 2, the box, before 2026-12-18).
/// The number `hover_heap.rs` pins for the same kind of write.
const BINDING_WRITE_OPS: u64 = 0;

/// A window that reads its size in an effect, drawn and at rest.
fn window() -> (TestApp, Env) {
    let made: std::rc::Rc<std::cell::Cell<Option<Env>>> = std::rc::Rc::default();
    let out = std::rc::Rc::clone(&made);
    let config = TestAppConfig {
        width_px: 800,
        height_px: 400,
        scale: 2.0,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            effect(move || env.window_size.with(|_| ()));
            out.set(Some(env));
            cx.element()
        }
    });
    assert!(heap::is_installed(), "the counting allocator counts");
    (app, made.take().expect("built"))
}

#[test]
fn equal_viewport_adds_no_heap_operations() {
    let (mut app, env) = window();
    assert_eq!(
        app.update(|| env.window_size.get_untracked()),
        WindowSize::new(400.0, 200.0)
    );
    // Warm: the first calls set up what a call uses.
    app.app_mut().set_viewport(800, 400, 2.0);
    app.app_mut().set_viewport(800, 400, 2.0);
    let (_, ops) = count(|| app.app_mut().set_viewport(800, 400, 2.0));
    assert_eq!(ops, 0, "an equal viewport costs nothing");
}

#[test]
fn changed_viewport_costs_one_binding_write() {
    let (mut app, _) = window();
    app.app_mut().set_viewport(800, 400, 2.0);
    let (_, ops) = count(|| app.app_mut().set_viewport(900, 400, 2.0));
    let (_, again) = count(|| app.app_mut().set_viewport(800, 400, 2.0));
    assert_eq!((ops, again), (BINDING_WRITE_OPS, BINDING_WRITE_OPS));
}
