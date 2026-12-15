//! The search field's card shows its states, and the Widgets page holds it.

use accesskit::Role;
use framebind_core::View;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

fn phone() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 3200,
        scale: 2.0,
        ..TestAppConfig::default()
    }
}

/// The card alone, in a column as the Widgets page holds it.
fn alone() -> impl View {
    column((super::search_field_card(),))
}

#[test]
fn the_card_shows_three_fields_and_one_clear_button() {
    let mut app = TestApp::from_config(phone(), alone);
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

#[test]
fn the_widgets_page_holds_the_card() {
    let mut app = TestApp::from_config(phone(), crate::control_states::section);
    app.settle();
    assert!(
        app.shows(&Finder::label("Search rows")),
        "the section builds the card"
    );
}
