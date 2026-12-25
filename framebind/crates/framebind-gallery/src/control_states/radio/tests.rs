//! The radio card builds, names each group and radio once, and its groups keep their own choice.

use accesskit::{Role, Toggled};
use framebind_test::{Finder, TestApp};

use super::radio_card;
use crate::control_states::tests::{self, card_app};

fn app() -> TestApp {
    card_app(radio_card, 1600)
}

fn find(name: &str) -> Finder {
    Finder::label(name).and_role(Role::RadioButton)
}

fn toggled(app: &mut TestApp, name: &str) -> Option<Toggled> {
    tests::toggled(app, &find(name))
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
