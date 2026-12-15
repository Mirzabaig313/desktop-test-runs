//! The tab bar's card chooses a tab and hides the bar, and the Widgets page holds it.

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
    column((super::tab_bar_card(),))
}

fn tab(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Tab)
}

#[test]
fn the_card_chooses_a_tab_and_says_so() {
    let mut app = TestApp::from_config(phone(), alone);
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
    let mut app = TestApp::from_config(phone(), alone);
    app.settle();
    assert!(app.shows(&tab("Pages")));
    app.tap(&Finder::label("Hide or show the bar").and_role(Role::Button));
    app.settle();
    assert!(!app.shows(&tab("Pages")), "hidden");
    app.tap(&Finder::label("Hide or show the bar").and_role(Role::Button));
    app.settle();
    assert!(app.shows(&tab("Pages")), "shown again");
}

#[test]
fn the_widgets_page_holds_the_card() {
    let mut app = TestApp::from_config(phone(), crate::control_states::section);
    app.settle();
    assert!(app.shows(&tab("Pages")), "the section builds the card");
}
