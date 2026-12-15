//! The switch in the Glass look: green and a 61 x 28 track with a pill knob on the iPhone, the
//! 36 x 16 mini switch of a grouped form on the Mac.

use framebind_core::{Density, Rgba, signal, testing};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul;
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::{LookInput, Theme, column, set_look, switch};

const SCALE: f32 = 2.0;
const NAME: &str = "Wi-Fi";

fn theme(dark: bool, density: Density) -> Theme {
    GLASS.theme(LookInput::new(dark, density, false, false, false))
}

fn premul(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

/// A switch, off, in a column in the Glass look at `density`, in the dark theme when `dark`.
fn app(dark: bool, density: Density) -> TestApp {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: SCALE,
            ..TestAppConfig::default()
        },
        || {
            let on = signal(false);
            column((switch(NAME)
                .toggled(move || on.get())
                .on_change(move |value| on.set(value)),))
            .padding(20.0)
        },
    );
    app.update(|| set_look(GLASS));
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    app
}

fn quads(app: &TestApp) -> Vec<QuadInstance> {
    testing::instances(app.scene()).quads
}

fn quad_in(app: &TestApp, fill: Rgba) -> Option<QuadInstance> {
    quads(app).into_iter().find(|q| q.fill == premul(fill))
}

fn toggle(app: &mut TestApp) {
    app.tap(&Finder::label(NAME));
    app.settle();
}

#[test]
fn glass_switch_is_green_when_on() {
    for dark in [false, true] {
        let colors = theme(dark, Density::Touch).colors;
        let mut app = app(dark, Density::Touch);
        assert_ne!(
            colors.switch_on, colors.control_accent,
            "green, not the accent"
        );
        let off = quad_in(&app, colors.switch_off).expect("the off track");
        assert_eq!(off.bounds[2..], [61.0 * SCALE, 28.0 * SCALE], "dark {dark}");
        let knob = quad_in(&app, colors.switch_knob).expect("the knob");
        assert_eq!(knob.bounds[2..], [38.0 * SCALE, 24.0 * SCALE], "a pill");
        toggle(&mut app);
        let on = quad_in(&app, colors.switch_on).expect("the on track");
        assert_eq!(on.bounds[2..], [61.0 * SCALE, 28.0 * SCALE]);
        assert!(quad_in(&app, colors.switch_off).is_none(), "dark {dark}");
        app.assert_at_rest();
    }
}

#[test]
fn glass_compact_switch_is_a_mini_switch() {
    for dark in [false, true] {
        let colors = theme(dark, Density::Compact).colors;
        let mut app = app(dark, Density::Compact);
        let off = quad_in(&app, colors.switch_off).expect("the off track");
        assert_eq!(off.bounds[2..], [36.0 * SCALE, 16.0 * SCALE], "dark {dark}");
        let knob = quad_in(&app, colors.switch_knob).expect("the knob");
        assert_eq!(knob.bounds[2..], [21.0 * SCALE, 13.0 * SCALE], "a pill");
        assert_eq!(knob.bounds[0] - off.bounds[0], 1.5 * SCALE, "the inset");
        assert!(
            quads(&app)
                .iter()
                .all(|q| q.bounds[2..] != [16.0 * SCALE; 2]),
            "no checkbox"
        );
        toggle(&mut app);
        let on = quad_in(&app, colors.switch_on).expect("the on track");
        assert_eq!(on.bounds[2..], [36.0 * SCALE, 16.0 * SCALE]);
        let knob = quad_in(&app, colors.switch_knob).expect("the knob");
        let end = (on.bounds[0] + on.bounds[2]) - (knob.bounds[0] + knob.bounds[2]);
        assert!((end - 1.5 * SCALE).abs() < 0.5, "at the far end: {end}");
        app.assert_at_rest();
    }
}
