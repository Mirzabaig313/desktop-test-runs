//! [`Env::lifecycle`]: `Background` while the app is not in the foreground, else `Active` or
//! `Inactive` by the last [`App::set_active`]; the background wipe of
//! [`App::set_foreground`] stays as it was.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use super::{FRAME_NS, painter, slot, take};
use crate::element::wipes;
use crate::testing::AppCounts;
use crate::{App, BuildCx, Env, Lifecycle, Urgency, announce, effect, open_url, share_text};

/// An app whose root counts how often an effect that reads the lifecycle runs.
fn app() -> (App, Env, Rc<Cell<u32>>) {
    let made = slot::<Env>();
    let runs = Rc::new(Cell::new(0));
    let (m, r) = (made.clone(), Rc::clone(&runs));
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let env = cx.env();
            effect(move || {
                env.lifecycle.with(|_| ());
                r.set(r.get() + 1);
            });
            m.set(Some(env));
            let root = cx.element();
            cx.on_tap(root, || {});
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    drop(app.frame(FRAME_NS));
    (app, take(&made), runs)
}

fn lifecycle(app: &mut App, env: Env) -> Lifecycle {
    app.update(|| env.lifecycle.get_untracked())
}

#[test]
fn lifecycle_follows_foreground_and_active() {
    let (mut app, env, runs) = app();
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Active, "at start");
    assert_eq!(runs.get(), 1);
    // An equal state writes nothing, so nothing runs and no frame is wanted.
    app.set_active(true);
    assert_eq!(runs.get(), 1);
    assert!(app.frame(2 * FRAME_NS).is_none());
    app.set_active(false);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Inactive);
    assert_eq!(runs.get(), 2);
    app.set_active(true);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Active);
    app.set_foreground(false);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Background);
    app.set_foreground(true);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Active);
    // Back from the background as the last `set_active` left it.
    app.set_active(false);
    app.set_foreground(false);
    app.set_foreground(true);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Inactive);
    let before = runs.get();
    app.set_foreground(true);
    assert_eq!(
        runs.get(),
        before,
        "an equal foreground writes no lifecycle"
    );
}

#[test]
fn background_wins_over_active() {
    let (mut app, env, _) = app();
    app.set_foreground(false);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Background);
    app.set_active(true);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Background);
    app.set_active(false);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Background);
    // The last `set_active` made in the background decides the state on return.
    app.set_active(true);
    app.set_foreground(true);
    assert_eq!(lifecycle(&mut app, env), Lifecycle::Active);
}

/// An app with a service active, one announcement shown and one waiting, and a link and a
/// share queued for the host.
fn busy_app() -> App {
    let (mut app, _, _) = app();
    assert!(app.take_accessibility_change());
    drop(app.accessibility_tree());
    app.set_accessibility_active(true);
    app.update(|| announce("shown", Urgency::Polite));
    drop(app.accessibility_tree());
    app.update(|| {
        announce("waiting", Urgency::Polite);
        open_url("https://example.org").expect("a good link");
        share_text("x").expect("a good text");
    });
    app
}

#[test]
fn the_background_wipe_is_unchanged() {
    // `set_active(false)` alone drops nothing.
    let mut inactive = busy_app();
    let (counts, before) = (AppCounts::of(&inactive), wipes());
    inactive.set_active(false);
    assert_eq!(AppCounts::of(&inactive), counts);
    assert_eq!(counts.pending_announcements, 1);
    assert_eq!(wipes(), before, "nothing wiped");
    let mut kept = busy_app();
    kept.set_active(false);
    assert_eq!(kept.take_requests().len(), 2, "the link and the share kept");

    // Going to the background wipes the same with the lifecycle as without.
    let mut plain = busy_app();
    let before = wipes();
    plain.set_foreground(false);
    let plain_wipes = wipes() - before;
    let before = wipes();
    inactive.set_foreground(false);
    let inactive_wipes = wipes() - before;
    assert!(plain_wipes >= 2, "both announcements wiped");
    assert_eq!(inactive_wipes, plain_wipes);
    assert_eq!(AppCounts::of(&inactive), AppCounts::of(&plain));
    assert_eq!(AppCounts::of(&inactive).pending_announcements, 0);
    assert_eq!(inactive.take_requests(), []);
    assert_eq!(plain.take_requests(), []);
}

/// An effect that panics as the app leaves the screen, its auto-lock for example, keeps no
/// link waiting: it is dropped, wiped, before the panic goes on.
#[test]
fn a_panic_on_the_way_out_still_drops_what_waits() {
    let (mut app, env, _) = app();
    app.update(|| {
        effect(move || assert!(env.foreground.get(), "the app's own panic"));
        open_url("https://example.org").expect("a good link");
    });
    let left = catch_unwind(AssertUnwindSafe(|| app.set_foreground(false)));
    assert!(left.is_err(), "the panic goes on");
    assert_eq!(app.take_requests(), []);
}
