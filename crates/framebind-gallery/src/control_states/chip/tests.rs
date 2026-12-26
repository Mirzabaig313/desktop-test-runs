//! The chips' card chooses one of four and shows a disabled chip.

use accesskit::Role;
use framebind_test::{Finder, TestApp};

use crate::control_states::tests::{self, card_app};

/// The card alone, in a column as the Widgets page holds it.
fn app() -> TestApp {
    card_app(super::chip_card, 9600)
}

fn is_selected(app: &mut TestApp, name: &str) -> Option<bool> {
    tests::is_selected(app, &Finder::label(name).and_role(Role::Button))
}

#[test]
fn the_card_chooses_one_of_four() {
    let mut app = app();
    app.settle();
    assert_eq!(is_selected(&mut app, "All"), Some(true));
    app.tap(&Finder::label("Starred").and_role(Role::Button));
    app.settle();
    assert_eq!(is_selected(&mut app, "Starred"), Some(true));
    assert_eq!(is_selected(&mut app, "All"), Some(false));
}

#[test]
fn the_card_shows_a_disabled_chip() {
    let mut app = app();
    app.settle();
    assert!(app.node(&Finder::label("Disabled")).disabled);
    assert!(!app.node(&Finder::label("Rest")).disabled);
}
