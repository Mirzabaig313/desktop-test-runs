//! The grouped list in the Glass look: an inset group with its own radius and no line or shadow,
//! and coloured icon tiles with a white symbol.

use framebind_core::{Density, Rgba, testing};
use framebind_look_glass::GLASS;
use framebind_render::color::to_linear_premul;
use framebind_render::instances::QuadInstance;
use framebind_test::{TestApp, TestAppConfig};
use framebind_widgets::{
    ColorRole, ListRow, LookInput, Theme, column, icons, list_row, list_section, set_look,
};

const SCALE: f32 = 2.0;

const TILES: [ColorRole; 5] = [
    ColorRole::TileBlue,
    ColorRole::TileOrange,
    ColorRole::TilePurple,
    ColorRole::TileIndigo,
    ColorRole::TileGreen,
];

fn theme(dark: bool, density: Density) -> Theme {
    GLASS.theme(LookInput::new(dark, density, false, false, false))
}

fn premul(c: Rgba) -> [f32; 4] {
    to_linear_premul(c)
}

/// A section of one row per tile role in the Glass look.
fn app(dark: bool, density: Density) -> TestApp {
    let mut app = TestApp::from_config(
        TestAppConfig {
            width_px: 800,
            height_px: 1600,
            scale: SCALE,
            ..TestAppConfig::default()
        },
        || {
            let rows: Vec<ListRow> = TILES
                .iter()
                .map(|role| list_row("Page").icon_tile(icons::LIST, *role))
                .collect();
            // On the page's colour, so the group's own fill is a quad of its own.
            column((list_section("Pages", rows),)).background(ColorRole::Background)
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

#[test]
fn glass_section_has_no_line_or_shadow() {
    for (density, radius) in [(Density::Touch, 26.0), (Density::Compact, 12.0)] {
        for dark in [false, true] {
            let app = app(dark, density);
            let t = theme(dark, density);
            assert_eq!(t.levels.card.radius, radius, "{density:?}");
            let group = quads(&app)
                .into_iter()
                .filter(|q| q.fill == premul(t.colors.surface))
                .max_by(|a, b| a.bounds[3].total_cmp(&b.bounds[3]))
                .expect("the group");
            assert_eq!(group.radii, [radius * SCALE; 4], "{density:?} dark {dark}");
            assert_eq!(group.border_width, 0.0, "no line");
            assert!(
                testing::instances(app.scene()).shadows.is_empty(),
                "no shadow"
            );
        }
    }
}

#[test]
fn glass_tile_draws_its_role_with_a_white_symbol() {
    for (density, side, radius) in [(Density::Touch, 30.0, 8.0), (Density::Compact, 22.0, 6.0)] {
        for dark in [false, true] {
            let app = app(dark, density);
            let c = theme(dark, density).colors;
            let tiles: Vec<QuadInstance> = quads(&app)
                .into_iter()
                .filter(|q| q.bounds[2] == side * SCALE && q.radii == [radius * SCALE; 4])
                .collect();
            assert_eq!(tiles.len(), 5, "{density:?} dark {dark}");
            for (tile, role) in tiles.iter().zip(TILES) {
                assert_eq!(tile.fill, premul(c.get(role)), "{role:?}");
                assert_eq!(tile.border_width, 0.0, "no line on a Glass tile");
            }
            let white = premul(c.on_tile);
            assert_eq!(white, premul(Rgba(255, 255, 255, 255)));
            let symbols = testing::instances(app.scene())
                .glyphs
                .iter()
                .filter(|g| g.color == white)
                .count();
            // In the dark theme the titles are white too.
            if dark {
                assert!(symbols >= 5, "{symbols}");
            } else {
                assert_eq!(symbols, 5, "a white symbol on each tile");
            }
        }
    }
}
