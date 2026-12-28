//! Focus requests while a modal element is shown. The modal element found in the tree must be the
//! one the paint finds.

use super::{app, bound_field, column, focused, is_start, modal_dialog, sized};
use crate::{BuildCx, ElementId, Semantics};

fn boxed(cx: &mut BuildCx, semantics: fn() -> Semantics) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 40.0));
    cx.bind_semantics(e, semantics);
    e
}

/// A dialog that is closed by hiding it.
fn hidden_modal() -> Semantics {
    Semantics {
        hidden: true,
        ..modal_dialog()
    }
}

fn hidden() -> Semantics {
    Semantics {
        hidden: true,
        ..Semantics::default()
    }
}

/// Builds `layout` (the root and the expected modal element), paints it once, and checks that
/// `modal_root` and `modal_in_tree` both name that element.
fn both_name(
    what: &str,
    layout: impl FnOnce(&mut BuildCx) -> (ElementId, Option<ElementId>) + 'static,
) {
    let (app, _, expected) = app(layout);
    let (by_paint, by_tree) = app.modal_by_paint_and_by_tree();
    assert_eq!(by_paint, expected, "{what}: by the paint");
    assert_eq!(by_tree, by_paint, "{what}: by the tree");
}

#[test]
fn the_tree_and_the_paint_agree_on_the_modal() {
    both_name("no modal", |cx| {
        let plain = boxed(cx, Semantics::default);
        (column(cx, &[plain]), None)
    });
    both_name("one modal", |cx| {
        let plain = boxed(cx, Semantics::default);
        let modal = boxed(cx, modal_dialog);
        (column(cx, &[plain, modal]), Some(modal))
    });
    both_name("two, built in tree order", |cx| {
        let first = boxed(cx, modal_dialog);
        let second = boxed(cx, modal_dialog);
        (column(cx, &[first, second]), Some(second))
    });
    both_name("two, built in the other order", |cx| {
        let second = boxed(cx, modal_dialog);
        let first = boxed(cx, modal_dialog);
        (column(cx, &[first, second]), Some(second))
    });
    both_name("the later one hidden", |cx| {
        let shown = boxed(cx, modal_dialog);
        let closed = boxed(cx, hidden_modal);
        (column(cx, &[shown, closed]), Some(shown))
    });
    both_name("the later one inside a hidden parent", |cx| {
        let shown = boxed(cx, modal_dialog);
        let inner = boxed(cx, modal_dialog);
        let parent = column(cx, &[inner]);
        cx.bind_semantics(parent, hidden);
        (column(cx, &[shown, parent]), Some(shown))
    });
    both_name("the earlier one on top", |cx| {
        let lifted = boxed(cx, modal_dialog);
        cx.set_on_top(lifted, true);
        let later = boxed(cx, modal_dialog);
        (column(cx, &[lifted, later]), Some(lifted))
    });
}

#[test]
fn a_field_in_the_older_of_two_modals_is_not_focused() {
    let (mut app, focus, (h_older, newer_field, h_newer)) = app(|cx| {
        let (older_field, h_older) = bound_field(cx, "older");
        let older = column(cx, &[older_field]);
        cx.bind_semantics(older, modal_dialog);
        let (newer_field, h_newer) = bound_field(cx, "newer");
        let newer = column(cx, &[newer_field]);
        cx.bind_semantics(newer, modal_dialog);
        (column(cx, &[older, newer]), (h_older, newer_field, h_newer))
    });
    app.update(|| h_older.focus());
    assert_eq!(focused(&mut app, focus), None, "under the newer dialog");
    assert_eq!(app.take_requests(), []);
    app.update(|| h_newer.focus());
    assert_eq!(focused(&mut app, focus), Some(newer_field));
    let requests = app.take_requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(is_start(&requests[0]));
}

/// No paint happens between the two requests, so the dialog is known only from the tree.
#[test]
fn a_modal_built_by_a_handler_refuses_the_field_behind_and_takes_the_one_inside() {
    let (mut app, focus, (root, behind, h_behind)) = app(|cx| {
        let (behind, h_behind) = bound_field(cx, "behind");
        let root = column(cx, &[behind]);
        (root, (root, behind, h_behind))
    });
    let h_inside = app.with_cx(|cx| {
        let (inside, h_inside) = bound_field(cx, "inside");
        let dialog = column(cx, &[inside]);
        cx.bind_semantics(dialog, modal_dialog);
        cx.set_children(root, &[behind, dialog]);
        h_behind.focus();
        h_inside
    });
    assert_eq!(focused(&mut app, focus), None, "behind the new dialog");
    assert_eq!(app.take_requests(), []);
    app.update(|| h_inside.focus());
    assert!(app.update(|| h_inside.is_focused()));
    let requests = app.take_requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(is_start(&requests[0]));
}
