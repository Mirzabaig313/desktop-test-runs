//! The widgets ask for no frame at rest: icon, icon button, dialog and snackbar.

use accesskit::Role;

use super::accessibility::{labelled, tree};
use super::dialog::dialog_app;
use super::snackbar::snackbar_app;
use super::{FRAME, MS, app_at, bounds, label, middle, run_frames, tap};
use crate::{GridColumns, grid, scroll_view, text, virtual_grid, virtual_list};
use crate::{column, icon, icon_button, icons, show_snackbar};

/// Rule 6 at rest: an icon and an icon button (also after a press), an open dialog and a
/// showing snackbar ask for no frame between frames; the snackbar waits only on its 4 s timer.
#[test]
fn the_widgets_ask_for_nothing_at_rest() {
    let mut app = app_at(400, 1.0, || {
        column((
            icon(icons::STAR),
            icon_button(icons::PLUS, label("Add")).on_tap(|| {}),
        ))
    });
    assert!(app.frame(FRAME).is_none(), "icon and icon button at rest");
    assert_eq!(app.next_deadline_ns(), None);
    let u = tree(&mut app);
    let (x, y) = middle(bounds(&u, labelled(&u, Role::Button, "Add").0));
    tap(&mut app, x, y);
    let mut ns = FRAME;
    let (drawn, _) = run_frames(&mut app, &mut ns, 10);
    assert!(drawn <= 2, "a press repaints, then rests: {drawn}");
    assert!(app.frame(ns + FRAME).is_none());
    assert_eq!(app.next_deadline_ns(), None);

    let (mut app, d) = dialog_app(true, 400);
    app.update(|| d.open.set(true));
    let mut ns = 0;
    let (drawn, _) = run_frames(&mut app, &mut ns, 10);
    assert!(drawn <= 2, "the dialog paints once and rests: {drawn}");
    assert!(app.frame(ns + FRAME).is_none(), "open, at rest");
    assert_eq!(
        app.next_deadline_ns(),
        None,
        "an open dialog waits on nothing"
    );

    let (mut app, _) = snackbar_app(1.0);
    app.update(|| show_snackbar("Saved"));
    let start = 1_000 * MS;
    let first = app.frame(start).expect("it shows");
    assert!(!first.wants_next, "no frame wanted after it shows");
    assert!(app.frame(start + FRAME).is_none(), "showing, at rest");
    assert_eq!(
        app.next_deadline_ns(),
        Some(start + 4_000 * MS),
        "only its timer"
    );
}

/// A scroll view with a phase listener asks for no frame at rest, and a wheel step, which tells
/// no phase, leaves it at rest.
#[test]
fn a_listening_scroll_view_asks_for_nothing() {
    let heard = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let h = heard.clone();
    let mut app = app_at(400, 1.0, move || {
        let rows: Vec<_> = (0..100).map(|_| text("Row")).collect();
        scroll_view(rows).on_phase(move |_| h.set(h.get() + 1))
    });
    assert!(app.frame(FRAME).is_none(), "built, at rest");
    assert_eq!(app.next_deadline_ns(), None);
    app.scroll_input(framebind_core::ScrollInput::new(
        200.0,
        400.0,
        0.0,
        -40.0,
        2 * FRAME,
        framebind_core::ScrollInputPhase::Step,
    ));
    let mut ns = 2 * FRAME;
    let (drawn, wants) = run_frames(&mut app, &mut ns, 10);
    assert_eq!((drawn, wants), (1, false), "the step repaints once");
    assert!(app.frame(ns + FRAME).is_none(), "at rest after the step");
    assert_eq!(app.next_deadline_ns(), None);
    assert_eq!(heard.get(), 0, "a step at rest tells no phase");
}

/// A list that can be refreshed asks for no frame before a pull and after a refresh; while the
/// refresh runs it waits only on the spinner's next step.
#[test]
fn a_refreshable_list_asks_for_nothing() {
    let running = std::rc::Rc::new(std::cell::Cell::new(None));
    let r = running.clone();
    let mut app = app_at(400, 1.0, move || {
        let on = framebind_core::signal(false);
        r.set(Some(on));
        virtual_list(|| 1_000, 72.0, |i| text(format!("Row {i}")))
            .refresh(crate::refresh(|| {}).refreshing(move || on.get()))
    });
    assert!(app.frame(FRAME).is_none(), "built, at rest");
    assert_eq!(app.next_deadline_ns(), None);
    let on = running.get().expect("built");
    app.update(|| on.set(true));
    let mut ns = FRAME;
    while app.frame(ns).is_some_and(|f| f.wants_next) {
        ns += FRAME;
    }
    let step = app.next_deadline_ns().expect("the spinner's step");
    assert!(step - ns <= 125 * MS, "8 a second: {}", step - ns);
    app.update(|| on.set(false));
    let (_, wants) = run_frames(&mut app, &mut ns, 120);
    assert!(!wants, "gone, at rest");
    assert_eq!(app.next_deadline_ns(), None);
}

/// A measured list asks for no frame once its rows are measured, and none after a scroll that
/// brought in rows to measure.
#[test]
fn a_measured_list_asks_for_nothing() {
    let offset = std::rc::Rc::new(std::cell::Cell::new(None));
    let o = offset.clone();
    let mut app = app_at(400, 1.0, move || {
        let s = framebind_core::signal(0.0_f32);
        o.set(Some(s));
        virtual_list(|| 1_000, 72.0, |i| text(format!("Row {i}")))
            .measured()
            .offset(s)
    });
    assert!(app.frame(FRAME).is_none(), "measured, at rest");
    assert_eq!(app.next_deadline_ns(), None);
    let s = offset.get().expect("built");
    app.update(|| s.set(300.0));
    let mut ns = 2 * FRAME;
    let (drawn, wants) = run_frames(&mut app, &mut ns, 10);
    assert_eq!((drawn, wants), (1, false), "one frame builds and measures");
    assert!(app.frame(ns + FRAME).is_none(), "at rest again");
    assert_eq!(app.next_deadline_ns(), None);
}

/// Both grids ask for no frame once built, and the lazy one for none after a scroll that brought
/// in cells, nor after a new width that changed its columns.
#[test]
fn grids_ask_for_nothing_at_rest() {
    let mut app = app_at(400, 1.0, || {
        column((
            grid(3, (text("One"), text("Two"), text("Three"), text("Four"))),
            virtual_grid(
                || 1_000,
                GridColumns::Adaptive { min_dp: 90.0 },
                0.0,
                |i| text(format!("Cell {i}")),
            )
            .square(),
        ))
        .grow(1.0)
    });
    assert!(app.frame(FRAME).is_none(), "built, at rest");
    assert_eq!(app.next_deadline_ns(), None);
    app.scroll_input(framebind_core::ScrollInput::new(
        200.0,
        400.0,
        0.0,
        -500.0,
        2 * FRAME,
        framebind_core::ScrollInputPhase::Step,
    ));
    let mut ns = 2 * FRAME;
    let (drawn, wants) = run_frames(&mut app, &mut ns, 10);
    assert_eq!((drawn, wants), (1, false), "one frame builds the cells");
    app.set_viewport(700, 800, 1.0);
    let (drawn, wants) = run_frames(&mut app, &mut ns, 10);
    assert_eq!((drawn, wants), (1, false), "one frame places them again");
    assert!(app.frame(ns + FRAME).is_none(), "at rest again");
    assert_eq!(app.next_deadline_ns(), None);
}
