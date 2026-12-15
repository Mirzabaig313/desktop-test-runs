//! `Spinner::text`: words beside the spinner, which are its accessible name.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::signal;
use framebind_test::{Finder, TestApp, heap};

use super::{assert_follows_theme_without_rebuild, glyph_box, glyph_height, phone_app};
use crate::{SPACE, column, show_when, spinner};

/// The spinner's own square, in dp.
const SIDE: f64 = 24.0;

/// The nodes with `role` in the tree, as (label, value).
fn named(app: &mut TestApp, role: Role) -> Vec<(Option<String>, Option<String>)> {
    app.tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == role)
        .map(|(_, n)| (n.label().map(str::to_owned), n.value().map(str::to_owned)))
        .collect()
}

/// How many nodes say `words`, as their label or their value.
fn saying(app: &mut TestApp, words: &str) -> usize {
    app.tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(words) || n.value() == Some(words))
        .count()
}

#[test]
fn a_spinner_with_text_is_one_named_node() {
    let mut app = phone_app(|| column((spinner().text("Signing in"),)));
    let nodes = named(&mut app, Role::ProgressIndicator);
    assert_eq!(nodes, [(Some("Signing in".to_owned()), None)]);
    assert_eq!(saying(&mut app, "Signing in"), 1, "the words are read once");
    assert!(!app.shows(&Finder::label("Loading")), "no default name");
    assert!(glyph_height(&app) > 0.0, "and the words are drawn");
}

#[test]
fn an_explicit_label_names_the_spinner_with_text() {
    let mut app = phone_app(|| column((spinner().label("Sign in").text("Signing in"),)));
    assert_eq!(
        named(&mut app, Role::ProgressIndicator),
        [(Some("Sign in".to_owned()), None)]
    );
    assert_eq!(saying(&mut app, "Signing in"), 0, "the words stay hidden");
    assert!(glyph_height(&app) > 0.0, "and drawn");
}

#[test]
fn the_text_sits_beside_the_spinner() {
    // A spinner taller than its words, so a row that does not centre them shows.
    let mut app = phone_app(|| column((spinner().size(48.0).text("Signing in"),)));
    let dots = app.node(&Finder::label("Signing in")).bounds_dp;
    let [left, top, _, bottom] = glyph_box(&app);
    assert!(
        f64::from(left) >= dots.x1 + f64::from(SPACE.s) - 1.0,
        "the words start a gap after the spinner"
    );
    let (mid_words, mid_dots) = (f64::from(top + bottom) / 2.0, (dots.y0 + dots.y1) / 2.0);
    assert!(
        (mid_words - mid_dots).abs() < 3.0,
        "centred on one line: {mid_words} against {mid_dots}"
    );
}

#[test]
fn the_text_scales_and_the_spinner_keeps_size() {
    let mut app = phone_app(|| column((spinner().text("Signing in"),)));
    let name = Finder::label("Signing in");
    let before = app.node(&name).bounds_dp;
    assert_eq!((before.x1 - before.x0, before.y1 - before.y0), (SIDE, SIDE));
    // The canvas gains one reactive node on its first repaint after a theme change (a plain
    // spinner and a measured progress bar do too). Pass that once, so the check sees a rebuild.
    app.app_mut().set_system_dark(true);
    app.frame();
    app.app_mut().set_system_dark(false);
    app.frame();
    assert_follows_theme_without_rebuild(
        &mut app,
        |app| f64::from(glyph_height(app)),
        std::slice::from_ref(&name),
    );
    let after = app.node(&name).bounds_dp;
    assert_eq!(
        (after.x1 - after.x0, after.y1 - after.y0),
        (SIDE, SIDE),
        "the spinner keeps its size at font scale 2"
    );
}

#[test]
fn a_spinner_without_text_is_unchanged() {
    let mut app = phone_app(|| column((spinner(),)));
    let bounds = app.node(&Finder::label("Loading")).bounds_dp;
    assert_eq!(bounds.x1 - bounds.x0, SIDE);
    assert_eq!(bounds.y1 - bounds.y0, SIDE);
    assert_eq!(
        named(&mut app, Role::ProgressIndicator),
        [(Some("Loading".to_owned()), None)]
    );
    assert_eq!(saying(&mut app, "Loading"), 1);
    // The canvas alone: the words add a row and their text element, and nothing else.
    let with_words = phone_app(|| column((spinner().text("Loading"),)));
    assert_eq!(
        with_words.counts().live_elements,
        app.counts().live_elements + 2,
        "no row without words"
    );
}

#[test]
fn a_spinning_spinner_with_text_allocates_nothing() {
    let mut app = phone_app(|| column((spinner().text("Signing in"),)));
    // Warm up: the first frames lay the words out and start the spinner's clock.
    app.frames(16);
    // 512 display frames are about 68 steps of the spinner (8 a second).
    let (drawn, ops) = heap::count(|| {
        let mut drawn = 0;
        for _ in 0..512 {
            drawn += u32::from(app.frame());
        }
        drawn
    });
    assert!((60..=68).contains(&drawn), "a frame per step: {drawn}");
    assert_eq!(ops, 0, "heap operations on the UI thread");
}

#[test]
fn a_hidden_spinner_with_text_leaves_nothing_wanted() {
    let slot = Rc::new(Cell::new(None));
    let made = slot.clone();
    let mut app = phone_app(move || {
        let shown = signal(true);
        made.set(Some(shown));
        column((show_when(
            move || shown.get(),
            || spinner().text("Signing in"),
        ),))
    });
    let shown = slot.get().expect("built");
    app.frames(16);
    assert!(
        app.app().next_deadline_ns().is_some(),
        "it spins while it shows"
    );
    app.update(|| shown.set(false));
    app.settle();
    app.assert_at_rest();
}
