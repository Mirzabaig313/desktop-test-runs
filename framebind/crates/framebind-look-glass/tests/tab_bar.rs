//! The tab bar in the Glass look: a capsule of the `Bar` material's glass that floats above the
//! bottom edge, with the label inside the chosen tab's lozenge, at both densities.

use framebind_core::{Density, Edges, Rgba, signal, testing};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul;
use framebind_render::instances::{GlassInstance, QuadInstance};
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{
    ColorRole, LookInput, Material, MaterialRole, RADIUS, Theme, column, icon, icons, set_look,
    spacer, tab_bar,
};

const SCALE: f32 = 2.0;
const WIDTH_DP: f32 = 400.0;
const HEIGHT_DP: f32 = 800.0;

fn theme(dark: bool, density: Density) -> Theme {
    GLASS.theme(LookInput::new(dark, density, false, false, false))
}

fn premul(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

/// A bar of four tabs at the bottom of a phone-sized window, in the Glass look at `density`.
fn app(dark: bool, density: Density, safe_bottom: f32) -> TestApp {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: (WIDTH_DP * SCALE) as u32,
            height_px: (HEIGHT_DP * SCALE) as u32,
            scale: SCALE,
            safe_area: Edges {
                bottom: safe_bottom,
                ..Edges::default()
            },
            ..TestAppConfig::default()
        },
        || {
            let selected = signal(0_usize);
            column((
                spacer(),
                tab_bar(selected)
                    .tab("Home", |t| t.icon(icons::HOUSE))
                    .tab("Pages", |t| t.icon(icons::LAYOUT_GRID))
                    .tab("Fields", |t| t.icon(icons::TEXT_CURSOR_INPUT))
                    .tab("Lab", |t| t.icon(icons::FLASK_CONICAL)),
            ))
        },
    );
    app.update(|| set_look(GLASS));
    app.app_mut().set_density(density);
    app.app_mut().set_system_dark(dark);
    app.settle();
    app
}

fn glass_of_size(app: &TestApp, width_dp: f32, height_dp: f32) -> Option<GlassInstance> {
    testing::instances(app.scene())
        .glass
        .into_iter()
        .find(|g| g.bounds[2] == width_dp * SCALE && g.bounds[3] == height_dp * SCALE)
}

fn quad_of_size(app: &TestApp, width_dp: f32, height_dp: f32) -> Option<QuadInstance> {
    testing::instances(app.scene())
        .quads
        .into_iter()
        .find(|q| q.bounds[2] == width_dp * SCALE && q.bounds[3] == height_dp * SCALE)
}

#[test]
fn glass_bar_is_a_capsule_of_glass() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let t = theme(dark, density);
            let style = t.controls.tab_bar;
            assert_eq!((style.height, style.side_inset), (62.0, 21.0));
            let Material::Glass(glass) = t.materials.get(MaterialRole::Bar) else {
                panic!("the Bar material is glass in the Glass look");
            };
            let app = app(dark, density, 0.0);
            let bar = glass_of_size(&app, WIDTH_DP - 2.0 * style.side_inset, style.height)
                .expect("the capsule");
            assert_eq!(
                bar.fallback,
                premul(glass.anchors[2].fallback),
                "{density:?} dark {dark}"
            );
            assert_ne!(
                bar.tone,
                [0.0, 1.0, 0.0, 1.0],
                "glass of the model, {density:?} dark {dark}"
            );
            assert_eq!(bar.radii, [RADIUS.full * SCALE; 4]);
            assert_eq!(bar.bounds[0], style.side_inset * SCALE, "from the sides");
            assert_eq!(
                bar.bounds[1] + bar.bounds[3],
                (HEIGHT_DP - style.bottom_inset) * SCALE,
                "floats above the bottom edge"
            );
        }
    }
}

#[test]
fn glass_bar_rests_above_a_larger_safe_area() {
    let style = theme(false, Density::Touch).controls.tab_bar;
    let app = app(false, Density::Touch, 40.0);
    let bar =
        glass_of_size(&app, WIDTH_DP - 2.0 * style.side_inset, style.height).expect("the capsule");
    assert_eq!(bar.bounds[1] + bar.bounds[3], (HEIGHT_DP - 40.0) * SCALE);
}

#[test]
fn glass_chosen_tab_is_a_fill_lozenge() {
    for density in [Density::Touch, Density::Compact] {
        for dark in [false, true] {
            let t = theme(dark, density);
            let style = t.controls.tab_bar;
            let app = app(dark, density, 0.0);
            let tab_width = (WIDTH_DP - 2.0 * style.side_inset) / 4.0;
            let lozenge = quad_of_size(&app, tab_width, style.pill_height).expect("the lozenge");
            assert_eq!(
                lozenge.fill,
                premul(t.colors.fill),
                "{density:?} dark {dark}"
            );
            assert_eq!(lozenge.radii, [style.pill_height / 2.0 * SCALE; 4]);
            let count = |role: ColorRole| {
                let mut reference = TestApp::from_config(
                    TestAppConfig {
                        width_px: 200,
                        height_px: 200,
                        scale: 1.0,
                        ..TestAppConfig::default()
                    },
                    move || column((icon(icons::HOUSE).size(22.0).color(role),)),
                );
                reference.update(|| set_look(GLASS));
                reference.app_mut().set_density(density);
                reference.app_mut().set_system_dark(dark);
                reference.settle();
                let want = testing::instances(reference.scene()).glyphs[0].color;
                testing::instances(app.scene())
                    .glyphs
                    .iter()
                    .filter(|g| g.color == want)
                    .count()
            };
            // "Home" is four letters and an icon in the accent; the other three tabs rest.
            assert!(
                count(ColorRole::Primary) >= 5,
                "the chosen tab, {density:?}"
            );
            assert!(count(ColorRole::OnSurface) >= 3 * 2, "the others rest");
            assert_eq!(count(ColorRole::OnSurfaceMuted), 0, "no Soft rest colour");
        }
    }
}
