//! A one-line secret field makes a plain buffer secret before it replaces a line break. Only a
//! secret buffer wipes the text it replaces.
//!
//! Counts blocks freed with the text in them, through a global allocator, so this is a test binary
//! of its own.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, EditBuffer, Signal, View, signal};
use framebind_test::TestApp;
use framebind_test::free_spy::{FreeSpy, watch};
use framebind_widgets::{column, secret_field, text_field};

#[global_allocator]
static SPY: FreeSpy = FreeSpy;

/// The part of the text that is the same before and after the line break is replaced. A `'static`
/// literal, so every heap copy is the buffer's.
const MARKER: &str = "marker-4242";
const WITH_BREAK: &str = "hunter2\nmarker-4242";

/// Builds one field over a plain buffer. Returns the text, whether the buffer is secret, and how
/// many blocks with the text were freed during the build.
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
