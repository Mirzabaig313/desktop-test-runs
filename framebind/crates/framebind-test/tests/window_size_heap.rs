//! A host calls `App::set_viewport` with the same viewport again and again, which must cost
//! nothing.

use framebind_core::{BuildCx, Env, WindowSize, effect};
use framebind_test::heap::{self, CountingAllocator, count};
use framebind_test::{TestApp, TestAppConfig};

#[global_allocator]
static HEAP: CountingAllocator = CountingAllocator;

/// The new value takes the old one's box, and the runtime keeps the room of its lists.
const BINDING_WRITE_OPS: u64 = 0;

/// A window with an effect that reads its size.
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
    // The first calls set up what a call uses.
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
