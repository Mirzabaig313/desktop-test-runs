//! The tab bar's card chooses a tab and hides the bar.

use accesskit::Role;
use framebind_test::{Finder, TestApp};

use crate::control_states::tests::card_app;

/// The card alone, in a column as the Widgets page holds it.
fn app() -> TestApp {
    card_app(super::tab_bar_card, 3200)
}

fn tab(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Tab)
}

#[test]
fn the_card_chooses_a_tab_and_says_so() {
    let mut app = app();
    app.settle();
    app.tap(&tab("Fields"));
    app.settle();
    assert!(
        app.tree()
            .nodes
            .iter()
            .any(|(_, n)| n.value() == Some("Open tab: 3")),
        "the card reads the choice"
    );
}

#[test]
fn the_button_hides_and_shows_the_bar() {
    let mut app = app();
    app.settle();
    assert!(app.shows(&tab("Pages")));
    app.tap(&Finder::label("Hide or show the bar").and_role(Role::Button));
    app.settle();
    assert!(!app.shows(&tab("Pages")), "hidden");
    app.tap(&Finder::label("Hide or show the bar").and_role(Role::Button));
    app.settle();
    assert!(app.shows(&tab("Pages")), "shown again");
}
