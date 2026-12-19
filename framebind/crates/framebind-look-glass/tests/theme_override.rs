//! A button under a `theme_override` while the Glass look is installed: it draws the override's
//! roles from Glass's own theme, at both densities, and dark mode repaints it with no rebuild.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, Density, ElementId, View, testing};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{ColorRole, LookInput, Theme, button, column, set_look, theme_override};

/// Filled buttons in ink: the theme's text colour, labelled in its surface colour.
fn ink_fill(_: LookInput, base: Theme) -> Theme {
    let mut themed = base;
    themed.colors = base
        .colors
        .with_role(ColorRole::PrimaryFill, base.colors.on_surface)
        .with_role(ColorRole::OnPrimary, base.colors.surface);
    themed
}

fn fills(app: &TestApp) -> Vec<[f32; 4]> {
    testing::instances(app.scene())
        .quads
        .iter()
        .map(|q| q.fill)
        .collect()
}

#[test]
fn a_themed_button_draws_glass_overridden_roles() {
    for density in [Density::Touch, Density::Compact] {
        let builds = Rc::new(Cell::new(0));
        let b = Rc::clone(&builds);
        let config = TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: 2.0,
            ..TestAppConfig::default()
        };
        let mut app = TestApp::from_config(config, move || {
            move |cx: &mut BuildCx| -> ElementId {
                b.set(b.get() + 1);
                column((button("Plain"), theme_override(ink_fill, button("Themed"))))
                    .padding(20.0)
                    .build(cx)
            }
        });
        app.update(|| set_look(GLASS));
        app.app_mut().set_density(density);
        app.settle();
        for dark in [false, true] {
            app.app_mut().set_system_dark(dark);
            app.settle();
            let colors = GLASS
                .theme(LookInput::new(dark, density, false, false, false))
                .colors;
            let drawn = fills(&app);
            assert_ne!(
                colors.on_surface, colors.primary_fill,
                "the fixture differs"
            );
            assert!(
                drawn.contains(&to_linear_premul(colors.primary_fill)),
                "{density:?}, dark {dark}: the plain button in Glass's fill"
            );
            assert!(
                drawn.contains(&to_linear_premul(colors.on_surface)),
                "{density:?}, dark {dark}: the themed one in Glass's ink"
            );
        }
        assert_eq!(builds.get(), 1, "{density:?}: no rebuild");
        app.assert_at_rest();
    }
}
