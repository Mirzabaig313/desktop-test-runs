//! `TextValue`: a text argument given as a `&'static str`, a `String` or a closure that
//! follows the signals it reads. The probe compiles every call form found in the tree.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{App, BuildCx, EditBuffer, Signal, View, signal};

use super::{FRAME_NS, app_at, assert_steady};
use crate::tests::accessibility::{tree, words};
use crate::{
    SwipeEdge, TextValue, button, dialog, icon, icon_button, icons, progress_bar, secret_field,
    show_snackbar, snackbar, spacer, spinner, swipe_row, text, text_field,
};

/// Calls `$call` (an expression over `$v`) with every text-argument form in use in the tree
/// on 2026-11-18, each in its own block so each form is its own type.
macro_rules! each_form {
    ($v:ident => $call:expr) => {{
        let s: Signal<String> = signal("x".to_owned());
        let on: Signal<bool> = signal(true);
        let n: Signal<u32> = signal(1);
        let read: Rc<dyn Fn() -> String> = Rc::new(|| "x".to_owned());
        {
            let $v = "x";
            let _ = $call;
        }
        {
            let $v = String::from("x");
            let _ = $call;
        }
        {
            let $v = || "x".to_owned();
            let _ = $call;
        }
        {
            let $v = || "x".to_string();
            let _ = $call;
        }
        {
            let $v = move || format!("{}", n.get());
            let _ = $call;
        }
        {
            let $v = move || s.get();
            let _ = $call;
        }
        {
            let $v = move || s.with(|v| v.clone());
            let _ = $call;
        }
        {
            let $v = move || if on.get() { "A" } else { "B" }.to_owned();
            let _ = $call;
        }
        {
            let $v = move || {
                let count = n.get();
                format!("{count} items")
            };
            let _ = $call;
        }
        {
            let $v = String::new;
            let _ = $call;
        }
        {
            let r = Rc::clone(&read);
            let $v = move || r();
            let _ = $call;
        }
        {
            let $v = generic(|| "x".to_owned());
            let _ = $call;
        }
        {
            let $v = label("x");
            let _ = $call;
        }
        {
            let $v = || "x".into();
            let _ = $call;
        }
        {
            // The return type is fixed only by `collect`'s target.
            let xs = ['x', 'y'];
            let $v = move || xs.iter().copied().collect();
            let _ = $call;
        }
    }};
}

