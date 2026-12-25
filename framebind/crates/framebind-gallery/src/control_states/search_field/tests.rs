//! The search field's card shows its states.

use accesskit::Role;
use framebind_test::{Finder, TestApp};

use crate::control_states::tests::card_app;

/// The card alone, in a column as the Widgets page holds it.
fn app() -> TestApp {
    card_app(super::search_field_card, 3200)
}

#[test]
fn the_card_shows_three_fields_and_one_clear_button() {
    let mut app = app();
    app.settle();
    for name in ["Search rows", "Search again", "Search off"] {
        assert_eq!(
            app.node(&Finder::label(name)).role,
            Role::TextInput,
            "{name}"
        );
    }
    assert_eq!(
        app.nodes(&Finder::label("Clear search")).len(),
        1,
        "only the field that holds text"
    );
    assert!(app.node(&Finder::label("Search off")).disabled);
}
