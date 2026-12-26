//! [`Env::reduce_motion`] as the effective value: the app's choice
//! ([`Env::reduce_motion_override`]) wins over the platform's setting
//! ([`Env::system_reduce_motion`], written by [`App::set_reduce_motion`]), as the theme's
//! override does for `dark`.

use std::cell::Cell;
use std::rc::Rc;

use super::{CARD, FRAME_NS, PAGE, filled, painter};
use crate::{App, BuildCx, Env};

/// A first frame drawn and a root whose visual follows the effective value; the count of
/// the visual's runs and the env are returned.
fn app_following_reduce_motion() -> (App, Env, Rc<Cell<u32>>) {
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
                filled(if env.reduce_motion.get() { CARD } else { PAGE })
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(FRAME_NS).is_some(), "the first frame");
    (app, made.get().expect("built"), runs)
}

fn effective(app: &mut App, env: Env) -> bool {
    app.update(|| env.reduce_motion.get_untracked())
}

fn set_override(app: &mut App, env: Env, value: Option<bool>) {
    app.update(|| env.reduce_motion_override.set(value));
}

#[test]
fn starts_off_and_following_the_system() {
    let (mut app, env, _) = app_following_reduce_motion();
    assert!(!effective(&mut app, env));
    assert!(!app.update(|| env.system_reduce_motion.get_untracked()));
    assert_eq!(
        app.update(|| env.reduce_motion_override.get_untracked()),
        None
    );
}

#[test]
fn override_wins_over_the_system_setting() {
    let (mut app, env, _) = app_following_reduce_motion();
    app.set_reduce_motion(true);
    set_override(&mut app, env, Some(false));
    assert!(!effective(&mut app, env), "the app turned it off");
    app.set_reduce_motion(false);
    set_override(&mut app, env, Some(true));
    assert!(effective(&mut app, env), "the app turned it on");
}

#[test]
fn none_override_follows_the_system() {
    let (mut app, env, _) = app_following_reduce_motion();
    app.set_reduce_motion(true);
    set_override(&mut app, env, Some(false));
    set_override(&mut app, env, None);
    assert!(effective(&mut app, env), "cleared: the system's true");
    app.set_reduce_motion(false);
    assert!(!effective(&mut app, env), "and then its false");
}

#[test]
fn system_change_keeps_an_override() {
    let (mut app, env, _) = app_following_reduce_motion();
    set_override(&mut app, env, Some(true));
    app.set_reduce_motion(true);
    app.set_reduce_motion(false);
    assert!(effective(&mut app, env), "on, whatever the system says");
    set_override(&mut app, env, Some(false));
    app.set_reduce_motion(true);
    assert!(!effective(&mut app, env), "off, whatever the system says");
}

#[test]
fn set_reduce_motion_writes_the_system_value() {
    let (mut app, env, _) = app_following_reduce_motion();
    app.set_reduce_motion(true);
    assert!(app.update(|| env.system_reduce_motion.get_untracked()));
    assert!(
        effective(&mut app, env),
        "no override: the effective value too"
    );
    app.set_reduce_motion(false);
    assert!(!app.update(|| env.system_reduce_motion.get_untracked()));
}

#[test]
fn a_change_asks_one_frame_and_then_none() {
    let (mut app, env, runs) = app_following_reduce_motion();
    let before = runs.get();
    set_override(&mut app, env, Some(true));
    assert!(app.frame(FRAME_NS).is_some(), "a change repaints");
    assert_eq!(runs.get(), before + 1, "what reads it ran once");
    assert!(app.frame(FRAME_NS).is_none(), "then nothing is asked");
    assert_eq!(app.next_deadline_ns(), None);
}

#[test]
fn equal_writes_ask_for_no_frame() {
    let (mut app, env, runs) = app_following_reduce_motion();
    app.set_reduce_motion(true);
    assert!(app.frame(FRAME_NS).is_some(), "the change repaints");
    let settled = runs.get();
    app.set_reduce_motion(true);
    set_override(&mut app, env, Some(true));
    app.set_reduce_motion(false);
    set_override(&mut app, env, Some(true));
    assert_eq!(runs.get(), settled, "the effective value stayed on");
    assert!(app.frame(FRAME_NS).is_none(), "and nothing is asked");
}
