//! The switch card builds, names its parts once, and its switches toggle or refuse a tap.

use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Role, Toggled};
use framebind_test::{Finder, TestApp};
use framebind_widgets::column;

use super::switch_card;
use crate::control_states::tests::{self, card_app, phone};
use crate::tests::support::theme_probe;

fn app() -> TestApp {
    card_app(switch_card, 1600)
}

fn find(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Switch)
}

fn toggled(app: &mut TestApp, name: &str) -> Option<Toggled> {
    tests::toggled(app, &find(name))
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

/// The left edge, in dp, of the one text that reads `line`.
fn text_x(app: &mut TestApp, line: &str) -> f64 {
    let found: Vec<_> = app
        .tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label && n.value() == Some(line))
        .filter_map(|(_, n)| n.bounds())
        .collect();
    assert_eq!(found.len(), 1, "one {line:?}");
    found[0].x0
}

#[test]
fn the_rows_titles_line_up_with_the_card_lines() {
    let kept = Rc::new(Cell::new(None));
    let probe = Rc::clone(&kept);
    let mut app = TestApp::from_config(phone(1600), move || {
        column((switch_card(), theme_probe(probe)))
    });
    let source = kept.get().expect("the probe was built");
    let row_padding = f64::from(app.update(|| source.get().controls.list.row_padding));
    let line_x = text_x(&mut app, "Off");
    let caption_x = text_x(
        &mut app,
        "A press widens the knob; Tab shows the focus ring.",
    );
    assert!(
        (caption_x - line_x).abs() <= 0.5,
        "the caption starts at {caption_x} dp, the lines at {line_x} dp"
    );
    for name in ["Reduce motion", "Wi-Fi"] {
        // The row's title starts one row padding inside the row's own box.
        let title_x = app.node(&find(name)).bounds_dp.x0 + row_padding;
        assert!(
            (title_x - line_x).abs() <= 0.5,
            "{name}: the title starts at {title_x} dp, the lines at {line_x} dp"
        );
    }
}
