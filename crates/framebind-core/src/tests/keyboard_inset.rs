//! The soft keyboard's inset the host sets: where it starts, that a change reaches a binding once
//! without a rebuild, that an equal value writes nothing and asks for no frame, that a bad value
//! counts as no keyboard, and that it is its own value beside the safe area.

use std::cell::Cell;
use std::rc::Rc;

use framebind_layout::Edges;

use super::FRAME_NS;
use super::density::app_following;
use crate::Env;

fn keyboard_up(env: Env) -> bool {
    env.keyboard_inset.get() > 0.0
}

fn inset(app: &mut crate::App, env: Env) -> f32 {
    app.update(|| env.keyboard_inset.get_untracked())
}

#[test]
fn keyboard_inset_starts_at_zero() {
    let (mut app, env, _) = app_following(keyboard_up);
    assert_eq!(inset(&mut app, env), 0.0);
}

#[test]
fn keyboard_inset_reaches_a_binding_once() {
    let (mut app, env, runs) = app_following(keyboard_up);
    assert_eq!(runs.get(), 1);
    app.set_keyboard_inset(300.0);
    assert_eq!(inset(&mut app, env), 300.0);
    assert_eq!(runs.get(), 2, "the binding ran once more");
    assert!(app.frame(2 * FRAME_NS).is_some(), "and a frame is wanted");
    assert_eq!(runs.get(), 2, "the frame did not run it again");
    app.set_keyboard_inset(0.0);
    assert_eq!(runs.get(), 3, "the keyboard went");
    assert!(app.frame(3 * FRAME_NS).is_some());
}

#[test]
fn keyboard_inset_change_builds_nothing_again() {
    let builds = Rc::new(Cell::new(0));
    let runs = Rc::new(Cell::new(0));
    let (b, r) = (Rc::clone(&builds), Rc::clone(&runs));
    let mut app = crate::App::new(super::painter(), move || {
        b.set(b.get() + 1);
        move |cx: &mut crate::BuildCx| {
            let env = cx.env();
            let root = cx.element();
            let r = Rc::clone(&r);
            cx.bind_layout(root, move || {
                r.set(r.get() + 1);
                crate::LayoutStyle {
                    padding: Edges {
                        bottom: env.keyboard_inset.get(),
                        ..Edges::ZERO
                    },
                    ..crate::LayoutStyle::default()
                }
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(FRAME_NS).is_some(), "the first frame");
    let elements = crate::testing::AppCounts::of(&app).live_elements;
    app.set_keyboard_inset(280.0);
    app.set_keyboard_inset(310.0);
    assert_eq!(builds.get(), 1, "the root is built once");
    assert_eq!(runs.get(), 3, "the layout followed each change");
    assert_eq!(
        crate::testing::AppCounts::of(&app).live_elements,
        elements,
        "no element made"
    );
    assert!(
        app.frame(2 * FRAME_NS).is_some(),
        "the box is laid out again"
    );
}

#[test]
fn equal_keyboard_inset_wants_no_frame() {
    let (mut app, _, runs) = app_following(keyboard_up);
    app.set_keyboard_inset(0.0);
    assert_eq!(runs.get(), 1, "the start value writes nothing");
    assert!(app.frame(2 * FRAME_NS).is_none(), "and asks for no frame");
    app.set_keyboard_inset(300.0);
    assert!(app.frame(3 * FRAME_NS).is_some());
    app.set_keyboard_inset(300.0);
    assert_eq!(runs.get(), 2, "the same value again writes nothing");
    assert!(app.frame(4 * FRAME_NS).is_none(), "and asks for no frame");
}

#[test]
fn bad_keyboard_insets_count_as_none() {
    let (mut app, env, _) = app_following(keyboard_up);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -4.0, -0.5] {
        app.set_keyboard_inset(300.0);
        app.set_keyboard_inset(bad);
        assert_eq!(inset(&mut app, env), 0.0, "{bad} counts as no keyboard");
    }
    // A finite value that is not negative is kept as it is.
    app.set_keyboard_inset(0.25);
    assert_eq!(inset(&mut app, env), 0.25);
}

#[test]
fn keyboard_inset_leaves_the_safe_area_alone() {
    let (mut app, env, _) = app_following(keyboard_up);
    let area = Edges {
        top: 24.0,
        bottom: 300.0,
        ..Edges::ZERO
    };
    app.set_safe_area(area);
    app.set_keyboard_inset(276.0);
    let (got_area, got_inset) = app.update(|| {
        (
            env.safe_area.get_untracked(),
            env.keyboard_inset.get_untracked(),
        )
    });
    assert_eq!(got_area, area, "the safe area still holds the keyboard");
    assert_eq!(got_inset, 276.0);
    app.set_safe_area(Edges::ZERO);
    assert_eq!(inset(&mut app, env), 276.0, "each is set on its own");
}
