//! [`Env::window_size`]: the window in dp, written by [`App::set_viewport`] only when it
//! changes, and its [`WidthClass`].

use std::cell::Cell;
use std::rc::Rc;

use super::{painter, slot, take};
use crate::{
    App, BuildCx, Env, MIN_EXPANDED_WIDTH_DP, MIN_EXTRA_LARGE_WIDTH_DP, MIN_LARGE_WIDTH_DP,
    MIN_MEDIUM_WIDTH_DP, WidthClass, WindowSize, effect,
};

/// An app whose root counts how often an effect that reads the window size runs, and what
/// the first build read.
fn app() -> (App, Env, Rc<Cell<u32>>, WindowSize) {
    let made = slot::<Env>();
    let first = slot::<WindowSize>();
    let runs = Rc::new(Cell::new(0));
    let (m, f, r) = (made.clone(), first.clone(), Rc::clone(&runs));
    let app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            f.set(Some(env.window_size.get_untracked()));
            let runs = Rc::clone(&r);
            effect(move || {
                env.window_size.with(|_| ());
                runs.set(runs.get() + 1);
            });
            m.set(Some(env));
            cx.element()
        }
    });
    (app, take(&made), runs, take(&first))
}

fn size(app: &mut App, env: Env) -> WindowSize {
    app.update(|| env.window_size.get_untracked())
}

#[test]
fn window_size_follows_set_viewport() {
    let (mut app, env, _, first) = app();
    assert_eq!(first, WindowSize::new(0.0, 0.0), "the first build reads 0");
    app.set_viewport(800, 400, 2.0);
    assert_eq!(size(&mut app, env), WindowSize::new(400.0, 200.0));
    // Only the scale changes: the window in dp does too.
    app.set_viewport(800, 400, 4.0);
    assert_eq!(size(&mut app, env), WindowSize::new(200.0, 100.0));
    app.set_viewport(1000, 400, 4.0);
    assert_eq!(size(&mut app, env), WindowSize::new(250.0, 100.0));
}

#[test]
fn equal_viewport_writes_no_window_size() {
    let (mut app, env, runs, _) = app();
    app.set_viewport(800, 400, 2.0);
    let after_first = runs.get();
    assert!(after_first >= 2, "the effect ran at build and on the write");
    app.set_viewport(800, 400, 2.0);
    app.set_viewport(800, 400, 2.0);
    assert_eq!(runs.get(), after_first, "an equal viewport writes nothing");
    app.set_viewport(800, 401, 2.0);
    assert_eq!(runs.get(), after_first + 1, "a changed height does");
    assert_eq!(size(&mut app, env).height, 200.5);
}

/// The class of a window `width` dp wide.
fn class(width: f32) -> WidthClass {
    WindowSize::new(width, 800.0).width_class()
}

#[test]
fn width_classes_split_at_material_edges() {
    assert_eq!(
        (
            MIN_MEDIUM_WIDTH_DP,
            MIN_EXPANDED_WIDTH_DP,
            MIN_LARGE_WIDTH_DP,
            MIN_EXTRA_LARGE_WIDTH_DP
        ),
        (600.0, 840.0, 1200.0, 1600.0),
        "Material 3's window size classes"
    );
    let edges = [
        (0.0, WidthClass::Compact),
        (599.9, WidthClass::Compact),
        (600.0, WidthClass::Medium),
        (839.9, WidthClass::Medium),
        (840.0, WidthClass::Expanded),
        (1199.9, WidthClass::Expanded),
        (1200.0, WidthClass::Large),
        (1599.9, WidthClass::Large),
        (1600.0, WidthClass::ExtraLarge),
        (100_000.0, WidthClass::ExtraLarge),
    ];
    for (width, expected) in edges {
        assert_eq!(class(width), expected, "{width} dp");
    }
}

#[test]
fn a_nan_width_is_compact() {
    assert_eq!(class(f32::NAN), WidthClass::Compact);
    assert_eq!(class(-700.0), WidthClass::Compact);
    assert_eq!(class(f32::NEG_INFINITY), WidthClass::Compact);
    assert_eq!(WindowSize::default().width_class(), WidthClass::Compact);
}
