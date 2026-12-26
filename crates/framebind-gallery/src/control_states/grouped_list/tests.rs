//! The grouped list card builds, a tap counts and a selectable row follows its tap.

use accesskit::Role;
use framebind_test::{Finder, TestApp};

use super::grouped_list_card;
use crate::control_states::tests::{card_app, is_selected};

fn row(name: &str) -> Finder {
    Finder::label(name).and_role(Role::ListItem)
}

fn app() -> TestApp {
    card_app(grouped_list_card, 3200)
}

#[test]
fn each_state_is_one_named_row() {
    let mut app = app();
    for name in ["Rest", "Selectable", "Plain text", "Disabled", "Theme"] {
        app.node(&row(name));
    }
    assert!(app.node(&row("Disabled")).disabled);
    assert!(!app.node(&row("Plain text")).disabled);
    assert_eq!(
        app.nodes(&Finder::role(Role::List)).len(),
        2,
        "two sections"
    );
    app.node(&Finder::label("Reduce motion").and_role(Role::Switch));
}

#[test]
fn a_tap_counts_and_chooses() {
    let mut app = app();
    assert_eq!(
        app.value_of(&row("Rest")).as_deref(),
        Some("Tile, subtitle, value, chevron, 0")
    );
    app.tap(&row("Rest"));
    app.settle();
    assert_eq!(
        app.value_of(&row("Rest")).as_deref(),
        Some("Tile, subtitle, value, chevron, 1")
    );
    assert_eq!(is_selected(&mut app, &row("Selectable")), Some(false));
    app.tap(&row("Selectable"));
    app.settle();
    assert_eq!(is_selected(&mut app, &row("Selectable")), Some(true));
}