/// A generic closure passed on, as a widget that wraps another does.
fn generic(f: impl Fn() -> String + 'static) -> impl Fn() -> String + 'static {
    f
}

/// The gallery's `label("x")` shape: a function that returns a text closure.
fn label(s: &'static str) -> impl Fn() -> String + Clone + 'static {
    move || s.to_owned()
}

fn takes(v: impl Into<TextValue>) -> TextValue {
    v.into()
}

#[test]
fn every_call_form_converts() {
    let _app = app_at(400, 1.0, || {
        |cx: &mut BuildCx| {
            each_form!(v => takes(v));
            crate::spacer().build(cx)
        }
    });
}

/// Every text argument of the widgets takes every form (task 3): the nine functions that
/// took `impl Fn() -> String` before `TextValue`.
#[test]
fn every_text_argument_takes_every_call_form() {
    let _app = app_at(400, 1.0, || {
        |cx: &mut BuildCx| {
            let open = signal(false);
            each_form!(v => text(v));
            each_form!(v => button(v));
            each_form!(v => dialog(open, v, spacer()));
            each_form!(v => dialog(open, "Title", spacer()).button(v, || {}));
            each_form!(v => icon(icons::TRASH).label(v));
            each_form!(v => icon_button(icons::TRASH, v));
            each_form!(v => spinner().label(v));
            each_form!(v => progress_bar(|| None).label(v));
            each_form!(v => swipe_row(spacer()).button_label(SwipeEdge::End, v));
            let buffer = signal(EditBuffer::new(""));
            each_form!(v => text_field(buffer).placeholder(v));
            each_form!(v => secret_field(buffer).reveal_label(v));
            each_form!(v => secret_field(buffer).reveal_text(v, "Hide"));
            each_form!(v => secret_field(buffer).reveal_text("Show", v));
            each_form!(v => snackbar(v));
            each_form!(v => snackbar("x").button(v, || {}));
            each_form!(v => move || show_snackbar(v));
            spacer().build(cx)
        }
    });
}

/// The words an app over `root` gives accessibility services.
fn words_of<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Vec<String> {
    let mut app = app_at(400, 1.0, root);
    let u = tree(&mut app);
    words(&u).into_iter().map(str::to_owned).collect()
}

/// Each of the nine text arguments given a fixed `&'static str` shows it: its words reach the
/// accessibility tree. The open dialog hides what is behind it, so it has an app of its own.
#[test]
fn every_text_argument_shows_a_fixed_text() {
    let mut seen = words_of(|| {
        let row = swipe_row(spacer())
            .on_swipe(SwipeEdge::End, || {})
            .button_label(SwipeEdge::End, "Swipe word");
        crate::column((
            text("Text word"),
            button("Button word"),
            icon(icons::TRASH).label("Icon word"),
            icon_button(icons::TRASH, "Icon button word"),
            spinner().label("Spinner word"),
            progress_bar(|| Some(0.5)).label("Bar word"),
            row,
        ))
    });
    seen.extend(words_of(|| {
        dialog(signal(true), "Dialog word", spacer()).button("Action word", || {})
    }));
    for word in [
        "Text word",
        "Button word",
        "Icon word",
        "Icon button word",
        "Spinner word",
        "Bar word",
        "Swipe word",
        "Dialog word",
        "Action word",
    ] {
        assert!(seen.iter().any(|w| w == word), "{word:?} in {seen:?}");
    }
}

/// An app over a text built from `value`, and its build count.
fn text_app(value: impl Fn() -> TextValue + 'static) -> (App, Rc<Cell<u32>>) {
    let builds = Rc::new(Cell::new(0));
    let counted = Rc::clone(&builds);
    let app = app_at(400, 1.0, move || {
        move |cx: &mut BuildCx| {
            counted.set(counted.get() + 1);
            text(value()).build(cx)
        }
    });
    (app, builds)
}

#[test]
fn a_static_value_reads_its_text() {
    let (mut app, _) = text_app(|| TextValue::from("Hello"));
    assert!(words(&tree(&mut app)).contains(&"Hello"));
}

#[test]
fn an_owned_value_reads_its_text() {
    let (mut app, _) = text_app(|| TextValue::from(String::from("Owned")));
    assert!(words(&tree(&mut app)).contains(&"Owned"));
}

#[test]
fn a_closure_value_follows_its_signal() {
    let slot: Rc<Cell<Option<Signal<u32>>>> = Rc::new(Cell::new(None));
    let put = Rc::clone(&slot);
    let (mut app, builds) = text_app(move || {
        let n = signal(1_u32);
        put.set(Some(n));
        TextValue::from(move || format!("{} items", n.get()))
    });
    assert!(words(&tree(&mut app)).contains(&"1 items"));
    let n = slot.get().expect("set by the build");
    app.update(move || n.set(2));
    app.frame(FRAME_NS).expect("the text changed");
    assert!(words(&tree(&mut app)).contains(&"2 items"));
    assert_eq!(builds.get(), 1, "followed without a rebuild");
}

/// Not a heap count (this crate forbids `unsafe`, so it has no counting allocator): steady
/// frames over a fixed text make no reactive node, measure and lay out nothing again, keep
/// the same scene in the same room, and ask for no frame. The exact heap count is the host
/// test `a_static_text_at_rest_allocates_nothing` in
/// `crates/framebind-android/src/host/tests/frames.rs`.
#[test]
fn a_static_text_at_rest_makes_no_node_layout_or_frame() {
    let (mut app, _) = text_app(|| TextValue::from("Still"));
    assert_steady(&mut app);
}

#[test]
fn debug_shows_no_text() {
    let shown = [
        format!("{:?}", TextValue::from("secret")),
        format!("{:?}", TextValue::from(String::from("secret"))),
        format!("{:?}", TextValue::from(|| "secret".to_owned())),
    ];
    for s in &shown {
        assert!(!s.contains("secret"), "no text in {s}");
    }
    assert!(shown[0].contains("len: 6"), "the length in {}", shown[0]);
    assert!(shown[1].contains("len: 6"), "the length in {}", shown[1]);
}
