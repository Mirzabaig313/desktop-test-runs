//! The Drawing page's Layout card: its panels in one column in a compact window and in two from
//! medium on, with a line that names the class. Its Theme override card: one button in the look's
//! theme and one in a theme of its own, both following dark mode.

use framebind_core::WidthClass;
use framebind_render::color::to_linear_premul;
use framebind_test::TestApp;
use framebind_widgets::default_theme;

use super::motion_page::{button, lines, page};
use super::{SCALE, W};
use crate::drawing;

/// A screen tall enough that a whole page is in the accessibility tree.
const TALL_PX: u32 = 40_000;

/// The top and bottom edges of the one text that reads `line`, in dp.
fn edges(app: &mut TestApp, line: &str) -> (f64, f64) {
    let found = lines(app, line);
    assert_eq!(found.len(), 1, "one {line:?}");
    let b = found[0].bounds().expect("a text with bounds");
    (b.y0, b.y1)
}

/// Gives the window `width_dp` and lets it settle.
fn resize(app: &mut TestApp, width_dp: f32) {
    app.app_mut()
        .set_viewport((width_dp * SCALE) as u32, TALL_PX, SCALE);
    app.settle();
}

#[test]
fn the_layout_card_switches_columns_by_class() {
    let mut app = page(TALL_PX, drawing::screen);
    let [notes, secrets] = drawing::PANELS;
    let phone_dp = W as f32 / SCALE;
    assert!(phone_dp < 600.0, "the phone is compact");
    let compact = drawing::class_line(WidthClass::Compact);
    assert_eq!(lines(&mut app, compact).len(), 1, "it names the class");
    assert!(
        edges(&mut app, secrets).0 > edges(&mut app, notes).1,
        "one column"
    );

    resize(&mut app, 700.0);
    assert!(lines(&mut app, compact).is_empty());
    let medium = drawing::class_line(WidthClass::Medium);
    assert_eq!(lines(&mut app, medium).len(), 1, "it names the new class");
    assert_eq!(
        edges(&mut app, secrets).0,
        edges(&mut app, notes).0,
        "two columns"
    );
    app.assert_steady();

    resize(&mut app, phone_dp);
    assert_eq!(lines(&mut app, compact).len(), 1, "and back");
    assert!(edges(&mut app, secrets).0 > edges(&mut app, notes).1);
}

/// The fill of the quad drawn over the button named `name`.
fn button_fill(app: &mut TestApp, name: &str) -> [f32; 4] {
    let b = app.node(&button(name)).bounds_dp;
    let near = |px: f32, dp: f64| (f64::from(px / SCALE) - dp).abs() < 0.5;
    let quads = framebind_core::testing::instances(app.scene()).quads;
    quads
        .iter()
        .find(|q| {
            near(q.bounds[0], b.x0)
                && near(q.bounds[1], b.y0)
                && near(q.bounds[2], b.x1 - b.x0)
                && near(q.bounds[3], b.y1 - b.y0)
        })
        .map(|q| q.fill)
        .unwrap_or_else(|| panic!("a quad under {name:?}"))
}

#[test]
fn the_theme_override_card_themes_one_button() {
    let mut app = page(TALL_PX, drawing::screen);
    let [plain, own] = drawing::OVERRIDE_BUTTONS;
    for dark in [false, true] {
        app.app_mut().set_system_dark(dark);
        app.settle();
        let colors = default_theme(dark).colors;
        assert_eq!(
            button_fill(&mut app, plain),
            to_linear_premul(colors.primary_fill),
            "the look's own, dark {dark}"
        );
        assert_eq!(
            button_fill(&mut app, own),
            to_linear_premul(colors.on_surface),
            "in ink, dark {dark}"
        );
        app.assert_steady();
    }
}
