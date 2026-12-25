//! S9, the island dialog: its part-way frame draws the shape part way from the pill to the
//! card with none of the dialog's content, and its settled frame is S3's settled dialog frame.

use framebind_core::testing;
use framebind_core::{Edges, Scene};
use framebind_render::color::to_linear_premul;
use framebind_render::instances::QuadInstance;
use framebind_widgets::default_theme;

use super::super::visible_glyphs;
use super::{at_every_config_and_theme, fingerprint, frames, named};
use crate::scene_set::{Config, SAFE_AREA, SceneId};

/// The pill's height, in dp, and its gap below the safe area's top. They mirror the private
/// constants of the same names in `crates/framebind-widgets/src/dialog/island/mod.rs`, so a tuning
/// change there updates both.
const PILL_HEIGHT_DP: f32 = 36.0;
const PILL_GAP_DP: f32 = 8.0;

/// The last quad in the dialog's colour, the sheet material's (`Surface` in the light theme,
/// `Fill` in the dark one): the dialog's shape or card, drawn above the page.
fn dialog_surface(scene: &Scene, dark: bool) -> QuadInstance {
    let t = default_theme(dark);
    let role = match t.materials.sheet {
        framebind_widgets::Material::Solid(role) => role,
        _ => framebind_widgets::ColorRole::Surface,
    };
    let surface = to_linear_premul(t.colors.get(role));
    testing::instances(scene)
        .quads
        .into_iter()
        .rfind(|q| q.fill == surface)
        .expect("a surface quad")
}

/// The pill's bottom edge in px.
fn pill_bottom_px(config: Config) -> f32 {
    let Edges { top, .. } = SAFE_AREA;
    (top + PILL_GAP_DP + PILL_HEIGHT_DP) * config.scale
}

#[test]
fn part_way_shape_is_between_pill_and_card() {
    at_every_config_and_theme(|config, dark| {
        let f = frames(SceneId::IslandDialog, config, dark);
        let card = dialog_surface(named(&f, "settled"), dark).bounds;
        let shape = dialog_surface(named(&f, "part way"), dark).bounds;
        let pill = pill_bottom_px(config);
        let share = (shape[1] + shape[3] - pill) / (card[1] + card[3] - pill);
        assert!(
            (0.37..0.40).contains(&share),
            "{} dark={dark}: the shape's bottom edge is {share} of its travel",
            config.name
        );
        assert!(shape[3] < card[3] && shape[2] < card[2], "{shape:?}");
    });
}

#[test]
fn part_way_draws_none_of_the_content() {
    at_every_config_and_theme(|config, dark| {
        let island = frames(SceneId::IslandDialog, config, dark);
        let sheets = frames(SceneId::StackedSheets, config, dark);
        let page = visible_glyphs(named(&sheets, "sheet"));
        assert_eq!(
            visible_glyphs(named(&island, "part way")),
            page,
            "{} dark={dark}: only the page's glyphs",
            config.name
        );
        assert!(
            visible_glyphs(named(&island, "settled")) > page,
            "the settled dialog has its text"
        );
    });
}

#[test]
fn the_settled_frame_is_the_settled_platform_dialog() {
    at_every_config_and_theme(|config, dark| {
        let island = frames(SceneId::IslandDialog, config, dark);
        let sheets = frames(SceneId::StackedSheets, config, dark);
        assert_eq!(
            fingerprint(named(&island, "settled")),
            fingerprint(named(&sheets, "dialog")),
            "{} dark={dark}",
            config.name
        );
    });
}
