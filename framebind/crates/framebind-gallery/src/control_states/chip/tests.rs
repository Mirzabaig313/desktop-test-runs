//! The chips' card chooses one of four, and the Widgets page holds it.

use accesskit::Role;
use framebind_core::View;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

fn phone() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 9600,
        scale: 2.0,
        ..TestAppConfig::default()
    }
}

/// The card alone, in a column as the Widgets page holds it.
fn alone() -> impl View {
    column((super::chip_card(),))
}

fn is_selected(app: &mut TestApp, name: &str) -> Option<bool> {
    let id = app.node(&Finder::label(name).and_role(Role::Button)).id;
    let tree = app.tree().clone();
    tree.nodes
        .iter()
        .find(|(node, _)| *node == id)
        .and_then(|(_, n)| n.is_selected())
}

#[test]
fn the_card_chooses_one_of_four() {
    let mut app = TestApp::from_config(phone(), alone);
    app.settle();
    assert_eq!(is_selected(&mut app, "All"), Some(true));
    app.tap(&Finder::label("Starred").and_role(Role::Button));
    app.settle();
    assert_eq!(is_selected(&mut app, "Starred"), Some(true));
    assert_eq!(is_selected(&mut app, "All"), Some(false));
}

#[test]
fn the_card_shows_a_disabled_chip() {
    let mut app = TestApp::from_config(phone(), alone);
    app.settle();
    assert!(app.node(&Finder::label("Disabled")).disabled);
    assert!(!app.node(&Finder::label("Rest")).disabled);
}

#[test]
fn the_widgets_page_holds_the_card() {
    let mut app = TestApp::from_config(phone(), crate::control_states::section);
    app.settle();
    assert!(
        app.shows(&Finder::label("Archived")),
        "the section builds the card"
    );
}
