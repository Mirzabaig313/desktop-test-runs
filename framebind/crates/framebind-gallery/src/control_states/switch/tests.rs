//! The switch card builds, names its parts once, and its switches toggle or refuse a tap.

use accesskit::{Role, Toggled};
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

use super::switch_card;

fn app() -> TestApp {
    TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: 2.0,
            ..TestAppConfig::default()
        },
        || column((switch_card(),)),
    )
}

fn find(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Switch)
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
fn each_state_is_one_named_switch() {
    let mut app = app();
    assert_eq!(app.nodes(&Finder::role(Role::Switch)).len(), 6);
    let states = [
        ("Off switch", Toggled::False, false),
        ("On switch", Toggled::True, false),
        ("Disabled off switch", Toggled::False, true),
        ("Disabled on switch", Toggled::True, true),
        ("Reduce motion", Toggled::False, false),
        ("Wi-Fi", Toggled::True, false),
    ];
    for (name, state, disabled) in states {
        assert_eq!(toggled(&mut app, name), Some(state), "{name}");
        assert_eq!(app.node(&find(name)).disabled, disabled, "{name}");
    }
}

#[test]
fn a_tap_toggles_an_enabled_switch_and_not_a_disabled_one() {
    let mut app = app();
    for (name, after) in [
        ("Off switch", Toggled::True),
        ("Reduce motion", Toggled::True),
        ("Disabled off switch", Toggled::False),
    ] {
        app.tap(&find(name));
        app.settle();
        assert_eq!(toggled(&mut app, name), Some(after), "{name}");
    }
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
            width_px: 800,
            height_px: 6400,
            scale: 2.0,
            ..TestAppConfig::default()
        },
        crate::control_states::section,
    );
    app.settle();
    assert!(
        app.shows(&find("Off switch")),
        "the section builds the switch card"
    );
}
