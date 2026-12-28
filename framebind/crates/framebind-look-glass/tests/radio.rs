//! The radio in the Glass look.

use framebind_core::{Density, signal, testing};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul as premul;
use framebind_render::instances::QuadInstance;
use framebind_test::{Finder, TestApp, TestAppConfig};
use framebind_widgets::{ColorRole, LookInput, Theme, column, radio, radio_group, set_look};

const SCALE: f32 = 2.0;
const NAME: &str = "Email";

fn theme(dark: bool, density: Density) -> Theme {
    GLASS.theme(LookInput::new(dark, density))
}

/// A group of two radios with the second one chosen.
fn app(dark: bool, density: Density) -> TestApp {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: SCALE,
            ..TestAppConfig::default()
        },
        || {
            let choice = signal(Some(1_usize));
            column((radio_group([radio(NAME), radio("Phone")])
                .selected(move || choice.get())
                .on_change(move |i| choice.set(Some(i))),))
            .padding(20.0)
        },
    );
    app.update(|| set_look(GLASS));
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    app
}

/// The square quads with a side of `side` dp, top to bottom.
fn squares(app: &TestApp, side: f32) -> Vec<QuadInstance> {
    let mut found: Vec<_> = testing::instances(app.scene())
        .quads
        .into_iter()
        .filter(|q| q.bounds[2..] == [side * SCALE, side * SCALE])
        .collect();
    found.sort_by(|a, b| a.bounds[1].total_cmp(&b.bounds[1]));
    found
}

/// Checks the empty and the chosen ring at `density`: `side` dp wide with a `dot` dp centre.
fn assert_ring(density: Density, side: f32, dot: f32) {
    for dark in [false, true] {
        let mut app = app(dark, density);
        let t = theme(dark, density);
        let style = t.controls.radio;
        assert_eq!((style.size, style.dot_size), (side, dot), "{density:?}");
        assert_eq!(
            t.colors.get(style.border_role),
            t.colors.on_surface_muted,
            "{density:?}: the edge reads at 3:1"
        );
        let rings = squares(&app, side);
        assert_eq!(rings.len(), 2, "{density:?} {dark}: one ring per radio");
        let (off, on) = (rings[0], rings[1]);
        assert_eq!(off.fill, premul(t.colors.surface), "{density:?} {dark}");
        assert_eq!(off.border, premul(t.colors.on_surface_muted));
        assert_eq!(off.border_width, style.line_width * SCALE);
        assert_eq!(off.radii, [side / 2.0 * SCALE; 4], "a circle");
        assert_eq!(
            on.fill,
            premul(t.colors.control_accent),
            "{density:?} {dark}"
        );
        let dots = squares(&app, dot);
        assert_eq!(dots.len(), 1, "{density:?} {dark}: one dot");
        assert_eq!(dots[0].fill, premul(t.colors.get(ColorRole::SwitchKnob)));
        app.assert_at_rest();
    }
}

#[test]
fn glass_compact_draws_the_ring_and_edge() {
    assert_ring(Density::Compact, 16.0, 5.0);
}

#[test]
fn glass_touch_draws_the_ring_at_22_dp() {
    assert_ring(Density::Touch, 22.0, 8.0);
}

#[test]
fn glass_rows_meet_each_density_target() {
    for density in [Density::Touch, Density::Compact] {
        let mut app = app(false, density);
        let target = theme(false, density).controls.min_target;
        for name in [NAME, "Phone"] {
            let b = app.node(&Finder::label(name)).bounds_dp;
            assert!(
                b.y1 - b.y0 >= f64::from(target),
                "{density:?} {name}: {b:?}"
            );
            assert!(
                b.x1 - b.x0 >= f64::from(target),
                "{density:?} {name}: {b:?}"
            );
        }
    }
}
