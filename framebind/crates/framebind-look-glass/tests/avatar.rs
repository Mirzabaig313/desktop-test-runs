//! The avatar in the Glass look: the look's 40 and 22 dp circle with its hairline, and the accent
//! circle with a white check when selected.

use framebind_core::{Density, Rgba, signal, testing};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul;
use framebind_render::instances::QuadInstance;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{LookInput, Theme, avatar, column, set_look};

const SCALE: f32 = 2.0;

fn theme(dark: bool, density: Density) -> Theme {
    GLASS.theme(LookInput::new(dark, density, false, false, false))
}

fn premul(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

fn app(dark: bool, density: Density, chosen: bool) -> TestApp {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: SCALE,
            ..TestAppConfig::default()
        },
        move || {
            let on = signal(chosen);
            column((avatar("AB").selected(move || on.get()),))
        },
    );
    app.update(|| set_look(GLASS));
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    app
}

fn circle(app: &TestApp, side: f32) -> Option<QuadInstance> {
    testing::instances(app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2] == side * SCALE && q.bounds[3] == side * SCALE)
}

#[test]
fn glass_avatar_takes_the_looks_size_and_line() {
    for (density, side) in [(Density::Touch, 40.0), (Density::Compact, 22.0)] {
        for dark in [false, true] {
            let t = theme(dark, density);
            assert_eq!(t.controls.list.avatar_size, side);
            let q = circle(&app(dark, density, false), side).expect("the circle");
            assert_eq!(q.radii, [side / 2.0 * SCALE; 4], "{density:?} dark {dark}");
            assert_eq!(q.fill, premul(t.colors.fill));
            assert_eq!(q.border, premul(t.colors.separator));
            assert_eq!(q.border_width, 0.5 * SCALE, "a hairline");
        }
    }
}

#[test]
fn glass_selected_avatar_is_the_accent_with_a_white_check() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let t = theme(dark, density);
            let app = app(dark, density, true);
            let q = circle(&app, t.controls.list.avatar_size).expect("the circle");
            assert_eq!(
                q.fill,
                premul(t.colors.primary_fill),
                "{density:?} dark {dark}"
            );
            let white = premul(t.colors.on_primary);
            let checks = testing::instances(app.scene())
                .glyphs
                .iter()
                .filter(|g| g.color == white)
                .count();
            assert_eq!(checks, 1, "one check");
        }
    }
}
