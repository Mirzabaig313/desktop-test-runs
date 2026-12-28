//! [`Env::glass_level`]: the app's choice ([`Env::glass_level_override`]), or
//! [`GlassLevel::DEFAULT`].

use std::cell::Cell;
use std::rc::Rc;

use super::FRAME_NS;
use super::density::app_following;
use crate::{App, Env, GlassLevel};

fn app_following_glass_level() -> (App, Env, Rc<Cell<u32>>) {
    app_following(|env| env.glass_level.get() == GlassLevel::TINTED)
}

fn level(app: &mut App, env: Env) -> GlassLevel {
    app.update(|| env.glass_level.get_untracked())
}

fn set_override(app: &mut App, env: Env, value: Option<GlassLevel>) {
    app.update(|| env.glass_level_override.set(value));
}

#[test]
fn glass_level_starts_at_default() {
    let (mut app, env, _) = app_following_glass_level();
    assert_eq!(level(&mut app, env), GlassLevel::DEFAULT);
    assert_eq!(
        app.update(|| env.glass_level_override.get_untracked()),
        None
    );
}

#[test]
fn override_sets_level_once() {
    let (mut app, env, runs) = app_following_glass_level();
    let before = runs.get();
    set_override(&mut app, env, Some(GlassLevel::TINTED));
    assert_eq!(level(&mut app, env), GlassLevel::TINTED);
    assert!(app.frame(FRAME_NS).is_some(), "a change repaints");
    assert_eq!(runs.get(), before + 1, "what reads it ran once");
    assert!(app.frame(FRAME_NS).is_none(), "then nothing is asked");
    assert_eq!(app.next_deadline_ns(), None);
    set_override(&mut app, env, None);
    assert_eq!(level(&mut app, env), GlassLevel::DEFAULT, "cleared");
}

#[test]
fn equal_override_wants_no_frame() {
    let (mut app, env, runs) = app_following_glass_level();
    let settled = runs.get();
    set_override(&mut app, env, Some(GlassLevel::DEFAULT));
    assert_eq!(level(&mut app, env), GlassLevel::DEFAULT);
    assert_eq!(runs.get(), settled, "the level stayed the default");
    assert!(app.frame(FRAME_NS).is_none(), "and nothing is asked");
}

#[test]
fn direct_level_write_is_undone() {
    let (mut app, env, _) = app_following_glass_level();
    app.update(|| env.glass_level.set(GlassLevel::TINTED));
    assert_eq!(level(&mut app, env), GlassLevel::DEFAULT);
    set_override(&mut app, env, Some(GlassLevel::TINTED));
    app.update(|| env.glass_level.set(GlassLevel::CLEAR));
    assert_eq!(level(&mut app, env), GlassLevel::TINTED);
}

#[test]
fn fraction_round_trips_each_step() {
    for step in 0..=255_u8 {
        let fraction = f32::from(step) / 255.0;
        let level = GlassLevel::from_fraction(fraction);
        assert_eq!(level.fraction(), fraction, "step {step}");
        assert_eq!(GlassLevel::from_fraction(level.fraction()), level);
    }
    assert_eq!(GlassLevel::from_fraction(0.0), GlassLevel::CLEAR);
    assert_eq!(GlassLevel::from_fraction(1.0), GlassLevel::TINTED);
    assert_eq!(GlassLevel::from_fraction(-3.0), GlassLevel::CLEAR);
    assert_eq!(GlassLevel::from_fraction(f32::INFINITY), GlassLevel::TINTED);
    assert_eq!(
        GlassLevel::from_fraction(f32::NEG_INFINITY),
        GlassLevel::CLEAR
    );
    assert_eq!(GlassLevel::from_fraction(-0.0), GlassLevel::CLEAR);
    assert_eq!(GlassLevel::from_fraction(0.5), GlassLevel::DEFAULT);
    // To the nearest step.
    let step_one = GlassLevel::from_fraction(1.0 / 255.0);
    assert_eq!(GlassLevel::from_fraction(0.4999 / 255.0), GlassLevel::CLEAR);
    assert_eq!(GlassLevel::from_fraction(0.5001 / 255.0), step_one);
    assert_ne!(step_one, GlassLevel::CLEAR);
    assert_eq!(GlassLevel::DEFAULT.fraction(), 128.0 / 255.0);
}

#[test]
fn nan_fraction_is_default() {
    assert_eq!(GlassLevel::from_fraction(f32::NAN), GlassLevel::DEFAULT);
    assert_eq!(GlassLevel::from_fraction(-f32::NAN), GlassLevel::DEFAULT);
}
