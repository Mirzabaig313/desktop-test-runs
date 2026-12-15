//! The grouped list card builds, a tap counts and a selectable row follows its tap, and the Widgets
//! page's section holds it.

use accesskit::Role;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

use super::grouped_list_card;

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 3200,
        scale: 2.0,
        ..TestAppConfig::default()
    }
}

fn row(name: &str) -> Finder {
    Finder::label(name).and_role(Role::ListItem)
}

fn app() -> TestApp {
    TestApp::from_config(config(), || column((grouped_list_card(),)))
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
    let selected = |app: &mut TestApp| {
        let id = app.node(&row("Selectable")).id;
        let tree = app.tree().clone();
        tree.nodes
            .into_iter()
            .find(|(n, _)| *n == id)
            .expect("node")
            .1
            .is_selected()
    };
    assert_eq!(selected(&mut app), Some(false));
    app.tap(&row("Selectable"));
    app.settle();
    assert_eq!(selected(&mut app), Some(true));
}

#[test]
fn the_card_is_steady_at_rest() {
    let mut app = app();
    app.settle();
    app.assert_steady();
}

#[test]
fn the_widgets_page_section_holds_the_card() {
    let mut app = TestApp::from_config(
        TestAppConfig {
            height_px: 9600,
            ..config()
        },
        crate::control_states::section,
    );
    app.settle();
    assert!(app.shows(&row("Plain text")), "the section builds the card");
}
