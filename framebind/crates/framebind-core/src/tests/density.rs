//! The density and the display settings the host sets: where they start, that a change
//! reaches a binding once, and that an equal value writes nothing and asks for no frame.

use std::cell::Cell;
use std::rc::Rc;

use super::{CARD, FRAME_NS, PAGE, filled, painter};
use crate::{App, BuildCx, Density, Env};

/// A first frame drawn and a root whose visual follows `read`; the count of its runs and the
/// env are returned.
pub(super) fn app_following(read: impl Fn(Env) -> bool + 'static) -> (App, Env, Rc<Cell<u32>>) {
    let runs = Rc::new(Cell::new(0));
    let made = Rc::new(Cell::new(None));
    let (r, m) = (Rc::clone(&runs), Rc::clone(&made));
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            m.set(Some(env));
            let root = cx.element();
            cx.bind_visual(root, move || {
                r.set(r.get() + 1);
                filled(if read(env) { CARD } else { PAGE })
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(FRAME_NS).is_some(), "the first frame");
    (app, made.get().expect("built"), runs)
}

fn compact(env: Env) -> bool {
    env.density.get() == Density::Compact
}

#[test]
fn density_starts_as_touch() {
    let (mut app, env, _) = app_following(compact);
    assert_eq!(app.update(|| env.density.get_untracked()), Density::Touch);
    assert_eq!(Density::default(), Density::Touch);
}

#[test]
fn set_density_repaints_a_binding_once() {
    let (mut app, _, runs) = app_following(compact);
    assert_eq!(runs.get(), 1);
    app.set_density(Density::Compact);
    assert_eq!(runs.get(), 2, "the binding ran once more");
    assert!(app.frame(2 * FRAME_NS).is_some(), "and a frame is wanted");
    assert_eq!(runs.get(), 2, "the frame did not run it again");
}

#[test]
fn equal_density_wants_no_frame() {
    let (mut app, _, runs) = app_following(compact);
    app.set_density(Density::Touch);
    assert_eq!(runs.get(), 1, "the same value writes nothing");
    assert!(app.frame(2 * FRAME_NS).is_none(), "and asks for no frame");
}

#[test]
fn display_settings_start_off() {
    let (mut app, env, _) = app_following(compact);
    let (reduce, contrast) = app.update(|| {
        (
            env.reduce_transparency.get_untracked(),
            env.increase_contrast.get_untracked(),
        )
    });
    assert!(!reduce && !contrast);
}

#[test]
fn reduce_transparency_repaints_a_binding_once() {
    let (mut app, _, runs) = app_following(|env| env.reduce_transparency.get());
    app.set_reduce_transparency(true);
    assert_eq!(runs.get(), 2, "the binding ran once more");
    assert!(app.frame(2 * FRAME_NS).is_some(), "and a frame is wanted");
    app.set_reduce_transparency(false);
    assert_eq!(runs.get(), 3);
}

#[test]
fn increase_contrast_repaints_a_binding_once() {
    let (mut app, _, runs) = app_following(|env| env.increase_contrast.get());
    app.set_increase_contrast(true);
    assert_eq!(runs.get(), 2, "the binding ran once more");
    assert!(app.frame(2 * FRAME_NS).is_some(), "and a frame is wanted");
}

#[test]
fn equal_reduce_transparency_wants_no_frame() {
    let (mut app, _, runs) = app_following(|env| env.reduce_transparency.get());
    app.set_reduce_transparency(false);
    assert_eq!(runs.get(), 1, "the same value writes nothing");
    assert!(app.frame(2 * FRAME_NS).is_none(), "and asks for no frame");
}

#[test]
fn equal_contrast_setting_wants_no_frame() {
    let (mut app, _, runs) = app_following(|env| env.increase_contrast.get());
    app.set_increase_contrast(false);
    assert_eq!(runs.get(), 1, "the same value writes nothing");
    assert!(app.frame(2 * FRAME_NS).is_none(), "and asks for no frame");
}

#[test]
fn window_and_blur_start_true() {
    let (mut app, env, _) = app_following(compact);
    let all = app.update(|| {
        (
            env.window_active.get_untracked(),
            env.window_focused.get_untracked(),
            env.backdrop_blur_available.get_untracked(),
        )
    });
    assert_eq!(
        all,
        (true, true, true),
        "a host that says nothing changes nothing"
    );
}

type Read = fn(Env) -> bool;
type Tell = fn(&mut App, bool);

/// Each of the three signals that start true, and the call that sets it.
const START_TRUE: [(Read, Tell); 3] = [
    (|env| env.window_active.get(), App::set_window_active),
    (|env| env.window_focused.get(), App::set_window_focused),
    (
        |env| env.backdrop_blur_available.get(),
        App::set_backdrop_blur_available,
    ),
];

#[test]
fn window_and_blur_repaint_a_binding_once() {
    for (read, tell) in START_TRUE {
        let (mut app, _, runs) = app_following(read);
        tell(&mut app, false);
        assert_eq!(runs.get(), 2, "the binding ran once more");
        assert!(app.frame(2 * FRAME_NS).is_some(), "and a frame is wanted");
        tell(&mut app, true);
        assert_eq!(runs.get(), 3);
    }
}

#[test]
fn equal_window_and_blur_want_no_frame() {
    for (read, tell) in START_TRUE {
        let (mut app, _, runs) = app_following(read);
        tell(&mut app, true);
        assert_eq!(runs.get(), 1, "the same value writes nothing");
        assert!(app.frame(2 * FRAME_NS).is_none(), "and asks for no frame");
    }
}

#[test]
fn the_three_settings_are_independent() {
    let (mut app, env, _) = app_following(compact);
    app.set_density(Density::Compact);
    app.set_increase_contrast(true);
    let (density, reduce, contrast) = app.update(|| {
        (
            env.density.get_untracked(),
            env.reduce_transparency.get_untracked(),
            env.increase_contrast.get_untracked(),
        )
    });
    assert_eq!(density, Density::Compact);
    assert!(!reduce && contrast);
}
