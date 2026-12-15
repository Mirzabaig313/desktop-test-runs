//! The radio card builds, names each group and radio once, and its groups keep their own choice.

use accesskit::{Role, Toggled};
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

use super::radio_card;

fn app() -> TestApp {
    TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: 2.0,
            ..TestAppConfig::default()
        },
        || column((radio_card(),)),
    )
}

fn find(name: &str) -> Finder {
    Finder::label(name).and_role(Role::RadioButton)
}

fn toggled(app: &mut TestApp, name: &str) -> Option<Toggled> {
    let node = app.node(&find(name));
    let tree = app.tree().clone();
    let (_, n) = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == node.id)
        .expect("in tree");
    n.toggled()
}

#[test]
fn every_group_and_radio_is_labelled() {
    let mut app = app();
    assert_eq!(app.nodes(&Finder::role(Role::RadioGroup)).len(), 4);
    assert_eq!(app.nodes(&Finder::role(Role::RadioButton)).len(), 12);
    for name in ["Colour", "Repeat", "Travel by", "Size"] {
        let group = Finder::label(name).and_role(Role::RadioGroup);
        assert_eq!(app.nodes(&group).len(), 1, "{name}");
    }
    let states = [
        ("Red", Toggled::False, false),
        ("Weekly", Toggled::True, false),
        ("Daily", Toggled::False, false),
        ("Walk", Toggled::True, false),
        ("Cycle", Toggled::False, true),
        ("Drive", Toggled::False, false),
        ("Small", Toggled::False, true),
        ("Medium", Toggled::True, true),
        ("Large", Toggled::False, true),
    ];
    for (name, state, disabled) in states {
        assert_eq!(toggled(&mut app, name), Some(state), "{name}");
        assert_eq!(app.node(&find(name)).disabled, disabled, "{name}");
        assert_eq!(app.nodes(&Finder::label(name)).len(), 1, "{name} read once");
    }
}

#[test]
fn a_tap_chooses_in_its_own_group_only() {
    let mut app = app();
    app.tap(&find("Green"));
    app.settle();
    assert_eq!(toggled(&mut app, "Green"), Some(Toggled::True));
    assert_eq!(toggled(&mut app, "Red"), Some(Toggled::False));
    assert_eq!(
        toggled(&mut app, "Weekly"),
        Some(Toggled::True),
        "the others keep theirs"
    );
    app.tap(&find("Monthly"));
    app.settle();
    assert_eq!(toggled(&mut app, "Monthly"), Some(Toggled::True));
    assert_eq!(toggled(&mut app, "Weekly"), Some(Toggled::False));
    assert_eq!(toggled(&mut app, "Green"), Some(Toggled::True));
}

#[test]
fn disabled_radio_and_group_refuse_taps() {
    let mut app = app();
    for name in ["Cycle", "Small", "Large"] {
        app.tap(&find(name));
        app.settle();
        assert_eq!(toggled(&mut app, name), Some(Toggled::False), "{name}");
    }
    assert_eq!(toggled(&mut app, "Walk"), Some(Toggled::True));
    assert_eq!(toggled(&mut app, "Medium"), Some(Toggled::True));
}

#[test]
fn the_card_is_steady_at_rest() {
    let mut app = app();
    app.settle();
    app.assert_steady();
    app.assert_at_rest();
}

#[test]
fn the_widgets_page_section_holds_the_card() {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 9600,
            scale: 2.0,
            ..TestAppConfig::default()
        },
        crate::control_states::section,
    );
    app.settle();
    assert!(app.shows(&find("Red")), "the section builds the card");
}
