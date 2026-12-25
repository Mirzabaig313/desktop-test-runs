//! [`TestAppConfig::first_draws_bounded`]: a test draws all of a page in one frame, or, when it asks
//! for it, over several as on a host.

use framebind_core::{BuildCx, Rgba, Signal, TextStyle, signal};
use framebind_test::{TestApp, TestAppConfig};
use std::cell::Cell;
use std::rc::Rc;

/// Each printable character of the fixture font, so large that they take several frames.
const PX: f32 = 160.0;

/// An app that shows a text, "a" at first, and that text's signal.
fn shown(first_draws_bounded: bool) -> (TestApp, Signal<String>) {
    let made: Rc<Cell<Option<Signal<String>>>> = Rc::default();
    let m = Rc::clone(&made);
    let config = TestAppConfig {
        width_px: 4_000,
        height_px: 4_000,
        first_draws_bounded,
        ..TestAppConfig::default()
    };
    let app = TestApp::from_config(config, move || {
        move |cx: &mut BuildCx| {
            let text = signal("a".to_owned());
            m.set(Some(text));
            let style = || (TextStyle::new(PX), Rgba(0, 0, 0, 255));
            cx.text(move || text.get(), style)
        }
    });
    (app, made.get().expect("built"))
}

/// The frames a page of 95 letters takes, and the app rests after them.
fn frames_of_a_page(first_draws_bounded: bool) -> u32 {
    let (mut app, text) = shown(first_draws_bounded);
    app.update(|| text.set((' '..='~').collect()));
    let mut frames = 0;
    while app.frame() {
        frames += 1;
        // As a host takes them.
        app.app_mut().text_painter_mut().take_uploads();
    }
    assert!(!app.app_mut().text_painter_mut().owes_glyphs());
    app.assert_at_rest();
    frames
}

#[test]
fn a_test_app_bounds_first_draws_when_asked() {
    let whole = frames_of_a_page(false);
    assert_eq!(whole, 1, "unbounded unless a test asks for it");
    let frames = frames_of_a_page(true);
    assert!(frames > 1, "{frames}");
}
