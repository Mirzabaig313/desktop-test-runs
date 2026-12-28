//! The checkbox in the Glass look.

use framebind_core::{Density, signal, testing};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul as premul;
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::{LookInput, Theme, checkbox, column, set_look};

const SCALE: f32 = 2.0;
const NAME: &str = "Remember me";

fn theme(dark: bool, density: Density) -> Theme {
    GLASS.theme(LookInput::new(dark, density))
}

/// An empty checkbox.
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
            column((checkbox(NAME)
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

fn box_quad(app: &TestApp, side: f32) -> QuadInstance {
    testing::instances(app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2..] == [side * SCALE, side * SCALE])
        .expect("the box")
}

/// Checks the box at `density`, unchecked and checked.
fn assert_box(density: Density, side: f32) {
    for dark in [false, true] {
        let mut app = app(dark, density);
        let t = theme(dark, density);
        let style = t.controls.checkbox;
        assert_eq!(style.box_size, side, "{density:?}");
        let off = box_quad(&app, side);
        assert_eq!(off.fill, premul(t.colors.surface), "{density:?} {dark}");
        assert_eq!(off.border, premul(t.colors.get(style.border_role)));
        assert_eq!(off.border_width, style.line_width * SCALE);
        assert_eq!(off.radii, [style.radius * SCALE; 4]);
        app.tap(&Finder::label(NAME));
        app.settle();
        let on = box_quad(&app, side);
        assert_eq!(
            on.fill,
            premul(t.colors.control_accent),
            "{density:?} {dark}"
        );
        app.assert_at_rest();
    }
}

#[test]
fn glass_compact_box_is_16_dp() {
    assert_box(Density::Compact, 16.0);
}

#[test]
fn glass_touch_draws_the_box_at_22_dp() {
    assert_box(Density::Touch, 22.0);
    let t = theme(false, Density::Touch);
    let style = t.controls.checkbox;
    assert_eq!(
        t.colors.get(style.border_role),
        t.colors.on_surface_muted,
        "an edge that reads at 3:1"
    );
}

#[test]
fn glass_line_meets_each_density_target() {
    for density in [Density::Touch, Density::Compact] {
        let mut app = app(false, density);
        let b = app.node(&Finder::label(NAME)).bounds_dp;
        let target = theme(false, density).controls.min_target;
        assert!(b.y1 - b.y0 >= f64::from(target), "{density:?}: {b:?}");
    }
}
