//! Two `App`s on one UI thread, as two activities of one process on Android: each app's
//! snackbars go to its own host, and neither app sees the other's state.

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{App, BuildCx, View, signal};

use super::overlay_traps::{host_with_dialog, warned};
use super::{FRAME_NS, app_at, painter};
use crate::tests::accessibility::{act, labelled, tree};
use crate::tests::snackbar::shows;
use crate::{button, column, dialog, scroll_view, show_snackbar, snackbar_host, spacer, text};

/// A screen with a button "Show" whose tap shows `message` in a snackbar.
fn screen(message: &'static str) -> impl View {
    column((button("Show").on_tap(move || show_snackbar(message)),))
}

/// Taps `app`'s "Show" button through accessibility, as a user's tap runs its handler.
fn tap_show(app: &mut App) {
    let u = tree(app);
    let show = labelled(&u, accesskit::Role::Button, "Show").0;
    assert!(act(app, show, accesskit::Action::Click));
}

#[test]
fn show_snackbar_from_an_older_app_reaches_its_own_host() {
    let mut older = app_at(400, 1.0, || snackbar_host(screen("A")));
    let mut newer = app_at(400, 1.0, || snackbar_host(column((text("B screen"),))));
    tap_show(&mut older);
    older.frame(FRAME_NS);
    newer.frame(FRAME_NS);
    assert!(shows(&mut older, "A"), "in the older app's own host");
    assert!(!shows(&mut newer, "A"), "not in the other app's");
}

#[test]
fn a_snackbar_from_an_app_without_a_host_shows_in_no_other_app() {
    let mut with_host = app_at(400, 1.0, || snackbar_host(column((text("A screen"),))));
    let mut without = app_at(400, 1.0, || screen("B"));
    with_host.take_warnings();
    without.take_warnings();
    tap_show(&mut without);
    without.frame(FRAME_NS);
    with_host.frame(FRAME_NS);
    let warnings = without.take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].kind, "SnackbarWithoutHost");
    assert!(!shows(&mut with_host, "B"), "not in the other app's host");
}

#[test]
fn a_dialog_in_one_app_raises_no_warning_in_another() {
    let (mut first, open) = host_with_dialog();
    first.update(move || open.set(true));
    first.frame(FRAME_NS);
    let (mut second, _) = host_with_dialog();
    second.update(|| show_snackbar("Saved"));
    second.frame(FRAME_NS);
    assert_eq!(warned(&mut second, "SnackbarUnderDialog"), 0);
    // The check still runs in the app whose dialog is open.
    first.update(|| show_snackbar("Saved"));
    first.frame(2 * FRAME_NS);
    assert_eq!(warned(&mut first, "SnackbarUnderDialog"), 1);
}

#[test]
fn a_dialog_opening_in_one_app_raises_no_dialog_over_dialog_in_another() {
    let (mut first, open_first) = host_with_dialog();
    first.update(move || open_first.set(true));
    first.frame(FRAME_NS);
    let (mut second, open_second) = host_with_dialog();
    second.update(move || open_second.set(true));
    second.frame(FRAME_NS);
    assert_eq!(warned(&mut second, "DialogOverDialog"), 0);
    assert_eq!(warned(&mut first, "DialogOverDialog"), 0);
}

#[test]
fn a_dialog_of_an_app_built_inside_another_apps_scroll_content_raises_no_warning() {
    let built: Rc<RefCell<Option<App>>> = Rc::default();
    let slot = Rc::clone(&built);
    let mut outer = app_at(400, 1.0, move || {
        scroll_view((move |cx: &mut BuildCx| {
            let inner = App::new(painter(), || {
                column((dialog(signal(false), "Inner", spacer()),))
            });
            *slot.borrow_mut() = Some(inner);
            cx.element()
        },))
    });
    let mut inner = built
        .borrow_mut()
        .take()
        .expect("built in the scroll content");
    assert_eq!(warned(&mut inner, "DialogInScrollView"), 0);
    assert_eq!(warned(&mut outer, "DialogInScrollView"), 0);
}
