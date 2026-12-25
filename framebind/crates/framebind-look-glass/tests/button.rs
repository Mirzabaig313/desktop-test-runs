//! The quiet controls of the Glass look that rest on `Fill`, a bordered button and a chip, under a
//! mouse pointer: the hover is a step towards the pressed fill, never past it.

use framebind_core::{
    BuildCx, Density, ElementId, PointerEvent, PointerKind, PointerPhase, View, testing,
};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::{ButtonVariant, LookInput, button, chip, column, set_look};

const SCALE: f32 = 2.0;

/// A control named "Go".
type Make = fn(&mut BuildCx) -> ElementId;

/// The control in a column in the Glass look at `density`, in the dark theme when `dark`.
fn app(make: Make, dark: bool, density: Density) -> TestApp {
    let config = TestAppConfig {
        width_px: 800,
        height_px: 1600,
        scale: SCALE,
        ..TestAppConfig::default()
    };
    let mut app = TestApp::from_config(config, move || column((make,)).padding(20.0));
    app.update(|| set_look(GLASS));
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    app
}

/// The red of the control's fill over the look's card, linear, as the renderer blends it. The fills
/// are greys, so one channel tells them apart.
fn shown(app: &TestApp, dark: bool, density: Density) -> f32 {
    let input = LookInput::new(dark, density, false, false, false);
    let card = to_linear_premul(GLASS.theme(input).colors.surface);
    let fill = testing::instances(app.scene())
        .quads
        .iter()
        .map(|q| q.fill)
        .find(|fill| fill[3] > 0.0)
        .expect("the fill");
    fill[0] + card[0] * (1.0 - fill[3])
}

fn assert_hover_stays_short_of_the_press(make: Make) {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let mut app = app(make, dark, density);
            let (x, y) = app.node(&Finder::label("Go")).middle_dp();
            let rest = shown(&app, dark, density);
            app.hover(x, y);
            app.settle();
            let hovered = shown(&app, dark, density);
            let now = app.now_ns();
            let down = PointerEvent::touch(PointerPhase::Down, 0, x * SCALE, y * SCALE, now);
            app.app_mut().pointer(down.with_kind(PointerKind::Mouse));
            app.settle();
            let pressed = shown(&app, dark, density);
            // The share of the way from rest to the press that the hover goes.
            let share = (hovered - rest) / (pressed - rest);
            assert!(
                share > 0.2 && share < 0.8,
                "{density:?}, dark {dark}: {rest} to {hovered} to {pressed}"
            );
        }
    }
}

#[test]
fn a_tonal_hover_stays_short_of_the_press() {
    assert_hover_stays_short_of_the_press(|cx| {
        button("Go")
            .variant(ButtonVariant::Tonal)
            .on_tap(|| {})
            .build(cx)
    });
}

#[test]
fn a_chip_hover_stays_short_of_the_press() {
    assert_hover_stays_short_of_the_press(|cx| chip("Go").on_tap(|| {}).build(cx));
}
