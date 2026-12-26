//! The checkbox card builds, names each state row once, and its "All reminders" box follows the
//! three items under it.

use accesskit::{Role, Toggled};
use framebind_test::{Finder, TestApp};

use super::checkbox_card;
use crate::control_states::tests::{self, card_app};

fn app() -> TestApp {
    card_app(checkbox_card, 1600)
}

fn find(name: &str) -> Finder {
    Finder::label(name).and_role(Role::CheckBox)
}

fn toggled(app: &mut TestApp, name: &str) -> Option<Toggled> {
    tests::toggled(app, &find(name))
}

#[test]
fn every_state_row_is_labelled() {
    let mut app = app();
    assert_eq!(app.nodes(&Finder::role(Role::CheckBox)).len(), 10);
    let states = [
        ("Unchecked", Toggled::False, false),
        ("Checked", Toggled::True, false),
        ("Partly checked", Toggled::Mixed, false),
        ("Disabled, unchecked", Toggled::False, true),
        ("Disabled, checked", Toggled::True, true),
        ("Box only", Toggled::False, false),
        ("All reminders", Toggled::Mixed, false),
        ("Morning", Toggled::True, false),
        ("Noon", Toggled::False, false),
        ("Evening", Toggled::False, false),
    ];
    for (name, state, disabled) in states {
        assert_eq!(toggled(&mut app, name), Some(state), "{name}");
        assert_eq!(app.node(&find(name)).disabled, disabled, "{name}");
        assert_eq!(app.nodes(&Finder::label(name)).len(), 1, "{name} read once");
    }
}

#[test]
fn all_reminders_follows_its_three_items() {
    let mut app = app();
    app.tap(&find("All reminders"));
    app.settle();
    for name in ["All reminders", "Morning", "Noon", "Evening"] {
        assert_eq!(toggled(&mut app, name), Some(Toggled::True), "all: {name}");
    }
    app.tap(&find("All reminders"));
    app.settle();
    for name in ["All reminders", "Morning", "Noon", "Evening"] {
        assert_eq!(
            toggled(&mut app, name),
            Some(Toggled::False),
            "none: {name}"
        );
    }
    app.tap(&find("Noon"));
    app.settle();
    assert_eq!(toggled(&mut app, "All reminders"), Some(Toggled::Mixed));
}

#[test]
fn a_disabled_row_refuses_a_tap() {
    let mut app = app();
    app.tap(&find("Disabled, unchecked"));
    app.settle();
    assert_eq!(
        toggled(&mut app, "Disabled, unchecked"),
        Some(Toggled::False)
    );
}
