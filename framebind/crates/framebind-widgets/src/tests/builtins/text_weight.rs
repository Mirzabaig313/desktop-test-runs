//! `Text::weight`: the font weight of a text, in place of its type role's.

use accesskit::Role;
use framebind_test::{Finder, TestApp};

use super::{assert_follows_theme_without_rebuild, glyph_height, glyph_uvs, height_of};
use crate::{TypeRole, column, text};

/// An app showing `view` alone, drawn.
fn drawn(view: impl framebind_core::View + 'static) -> TestApp {
    let mut app = TestApp::new(move || column((view,)));
    app.frame();
    app
}

#[test]
fn a_weight_replaces_the_roles() {
    let regular = glyph_uvs(&drawn(text("Medium note")));
    assert!(!regular.is_empty(), "it draws glyphs");
    assert_ne!(
        glyph_uvs(&drawn(text("Medium note").weight(700))),
        regular,
        "bold glyphs"
    );
    assert_eq!(
        glyph_uvs(&drawn(text("Medium note").weight(400))),
        regular,
        "the body role is weight 400"
    );
}

#[test]
fn a_weight_keeps_the_roles_line() {
    for (role, node) in [
        (TypeRole::Caption, Role::Label),
        (TypeRole::Body, Role::Label),
        (TypeRole::Title, Role::Heading),
    ] {
        let line = height_of(Finder::role(node));
        let mut plain = drawn(text("Medium note").style(role));
        let mut bold = drawn(text("Medium note").style(role).weight(700));
        assert_eq!(line(&mut plain), line(&mut bold), "{role:?}: line height");
    }
}

#[test]
fn the_order_of_options_does_not_matter() {
    let before = drawn(text("Medium note").weight(400).style(TypeRole::Title));
    let after = drawn(text("Medium note").style(TypeRole::Title).weight(400));
    assert_eq!(glyph_uvs(&before), glyph_uvs(&after));
    assert_ne!(
        glyph_uvs(&before),
        glyph_uvs(&drawn(text("Medium note").style(TypeRole::Title))),
        "lighter than the title's own weight"
    );
}

#[test]
fn a_weighted_title_is_still_a_heading() {
    let mut app = drawn(text("Medium note").style(TypeRole::Title).weight(700));
    assert_eq!(
        app.node(&Finder::role(Role::Heading)).label.as_deref(),
        Some("Medium note")
    );
}

#[test]
fn a_weighted_text_follows_settings_without_rebuild() {
    let mut app = TestApp::new(|| column((text("Medium note").weight(500),)));
    let ink = Finder::role(Role::Label);
    assert_follows_theme_without_rebuild(&mut app, |app| f64::from(glyph_height(app)), &[ink]);
}

#[test]
fn a_weighted_text_at_rest_allocates_nothing() {
    let mut app = TestApp::new(|| column((text("Medium note").weight(500),)));
    app.assert_steady();
}
