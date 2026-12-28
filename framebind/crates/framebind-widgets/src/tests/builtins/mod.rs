//! The built-in components a screen of an app is made of.

use accesskit::Node;
use framebind_core::testing::instances;
use framebind_core::{Edges, View};
use framebind_test::{Finder, TestApp, TestAppConfig};

use super::{FRAME, app_at, assert_steady, glyph_colors, painter};

mod caption;
mod card;
mod empty_state;
mod labelled;
mod live_text;
mod notice;
mod overlay_traps;
mod safe_area;
mod scaffold;
mod sensitive_text;
mod show_when;
mod spinner_text;
mod text_value;
mod text_weight;
mod top_bar;
mod two_apps;

/// A phone of 400 × 800 dp at scale 1, so a pixel is a dp, with no bars.
fn phone_app<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> TestApp {
    let config = TestAppConfig {
        width_px: 400,
        height_px: 800,
        scale: 1.0,
        safe_area: Edges::default(),
        ..TestAppConfig::default()
    };
    TestApp::from_config(config, root)
}

/// Where the glyphs of the last frame sit in the atlas: bold glyphs sit elsewhere.
fn glyph_uvs(app: &TestApp) -> Vec<[f32; 4]> {
    instances(app.scene()).glyphs.iter().map(|g| g.uv).collect()
}

/// The box around the glyphs of the last frame, as `[left, top, right, bottom]` in px.
fn glyph_box(app: &TestApp) -> [f32; 4] {
    let glyphs = instances(app.scene()).glyphs;
    let edge = |pick: fn(&[f32; 4]) -> f32, fold: fn(f32, f32) -> f32, from: f32| {
        glyphs.iter().map(|g| pick(&g.bounds)).fold(from, fold)
    };
    [
        edge(|b| b[0], f32::min, f32::MAX),
        edge(|b| b[1], f32::min, f32::MAX),
        edge(|b| b[0] + b[2], f32::max, f32::MIN),
        edge(|b| b[1] + b[3], f32::max, f32::MIN),
    ]
}

fn glyph_height(app: &TestApp) -> f32 {
    let b = glyph_box(app);
    b[3] - b[1]
}

fn height_of(find: Finder) -> impl Fn(&mut TestApp) -> f64 {
    move |app| {
        let b = app.node(&find).bounds_dp;
        b.y1 - b.y0
    }
}

/// Asserts that dark mode, bold text and a font scale of 2 each change what is drawn and rebuild
/// nothing. `grows` measures something that must get larger at a font scale of 2. A rebuild would
/// give the nodes `stable` matches new ids.
fn assert_follows_theme_without_rebuild(
    app: &mut TestApp,
    grows: impl Fn(&mut TestApp) -> f64,
    stable: &[Finder],
) {
    let ids = |app: &mut TestApp| -> Vec<_> { stable.iter().map(|f| app.node(f).id).collect() };
    let (ids_before, counts, plain) = (ids(app), app.counts(), grows(app));
    let colors = glyph_colors(app);
    let unchanged = |app: &mut TestApp, what: &str| {
        let now = app.counts();
        assert_eq!(
            now.live_reactive_nodes, counts.live_reactive_nodes,
            "{what}: nodes"
        );
        assert_eq!(now.live_elements, counts.live_elements, "{what}: elements");
        assert_eq!(ids(app), ids_before, "{what}: the same elements");
    };

    app.app_mut().set_system_dark(true);
    app.frame();
    assert_ne!(colors, glyph_colors(app), "dark mode changes the colours");
    unchanged(app, "dark mode");

    let regular = glyph_uvs(app);
    app.app_mut().set_font_weight_adjustment(300);
    app.frame();
    assert_ne!(regular, glyph_uvs(app), "bold text draws other glyphs");
    unchanged(app, "bold text");

    app.app_mut().set_font_scale(2.0);
    app.frame();
    assert!(grows(app) > plain, "a larger font makes it larger");
    unchanged(app, "font scale");
}

/// The nodes of the tree that say `words`, as their label or their value.
fn saying(app: &mut TestApp, words: &str) -> Vec<Node> {
    app.tree()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(words) || n.value() == Some(words))
        .map(|(_, n)| n.clone())
        .collect()
}
