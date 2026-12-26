//! A page cut into strips gives the glass the pixels a page in one piece does.

use super::super::pass::{render_glass, render_on_whole_pages};
use crate::backend::{Atlas, TextureUpload};
use crate::color::Rgba;
use crate::damage::FrameFacts;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
use crate::geometry::{Rect, Size};
use crate::picture_plan::PictureStamps;
use crate::scene::{Glass, Glyph, Line, Quad, Scene, Shadow};
use crate::test_support::{glass_at, rect};
use crate::testing::reference::{Image, ReferenceAtlases};

const CLEAR: Rgba = Rgba(250, 250, 252, 255);

fn quad(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [5.0; 4],
        fill,
        border_width: 2.0,
        border: Rgba(20, 20, 30, 255),
    }
}

/// A page of rows of many colours down `size`, with a line, a glyph, a shadow and a card that each lie
/// across many of them, so across every place a page is cut at.
fn content(size: Size) -> Scene {
    let (w, h) = (size.w as f32, size.h as f32);
    let mut scene = Scene::default();
    for i in 0..size.h / 17 {
        let shade = Rgba((37 * i % 256) as u8, (91 * i % 256) as u8, 90, 255);
        scene.push_quad(quad(rect(3.5, 17.0 * i as f32 + 0.25, w, 9.5), shade));
    }
    scene.push_shadow(Shadow {
        bounds: rect(30.0, 90.0, 40.0, h - 180.0),
        radius: 6.0,
        blur: 9.0,
        color: Rgba(0, 0, 0, 160),
    });
    scene.push_quad(quad(rect(40.0, 100.0, 12.0, h - 200.0), CLEAR));
    scene.push_line(Line {
        from: [8.0, 60.0],
        to: [88.0, h - 20.0],
        width: 3.0,
        color: Rgba(200, 30, 60, 255),
    });
    scene.push_glyph(Glyph {
        bounds: rect(60.0, 110.0, 24.0, h - 160.0),
        uv: rect(1.0, 1.0, 8.0, 8.0),
        color: Rgba(10, 60, 180, 255),
    });
    scene
}

fn atlases() -> ReferenceAtlases {
    let mut atlases = ReferenceAtlases::new();
    let texels = (0..64u32).map(|i| (i * 53 % 256) as u8).collect();
    atlases.apply(&[
        TextureUpload::Resize(16),
        TextureUpload::region(Atlas::Grey, 1, 1, 8, 8, texels),
    ]);
    atlases
}

/// Glass on `bounds` over [`content`], with a bar across the top when `bar` says so: the frame, the same
/// frame with every page drawn whole, and how many strips the surface's page has and how many lie in a row.
fn drawn(size: Size, bounds: Rect, bar: bool) -> ([Image; 2], [usize; 2]) {
    let glass = |bounds: Rect| Glass {
        blur_px: 6.0,
        sharp_px: 1.0,
        ..glass_at(bounds)
    };
    let mut scene = content(size);
    scene.push_glass(glass(bounds));
    if bar {
        scene.push_glass(glass(rect(0.0, 0.0, size.w as f32, 20.0)));
    }
    let facts = FrameFacts {
        surface: size,
        clear: CLEAR,
        atlas_uploaded: false,
    };
    let mut plan = GlassPlan::new();
    plan.make(
        (&scene, &PictureStamps::ALL),
        facts,
        &mut BackdropKeys::new(),
    );
    assert_eq!(plan.layers().len(), 1, "both read the page alone");
    let strips: Vec<u32> = (0..)
        .map_while(|i| Some(plan.strip(0, i)?.place.x))
        .collect();
    let in_a_row = 1 + strips.iter().skip(1).take_while(|&&x| x > 0).count();
    let atlases = atlases();
    let images = [
        render_glass(&scene, CLEAR, size, &atlases),
        render_on_whole_pages(&scene, (CLEAR, size), &atlases),
    ];
    (images, [strips.len(), in_a_row])
}

#[test]
fn a_page_in_strips_shows_no_seam() {
    // The strips side by side, under a bar that makes the target wider, and one after another, on a page
    // of more than 1,024 rows alone. Odd places, so that the reach starts and ends inside a half-size
    // texel. What the page held before is magenta, which no pixel here is.
    for (h, bar, cut) in [
        (601, false, [1, 1]),
        (601, true, [3, 3]),
        (1201, false, [2, 1]),
        (1201, true, [5, 5]),
    ] {
        let size = Size { w: 640, h };
        let bounds = rect(21.0, 61.0, 61.0, h as f32 - 81.0);
        let ([strips, whole], is_cut) = drawn(size, bounds, bar);
        assert_eq!(is_cut, cut, "{h} rows, a bar {bar}");
        let apart = strips.pixels.iter().zip(&whole.pixels);
        let first = apart.enumerate().find(|(_, (a, b))| a != b);
        let at = first.map(|(byte, _)| (byte as u32 / 4 % size.w, byte as u32 / 4 / size.w));
        assert_eq!(at, None, "the first pixel apart, {h} rows, a bar {bar}");
    }
}
