//! The slider card builds, names each slider once with its value, and its continuous slider
//! writes its value line.

use accesskit::Role;
use framebind_core::{Key, KeyEvent, Modifiers};
use framebind_test::{Finder, TestApp};

use super::slider_card;
use crate::control_states::tests::card_app;

fn app() -> TestApp {
    card_app(slider_card, 1600)
}

fn find(name: &str) -> Finder {
    Finder::label(name).and_role(Role::Slider)
}

/// Whether a text node reads `line`: a text's words are its node's value.
fn shows_line(app: &mut TestApp, line: &str) -> bool {
    app.tree()
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Label && n.value() == Some(line))
}

#[test]
fn every_slider_is_labelled_with_its_value() {
    let mut app = app();
    assert_eq!(app.nodes(&Finder::role(Role::Slider)).len(), 3);
    for (name, value, disabled) in [
        ("Volume", "40%", false),
        ("Rating", "30%", false),
        ("Brightness", "60%", true),
    ] {
        assert_eq!(app.value_of(&find(name)).as_deref(), Some(value), "{name}");
        assert_eq!(app.node(&find(name)).disabled, disabled, "{name}");
        assert_eq!(app.nodes(&Finder::label(name)).len(), 1, "{name} read once");
    }
    assert!(shows_line(&mut app, "Value 0.40"), "the value line");
}

#[test]
fn a_key_moves_the_value_line() {
    let mut app = app();
    let key = |app: &mut TestApp, key: Key| {
        app.app_mut()
            .key_event(KeyEvent::new(key, Modifiers::default()))
    };
    assert!(key(&mut app, Key::Tab), "Volume takes the focus first");
    assert!(key(&mut app, Key::Right));
    app.settle();
    assert_eq!(app.value_of(&find("Volume")).as_deref(), Some("45%"));
    assert!(shows_line(&mut app, "Value 0.45"));
}

#[test]
fn the_disabled_slider_refuses_a_drag() {
    let mut app = app();
    let b = app.node(&find("Brightness")).bounds_dp;
    let y = ((b.y0 + b.y1) / 2.0) as f32;
    app.drag((b.x1 as f32 - 30.0, y), (b.x0 as f32 + 30.0, y), 6);
    app.settle();
    assert_eq!(app.value_of(&find("Brightness")).as_deref(), Some("60%"));
}
