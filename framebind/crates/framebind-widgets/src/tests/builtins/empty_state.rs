//! `empty_state`: a title, with an optional icon, message and one button, centred on its screen.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::{Key, KeyEvent, Modifiers};
use framebind_test::{Finder, TestApp};

use super::{assert_follows_theme_without_rebuild, glyph_colors, height_of, phone_app};
use crate::{SPACE, caption, column, empty_state, icons, text};

/// The nodes of the tree in reading order, as (role, label, value).
fn nodes(app: &mut TestApp) -> Vec<(Role, Option<String>, Option<String>)> {
    app.tree()
        .nodes
        .iter()
        .filter(|(_, n)| {
            matches!(
                n.role(),
                Role::Heading | Role::Label | Role::Button | Role::Image
            )
        })
        .map(|(_, n)| {
            (
                n.role(),
                n.label().map(str::to_owned),
                n.value().map(str::to_owned),
            )
        })
        .collect()
}

#[test]
fn an_empty_state_has_a_heading_and_its_message() {
    let mut app =
        phone_app(|| column((empty_state("No notes").message("Notes you add show up here."),)));
    assert_eq!(
        nodes(&mut app),
        [
            (Role::Heading, Some("No notes".to_owned()), None),
            (
                Role::Label,
                None,
                Some("Notes you add show up here.".to_owned())
            ),
        ]
    );
}

/// The height in dp of the label node that reads `words`.
fn label_height(app: &mut TestApp, words: &str) -> f64 {
    let node = app
        .tree()
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Label && n.value() == Some(words))
        .map(|(_, n)| n.bounds().expect("laid out"))
        .expect("the label shows");
    node.y1 - node.y0
}

#[test]
fn the_message_is_a_muted_caption() {
    let words = "Notes you add show up here.";
    let mut app = phone_app(move || column((empty_state("No notes").message(words),)));
    let mut reference = phone_app(move || column((caption(words),)));
    let mut body = phone_app(move || column((text(words),)));
    assert_eq!(
        label_height(&mut app, words),
        label_height(&mut reference, words),
        "caption type"
    );
    assert!(label_height(&mut app, words) < label_height(&mut body, words));
    let muted = glyph_colors(&reference);
    assert!(
        muted.iter().all(|c| glyph_colors(&app).contains(c)),
        "the caption's muted colour"
    );
    assert!(
        muted.iter().all(|c| !glyph_colors(&body).contains(c)),
        "which body text does not have"
    );
}

#[test]
fn the_icon_is_hidden() {
    let plain = phone_app(|| column((empty_state("No notes"),))).counts();
    let mut app = phone_app(|| column((empty_state("No notes").icon(icons::PLUS),)));
    assert_eq!(
        app.counts().live_elements,
        plain.live_elements + 1,
        "the icon is drawn"
    );
    assert!(!app.shows(&Finder::role(Role::Image)), "and has no node");
    assert_eq!(nodes(&mut app).len(), 1, "only the heading");
}

#[test]
fn the_button_is_a_named_button() {
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let mut app = phone_app(move || {
        column((empty_state("No notes").button("Add note", move || t.set(t.get() + 1)),))
    });
    let found = app.node(&Finder::label("Add note"));
    assert_eq!(found.role, Role::Button);
    assert!(found.bounds_dp.y1 - found.bounds_dp.y0 >= 44.0, "44 dp");
    app.tap(&Finder::label("Add note"));
    assert_eq!(taps.get(), 1, "a tap");
    app.accessibility_click(&Finder::label("Add note"));
    assert_eq!(taps.get(), 2, "an accessibility click");
    for key in [Key::Tab, Key::Enter] {
        app.app_mut()
            .key_event(KeyEvent::new(key, Modifiers::default()));
        app.frame();
    }
    assert_eq!(taps.get(), 3, "Tab then Enter");
}

#[test]
fn it_centres_and_wraps_at_font_scale_2() {
    let mut app = phone_app(|| {
        column((empty_state("Nothing here yet, so start with a first note")
            .message("Everything you add here can be renamed or moved again at any time.")
            .button("Add note", || {}),))
    });
    app.app_mut().set_font_scale(2.0);
    app.frame();
    let title = app.node(&Finder::label(
        "Nothing here yet, so start with a first note",
    ));
    let button = app.node(&Finder::label("Add note"));
    assert!(title.bounds_dp.y1 - title.bounds_dp.y0 > 60.0, "wrapped");
    for (name, b) in [("title", title.bounds_dp), ("button", button.bounds_dp)] {
        let pad = f64::from(SPACE.l);
        assert!(
            b.x0 >= pad && b.x1 <= 400.0 - pad,
            "{name} inside the padding"
        );
    }
    let middle = (button.bounds_dp.x0 + button.bounds_dp.x1) / 2.0;
    assert!(
        (middle - 200.0).abs() < 1.0,
        "the button is centred: {middle}"
    );
    let (top, bottom) = (title.bounds_dp.y0, button.bounds_dp.y1);
    let spare = (top + (800.0 - bottom)) / 2.0;
    assert!((top - spare).abs() < 1.0, "centred in the height too");
}

#[test]
fn an_empty_state_follows_theme_without_rebuild() {
    let mut app = phone_app(|| {
        column((empty_state("No notes")
            .icon(icons::PLUS)
            .message("Notes you add show up here.")
            .button("Add note", || {}),))
    });
    assert_follows_theme_without_rebuild(
        &mut app,
        height_of(Finder::label("No notes")),
        &[Finder::label("No notes"), Finder::label("Add note")],
    );
}

#[test]
fn an_empty_state_at_rest_allocates_nothing() {
    let mut app = phone_app(|| {
        column((empty_state("No notes")
            .icon(icons::PLUS)
            .message("Notes you add show up here.")
            .button("Add note", || {}),))
    });
    app.assert_steady();
}
