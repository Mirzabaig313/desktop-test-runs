//! The gallery's tab shell under the Glass look's floating bar: the page ends where the capsule's
//! box starts, and the capsule floats above the bottom edge by the look's inset.

use framebind_core::{Density, Edges};
use framebind_gallery::{Layout, gallery_with_looks};
use framebind_look_glass::GLASS;
use framebind_test::accesskit::Role;
use framebind_test::{Finder, TestApp, TestAppConfig};

const SCALE: f32 = 2.0;
const WIDTH_DP: f32 = 400.0;
const HEIGHT_DP: f32 = 800.0;
/// The gesture inset at the bottom, in dp: below the capsule's own 26 dp margin.
const SAFE_BOTTOM_DP: f32 = 24.0;

/// The gallery in the Glass look and layout at `density`, in a phone-sized window.
fn gallery(density: Density) -> TestApp {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: (WIDTH_DP * SCALE) as u32,
            height_px: (HEIGHT_DP * SCALE) as u32,
            scale: SCALE,
            safe_area: Edges {
                bottom: SAFE_BOTTOM_DP,
                ..Edges::default()
            },
            ..TestAppConfig::default()
        },
        || gallery_with_looks(GLASS, GLASS, Layout::Glass),
    );
    app.app_mut().set_density(density);
    app.settle();
    app
}

#[test]
fn the_page_ends_where_the_glass_capsule_starts() {
    for density in [Density::Touch, Density::Compact] {
        let mut app = gallery(density);
        let bar = app.node(&Finder::label("Tabs")).bounds_dp;
        let page = app.node(&Finder::role(Role::ScrollView)).bounds_dp;
        assert!(
            (bar.y0 - page.y1).abs() < 0.5,
            "{density:?}: the page ends at {} and the capsule starts at {}",
            page.y1,
            bar.y0
        );
        // The capsule floats above the bottom edge by its margin, which the gesture inset does
        // not exceed, and is narrower than the window.
        let gap = f64::from(HEIGHT_DP) - bar.y1;
        assert!(
            (gap - 26.0).abs() < 0.5,
            "{density:?}: {gap} dp above the edge"
        );
        assert!(
            bar.x1 - bar.x0 < f64::from(WIDTH_DP) - 2.0 * 20.0,
            "{density:?}"
        );
    }
}
