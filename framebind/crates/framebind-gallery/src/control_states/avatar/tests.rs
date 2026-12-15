//! The avatar card builds with each state, names what it labels, and the Widgets page holds it.

use accesskit::Role;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

use super::avatar_card;

fn config() -> TestAppConfig {
    TestAppConfig {
        width_px: 800,
        height_px: 3200,
        scale: 2.0,
        ..TestAppConfig::default()
    }
}

fn app() -> TestApp {
    TestApp::from_config(config(), || column((avatar_card(),)))
}

#[test]
fn rows_hide_their_avatars_and_a_labelled_one_is_an_image() {
    let mut app = app();
    for name in ["Ana Brown", "Ben Cole", "Cy Diaz"] {
        app.node(&Finder::label(name).and_role(Role::ListItem));
    }
    let images = app.nodes(&Finder::role(Role::Image));
    assert_eq!(images.len(), 1, "only the labelled avatar");
    assert_eq!(images[0].label.as_deref(), Some("Dana Evans, selected"));
}

#[test]
fn a_tap_selects_a_row_and_its_avatar_shows_the_check() {
    let mut app = app();
    let row = Finder::label("Ana Brown").and_role(Role::ListItem);
    let selected = |app: &mut TestApp| {
        let id = app.node(&row).id;
        let tree = app.tree().clone();
        tree.nodes
            .into_iter()
            .find(|(n, _)| *n == id)
            .expect("node")
            .1
            .is_selected()
    };
    assert_eq!(selected(&mut app), Some(false));
    app.tap(&row);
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
            height_px: 12800,
            ..config()
        },
        crate::control_states::section,
    );
    app.settle();
    assert!(
        app.shows(&Finder::label("Ben Cole").and_role(Role::ListItem)),
        "the section builds the card"
    );
}
