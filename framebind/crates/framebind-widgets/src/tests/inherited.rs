//! `provide` and `inherited` as an app writes them, in functions that return views; through the
//! navigator, the dialog and the snackbar; and their heap counts, since core's own tests do not
//! have the counting allocator.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    BuildCx, ElementId, Scope, Signal, View, create_scope, inherited, provide, signal,
};
use framebind_test::{Finder, TestApp, heap};

use crate::{
    Navigator, button, column, dialog, navigator, row, show_when, snackbar, snackbar_host, text,
};

struct Level(u32);

fn level() -> Option<u32> {
    inherited::<Level>().map(|found| found.0)
}

/// Who looked, and the [`Level`] each found, in order.
type Found = Rc<RefCell<Vec<(String, Option<u32>)>>>;

fn note(found: &Found, who: &str) {
    found.borrow_mut().push((who.to_owned(), level()));
}

/// A text that notes the nearest [`Level`] when this function runs and again as it builds.
fn reader(found: &Found, who: &str) -> impl View + use<> {
    note(found, &format!("{who} body"));
    let (found, who) = (Rc::clone(found), who.to_owned());
    move |cx: &mut BuildCx| -> ElementId {
        note(&found, &format!("{who} build"));
        text("Body").build(cx)
    }
}

/// A panel that provides `number` to a reader, a button and a reader shown later.
fn panel(found: &Found, who: &'static str, number: u32, later: Signal<bool>) -> impl View + use<> {
    let found = Rc::clone(found);
    provide(Level(number), move || {
        let (tapped, shown) = (Rc::clone(&found), Rc::clone(&found));
        column((
            reader(&found, who),
            button(who).on_tap(move || note(&tapped, &format!("{who} tap"))),
            show_when(
                move || later.get(),
                move || reader(&shown, &format!("{who} later")),
            ),
        ))
    })
}

fn drain(found: &Found) -> Vec<(String, Option<u32>)> {
    found.borrow_mut().drain(..).collect()
}

fn pairs(expected: &[(&str, Option<u32>)]) -> Vec<(String, Option<u32>)> {
    expected.iter().map(|&(w, n)| (w.to_owned(), n)).collect()
}

/// Both panels' functions run before either panel builds, and both build in the row's scope.
#[test]
fn two_panels_each_find_their_own_value() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let later = Rc::new(Cell::new(None));
    let l = Rc::clone(&later);
    let mut app = TestApp::new(move || {
        let shown = signal(false);
        l.set(Some(shown));
        row((
            panel(&f, "first", 1, shown),
            panel(&f, "second", 2, shown),
            reader(&f, "third"),
        ))
    });
    assert_eq!(
        drain(&found),
        pairs(&[
            ("third body", None),
            ("first body", Some(1)),
            ("first build", Some(1)),
            ("second body", Some(2)),
            ("second build", Some(2)),
            ("third build", None),
        ])
    );
    app.tap(&Finder::label("first"));
    app.tap(&Finder::label("second"));
    assert_eq!(
        drain(&found),
        pairs(&[("first tap", Some(1)), ("second tap", Some(2))])
    );
    let shown = later.get().expect("built");
    app.update(|| shown.set(true));
    assert_eq!(
        drain(&found),
        pairs(&[
            ("first later body", Some(1)),
            ("first later build", Some(1)),
            ("second later body", Some(2)),
            ("second later build", Some(2)),
        ])
    );
}

#[test]
fn a_pushed_screen_looks_from_the_navigator() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let handle = Rc::new(Cell::new(None::<Navigator>));
    let h = Rc::clone(&handle);
    let mut app = TestApp::new(move || {
        provide(Level(1), move || {
            let (nav, screens) = navigator(|_| provide(Level(2), || text("Home")));
            h.set(Some(nav));
            screens
        })
    });
    let nav = handle.get().expect("built");
    app.update(|| nav.push(move || reader(&f, "pushed")));
    app.settle();
    assert_eq!(
        drain(&found),
        pairs(&[("pushed body", Some(1)), ("pushed build", Some(1))])
    );
}

#[test]
fn a_dialogs_body_looks_from_the_dialog() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let mut app = TestApp::new(move || {
        provide(Level(1), move || {
            dialog(signal(true), "Title", reader(&f, "dialog"))
        })
    });
    app.settle();
    assert_eq!(
        drain(&found),
        pairs(&[("dialog body", Some(1)), ("dialog build", Some(1))])
    );
}

#[test]
fn a_snackbars_button_looks_from_the_host() {
    let found = Found::default();
    let f = Rc::clone(&found);
    let mut app = TestApp::new(move || {
        provide(Level(1), move || {
            snackbar_host(provide(Level(2), move || {
                button("Delete").on_tap(move || {
                    note(&f, "shown");
                    let f = Rc::clone(&f);
                    snackbar("Deleted")
                        .button("Undo", move || note(&f, "button"))
                        .show();
                })
            }))
        })
    });
    app.tap(&Finder::label("Delete"));
    app.settle();
    app.tap(&Finder::label("Undo"));
    assert_eq!(
        drain(&found),
        pairs(&[("shown", Some(2)), ("button", Some(1))])
    );
}

/// The scope `depth` levels below the current one.
fn nested(depth: u32) -> Scope {
    (0..depth).fold(create_scope(None), |above, _| create_scope(Some(above)))
}

#[test]
fn an_inherited_read_costs_nothing() {
    let counts = Rc::new(Cell::new(None));
    let c = Rc::clone(&counts);
    let _app = TestApp::new(move || {
        provide(Level(1), move || {
            nested(20).run(|| {
                let found = heap::count(level);
                let missing = heap::count(|| inherited::<String>().is_some());
                c.set(Some((found, missing)));
            });
            text("Body")
        })
    });
    // Found more than 20 scopes up, and looked for up to the root.
    assert_eq!(counts.get(), Some(((Some(1), 0), (false, 0))));
}

/// The value's `Rc` and the list of its scope are one block each. The scope itself costs none
/// once the runtime and the scope around it have room for one more, which the first call makes
/// here: their lists double as they fill, for whatever is made in them.
#[test]
fn a_provide_costs_two_heap_operations() {
    let counts = Rc::new(Cell::new(None));
    let c = Rc::clone(&counts);
    let _app = TestApp::new(move || {
        move |cx: &mut BuildCx| {
            let e = text("Body").build(cx);
            let ops = |cx: &mut BuildCx| {
                let view = provide(Level(1), || move |_: &mut BuildCx| e);
                heap::count(|| view.build(cx)).1
            };
            ops(cx);
            c.set(Some(ops(cx)));
            e
        }
    });
    assert_eq!(counts.get(), Some(2));
}
