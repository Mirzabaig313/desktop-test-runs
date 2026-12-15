//! The snackbar's texts take a `TextValue`: a closure is read once, when the snackbar shows,
//! and is not followed while the bar is up.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::testing::AppCounts;
use framebind_core::{Signal, effect, signal};

use super::accessibility::{labelled, tree};
use super::snackbar::{shows, snackbar_app};
use super::{FRAME, MS};
use crate::{show_snackbar, snackbar};

/// A message closure that counts its reads and gives the text `word` holds.
fn counted(reads: &Rc<Cell<u32>>, word: Signal<&'static str>) -> impl Fn() -> String + 'static {
    let reads = Rc::clone(reads);
    move || {
        reads.set(reads.get() + 1);
        word.get().to_owned()
    }
}

#[test]
fn a_closure_message_is_read_once() {
    let (mut app, _) = snackbar_app(1.0);
    app.set_accessibility_active(true);
    let reads = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signal<&'static str>>>> = Rc::default();
    let (r, put) = (Rc::clone(&reads), Rc::clone(&slot));
    app.update(move || {
        let word = signal("Saved");
        put.set(Some(word));
        show_snackbar(counted(&r, word));
    });
    assert_eq!(
        reads.get(),
        1,
        "read when it showed, for the bar and the announcement"
    );
    assert_eq!(
        AppCounts::of(&app).pending_announcements,
        1,
        "announced as it shows"
    );
    app.frame(0).expect("it shows");
    app.frame(FRAME);
    assert!(shows(&mut app, "Saved"));

    let word = slot.get().expect("set above");
    app.update(move || word.set("Changed"));
    app.frame(2 * FRAME);
    app.frame(1_000 * MS);
    assert!(shows(&mut app, "Saved"), "the bar keeps the text it showed");
    assert!(
        !shows(&mut app, "Changed"),
        "and does not follow the signal"
    );
    assert_eq!(reads.get(), 1, "read once");
}

#[test]
fn a_snackbar_not_shown_reads_nothing() {
    let (mut app, _) = snackbar_app(1.0);
    let reads = Rc::new(Cell::new(0));
    let r = Rc::clone(&reads);
    app.update(move || {
        let word = signal("Saved");
        let _unshown = snackbar(counted(&r, word));
    });
    assert_eq!(reads.get(), 0);
}

#[test]
fn showing_in_an_effect_subscribes_nothing() {
    let (mut app, _) = snackbar_app(1.0);
    let reads = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signal<&'static str>>>> = Rc::default();
    let (r, put) = (Rc::clone(&reads), Rc::clone(&slot));
    app.update(move || {
        let word = signal("Saved");
        put.set(Some(word));
        effect(move || show_snackbar(counted(&r, word)));
    });
    assert_eq!(reads.get(), 1);
    let word = slot.get().expect("set above");
    app.update(move || word.set("Changed"));
    app.frame(FRAME);
    assert_eq!(
        reads.get(),
        1,
        "the effect did not read the signal, so it did not rerun"
    );
}

#[test]
fn an_owned_message_shows() {
    let (mut app, _) = snackbar_app(1.0);
    app.update(|| show_snackbar(String::from("Owned")));
    app.frame(0).expect("it shows");
    assert!(shows(&mut app, "Owned"));
}

#[test]
fn a_closure_button_label_is_read_once() {
    let (mut app, _) = snackbar_app(1.0);
    let reads = Rc::new(Cell::new(0));
    let slot: Rc<Cell<Option<Signal<&'static str>>>> = Rc::default();
    let (r, put) = (Rc::clone(&reads), Rc::clone(&slot));
    app.update(move || {
        let word = signal("Undo");
        put.set(Some(word));
        let unshown = snackbar("Deleted").button(counted(&r, word), || {});
        assert_eq!(r.get(), 0, "not read before it shows");
        unshown.show();
    });
    assert_eq!(reads.get(), 1, "read when it showed");
    app.frame(0).expect("it shows");
    let u = tree(&mut app);
    labelled(&u, Role::Button, "Undo");

    let word = slot.get().expect("set above");
    app.update(move || word.set("Redo"));
    app.frame(2 * FRAME);
    let u = tree(&mut app);
    labelled(&u, Role::Button, "Undo");
    assert!(
        u.nodes.iter().all(|(_, n)| n.label() != Some("Redo")),
        "the label does not follow the signal"
    );
    assert_eq!(reads.get(), 1, "read once");
}

#[test]
fn an_owned_button_label_shows() {
    let (mut app, _) = snackbar_app(1.0);
    app.update(|| {
        snackbar("Deleted")
            .button(String::from("Owned"), || {})
            .show();
    });
    app.frame(0).expect("it shows");
    labelled(&tree(&mut app), Role::Button, "Owned");
}
