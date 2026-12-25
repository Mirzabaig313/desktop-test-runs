//! Milestone 2.5 part K: the built-in components a screen of an app is made of, each against
//! the component contract (`docs/component-contract.md`).

use framebind_core::testing::{AppCounts, instances};
use framebind_core::{App, Edges, View};
use framebind_test::{Finder, TestApp, TestAppConfig};

use super::painter;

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

const FRAME_NS: i64 = 16_666_667;

/// An app `w` × 800 dp at `scale` over `root`, painted once.
fn app_at<V: View + 'static>(w: u32, scale: f32, root: impl FnOnce() -> V + 'static) -> App {
    let mut app = App::new(painter(), root);
    app.set_viewport((w as f32 * scale) as u32, (800.0 * scale) as u32, scale);
    app.frame(0).expect("first frame");
    app
}

/// A test app over `root` on a phone 400 × 800 dp at scale 1, so a layout number is dp and a
/// glyph's pixel is a dp, with no bars.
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

/// Draws steady frames and asserts that none touched what could allocate: no reactive node
/// made, nothing measured or laid out again, the same scene in the same room (rule 6, the
/// step-pinning way, as `assert_steady` in `examples/widget-pack/src/tests/mod.rs`), and that the
/// app asks for no frame at rest.
fn assert_steady(app: &mut App) {
    let mut now = 0;
    let mut frame = |app: &mut App| {
        now += FRAME_NS;
        app.repaint_all();
        let drawn = app.frame(now).expect("invalidated");
        assert!(!drawn.wants_next, "asks for no next frame");
        let seen = (
            drawn.scene.instance_counts(),
            drawn.scene.instance_capacities(),
        );
        app.recycle_scene(drawn.scene);
        seen
    };
    // Warm up: the first frames lay the text out, subscribe the reads, grow the scene.
    frame(app);
    let seen = frame(app);
    let nodes = AppCounts::of(app).live_reactive_nodes;
    let (measures, layouts) = (
        AppCounts::of(app).measure_calls,
        AppCounts::of(app).layout_passes,
    );
    for _ in 0..10 {
        assert_eq!(frame(app), seen, "the same scene, in the same room");
    }
    assert_eq!(
        AppCounts::of(app).live_reactive_nodes,
        nodes,
        "no reactive node made"
    );
    assert_eq!(
        AppCounts::of(app).measure_calls,
        measures,
        "nothing measured again"
    );
    assert_eq!(
        AppCounts::of(app).layout_passes,
        layouts,
        "nothing laid out again"
    );
    assert!(app.frame(now + FRAME_NS).is_none(), "no frame at rest");
}

/// The colours of the glyphs of the last frame `app` drew.
fn glyph_colors(app: &TestApp) -> Vec<[f32; 4]> {
    instances(app.scene())
        .glyphs
        .iter()
        .map(|g| g.color)
        .collect()
}

/// Where the glyphs of the last frame `app` drew sit in the atlas: bold glyphs sit elsewhere.
fn glyph_uvs(app: &TestApp) -> Vec<[f32; 4]> {
    instances(app.scene()).glyphs.iter().map(|g| g.uv).collect()
}

/// The box around the glyphs of the last frame `app` drew, as `[left, top, right, bottom]` in px.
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

/// The height of the glyphs of the last frame `app` drew, in px.
fn glyph_height(app: &TestApp) -> f32 {
    let b = glyph_box(app);
    b[3] - b[1]
}

/// The height of the node `find` matches, in dp.
fn height_of(find: Finder) -> impl Fn(&mut TestApp) -> f64 {
    move |app| {
        let b = app.node(&find).bounds_dp;
        b.y1 - b.y0
    }
}

/// Rule 5 of the component contract for a widget built in `app`: dark mode, bold text and a font
/// scale of 2 each change what is drawn and rebuild nothing. `grows` measures something that must
/// get larger at a font scale of 2 (a heading's box: [`height_of`]). Nothing rebuilds when the
/// reactive nodes and elements stay as many as they were and every node `stable` matches keeps
/// its id: a binding that built its children again would give them new ids.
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
