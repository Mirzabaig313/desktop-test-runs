//! The three overlay traps (no window-level overlay layer, open item O-62) each raise a
//! warning for the host's log when they happen: a dialog built inside a scroll view, a
//! snackbar shown while a dialog is open, and a dialog that opens while another is open (the
//! chained dialog built before its opener, which leaves the focus on nothing).

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{App, Signal, Warning, signal};

use super::{FRAME_NS, app_at};
use crate::{column, dialog, scroll_view, show_snackbar, snackbar_host, spacer, text};

/// The warnings of `kind` drained from `app`, as a count.
pub(super) fn warned(app: &mut App, kind: &str) -> u64 {
    app.take_warnings()
        .into_iter()
        .filter(|w: &Warning| w.kind == kind)
        .map(|w| w.count)
        .sum()
}

#[test]
fn a_dialog_built_in_a_scroll_view_warns() {
    let mut inside = app_at(400, 1.0, || {
        scroll_view((dialog(signal(false), "Inside", spacer()),))
    });
    assert_eq!(warned(&mut inside, "DialogInScrollView"), 1);
    let mut outside = app_at(400, 1.0, || {
        column((
            scroll_view((text("Page"),)),
            dialog(signal(false), "Outside", spacer()),
        ))
    });
    assert_eq!(
        warned(&mut outside, "DialogInScrollView"),
        0,
        "the right place"
    );
}

/// An app with a snackbar host around a dialog, and the dialog's `open` signal.
pub(super) fn host_with_dialog() -> (App, Signal<bool>) {
    let made: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let m = made.clone();
    let app = app_at(400, 1.0, move || {
        let open = signal(false);
        m.set(Some(open));
        snackbar_host(column((text("Screen"), dialog(open, "Confirm", spacer()))))
    });
    (app, made.get().expect("built"))
}

#[test]
fn a_snackbar_shown_while_a_dialog_is_open_warns() {
    let (mut app, open) = host_with_dialog();
    app.update(|| show_snackbar("Saved"));
    app.frame(FRAME_NS);
    assert_eq!(warned(&mut app, "SnackbarUnderDialog"), 0, "no dialog open");
    app.update(move || open.set(true));
    app.frame(2 * FRAME_NS);
    app.update(|| show_snackbar("Saved"));
    app.frame(3 * FRAME_NS);
    assert_eq!(warned(&mut app, "SnackbarUnderDialog"), 1);
    // Closed by the same handler that shows the snackbar, as a dialog's action does.
    app.update(move || {
        open.set(false);
        show_snackbar("Saved");
    });
    app.frame(4 * FRAME_NS);
    assert_eq!(
        warned(&mut app, "SnackbarUnderDialog"),
        0,
        "closed in the same handler"
    );
}

/// An app with dialog A, whose action opens dialog B, built in the given order; A's `open`.
fn chained(b_first: bool) -> (App, Signal<bool>) {
    let made: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let m = made.clone();
    let app = app_at(400, 1.0, move || {
        let (a, b) = (signal(false), signal(false));
        m.set(Some(a));
        let first = dialog(a, "A", spacer()).button("Next", move || b.set(true));
        let second = dialog(b, "B", spacer());
        if b_first {
            column((second, first))
        } else {
            column((first, second))
        }
    });
    (app, made.get().expect("built"))
}

/// Opens A, then runs its action (A closes, B opens), as a tap on "Next" does.
fn open_a_then_b(app: &mut App, a: Signal<bool>) {
    app.update(move || a.set(true));
    app.frame(FRAME_NS);
    let u = crate::tests::accessibility::tree(app);
    let next = crate::tests::accessibility::labelled(&u, accesskit::Role::Button, "Next").0;
    assert!(crate::tests::accessibility::act(
        app,
        next,
        accesskit::Action::Click
    ));
    app.frame(2 * FRAME_NS);
}

#[test]
fn a_chained_dialog_built_after_its_opener_does_not_warn() {
    let (mut app, a) = chained(false);
    open_a_then_b(&mut app, a);
    assert_eq!(warned(&mut app, "DialogOverDialog"), 0);
}

#[test]
fn a_chained_dialog_built_before_its_opener_warns() {
    let (mut app, a) = chained(true);
    open_a_then_b(&mut app, a);
    assert_eq!(warned(&mut app, "DialogOverDialog"), 1);
}

/// A new app on the same UI thread (an activity made again) starts from no open dialog,
/// whatever the app before it left open.
#[test]
fn a_dialog_left_open_by_a_dropped_app_is_not_counted() {
    let (mut old, open) = host_with_dialog();
    old.update(move || open.set(true));
    old.frame(FRAME_NS);
    drop(old);
    let (mut app, _) = host_with_dialog();
    app.update(|| show_snackbar("Saved"));
    app.frame(FRAME_NS);
    assert_eq!(warned(&mut app, "SnackbarUnderDialog"), 0);
}
