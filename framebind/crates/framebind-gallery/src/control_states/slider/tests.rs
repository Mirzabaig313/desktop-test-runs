//! The slider card builds, names each slider once with its value, and its continuous slider
//! writes its value line.

use accesskit::Role;
use framebind_core::{Key, KeyEvent, Modifiers};
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::column;

use super::slider_card;

fn app() -> TestApp {
    TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: 2.0,
            ..TestAppConfig::default()
        },
        || column((slider_card(),)),
    )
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
    assert!(app.shows(&find("Volume")), "the section builds the card");
}
