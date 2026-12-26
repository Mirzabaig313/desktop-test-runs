//! A one-line secret field turns a plain buffer secret before it collapses a line break in the
//! text: the collapse rewrites the text, and only a secret buffer wipes the text it replaces, so
//! the other order frees the old text unwiped. The spy allocator is this binary's global
//! allocator, so it is its own test binary; `watch` counts the blocks freed holding the text.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, EditBuffer, Signal, View, signal};
use framebind_test::TestApp;
use framebind_test::free_spy::{FreeSpy, watch};
use framebind_widgets::{column, secret_field, text_field};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The text after the line break: a `'static` literal, so the heap copies of it are the
/// buffer's. It is in the text before the collapse and after it.
const MARKER: &str = "marker-4242";
const WITH_BREAK: &str = "hunter2\nmarker-4242";

/// Builds one field over a plain buffer of `WITH_BREAK` (made by `make`) and reports what the
/// watch counted while the app was built, which is when a one-line field collapses the break.
fn build_watched<V: View + 'static>(
    make: impl FnOnce(Signal<EditBuffer>) -> V + 'static,
) -> (String, bool, u32) {
    let buffer: Rc<Cell<Option<Signal<EditBuffer>>>> = Rc::default();
    let kept = Rc::clone(&buffer);
    let (app, freed) = watch(MARKER, move || {
        TestApp::new(move || {
            move |cx: &mut BuildCx| {
                let b = signal(EditBuffer::new(WITH_BREAK));
                kept.set(Some(b));
                column((make(b),)).build(cx)
            }
        })
    });
    let b = buffer.get().expect("built");
    let mut app = app;
    let (text, secret) = app.update(move || b.with(|b| (b.text().to_owned(), b.is_secret())));
    (text, secret, freed)
}

#[test]
fn a_secret_collapse_frees_no_plain_text() {
    let (text, secret, freed) = build_watched(secret_field);
    assert_eq!(
        text, "hunter2 marker-4242",
        "the break is collapsed at build"
    );
    assert!(secret, "the buffer turned secret");
    assert_eq!(freed, 0, "the collapse freed a plain copy of the text");
}

#[test]
fn a_plain_field_collapses_and_stays_plain() {
    let (text, secret, freed) = build_watched(text_field);
    assert_eq!(text, "hunter2 marker-4242");
    assert!(!secret, "a plain field leaves its buffer plain");
    assert!(
        freed > 0,
        "the control: a plain buffer frees what it replaces"
    );
}
