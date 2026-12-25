//! The CPU reference renderer on a gallery scene: the image has the surface's size, shows the
//! clear colour where nothing is drawn, and shows glyphs only when the harness feeds it the
//! atlas upload stream.

use framebind_core::{Rgba, Scene, testing};
use framebind_render::color::to_linear_premul;
use framebind_render::geometry::Size;
use framebind_render::scene::Kind;
use framebind_render::testing::reference::{self, Image, ReferenceAtlases};
use framebind_widgets::default_theme;

use super::super::visible_parts;
use super::{Shown, centre_span};
use crate::scene_set::{Config, SceneId};

/// The List's first frame, drawn at the Pixel 6 configuration in the light theme, with the
/// image the reference makes of it.
fn list_top() -> (Shown, Scene, Image) {
    let mut shown = Shown::new(SceneId::List, Config::PIXEL_6, false);
    let scene = shown.draw(&SceneId::List.frames()[0]);
    let image = shown.render(&scene).image;
    (shown, scene, image)
}

/// The sRGB bytes of an opaque colour.
fn bytes(color: Rgba) -> [u8; 4] {
    [color.0, color.1, color.2, 255]
}

/// The pixel range `x0..x1`, `y0..y1` a `[x, y, w, h]` box covers by pixel centres.
fn pixel_range(b: [f32; 4]) -> (std::ops::Range<u32>, std::ops::Range<u32>) {
    (
        centre_span(b[0], b[0] + b[2], u32::MAX),
        centre_span(b[1], b[1] + b[3], u32::MAX),
    )
}

#[test]
fn the_reference_renders_a_gallery_scene() {
    let (_, scene, image) = list_top();
    let config = Config::PIXEL_6;
    assert_eq!(
        (image.width, image.height),
        (config.width_px, config.height_px)
    );
    assert_eq!(
        image.pixels.len(),
        4 * (config.width_px * config.height_px) as usize
    );
    // A pixel no quad or glyph covers is the clear colour: the List has no shadow or line.
    let counts = scene.instance_counts();
    assert_eq!(counts[Kind::Shadow.index()] + counts[Kind::Line.index()], 0);
    let parts = visible_parts(&scene);
    let covered = |x: u32, y: u32| {
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        parts
            .iter()
            .any(|b| cx >= b[0] && cx < b[0] + b[2] && cy >= b[1] && cy < b[1] + b[3])
    };
    let free = (0..config.height_px)
        .step_by(7)
        .flat_map(|y| (0..config.width_px).step_by(7).map(move |x| (x, y)))
        .find(|&(x, y)| !covered(x, y));
    let (x, y) = free.expect("the List leaves a pixel uncovered");
    assert_eq!(
        image.pixel(x, y),
        bytes(default_theme(false).colors.background)
    );
}

#[test]
fn a_glyph_pixel_differs_from_the_background() {
    let (_, scene, fed) = list_top();
    let colors = default_theme(false).colors;
    let data = testing::instances(&scene);
    let fill = to_linear_premul(colors.surface);
    let row = data
        .quads
        .iter()
        .find(|q| q.fill == fill)
        .expect("the List has a row fill");
    let inside_row = |g: &&framebind_render::instances::GlyphInstance| {
        let (cx, cy) = (
            g.bounds[0] + g.bounds[2] / 2.0,
            g.bounds[1] + g.bounds[3] / 2.0,
        );
        cx >= row.bounds[0]
            && cx < row.bounds[0] + row.bounds[2]
            && cy >= row.bounds[1]
            && cy < row.bounds[1] + row.bounds[3]
    };
    let title: Vec<_> = data.glyphs.iter().filter(inside_row).collect();
    assert!(!title.is_empty(), "the first row has text");
    // The same scene with no atlas draws no glyph: only the row's fill is under the text.
    let config = Config::PIXEL_6;
    let size = Size {
        w: config.width_px,
        h: config.height_px,
    };
    let bare = reference::render(&scene, colors.background, size, &ReferenceAtlases::new()).image;
    let mut differing = 0;
    for g in &title {
        let (xs, ys) = pixel_range(g.bounds);
        for (x, y) in ys.flat_map(|y| xs.clone().map(move |x| (x, y))) {
            assert_eq!(
                bare.pixel(x, y),
                bytes(colors.surface),
                "bare pixel ({x}, {y})"
            );
            differing += u32::from(fed.pixel(x, y) != bare.pixel(x, y));
        }
    }
    assert!(differing > 0, "the glyphs show on the row's fill");
}
