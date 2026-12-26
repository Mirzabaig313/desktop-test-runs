//! A scene darkened by `Scene::set_darken` against the same scene drawn undarkened with a black
//! quad of the same alpha over it, on the reference, through each of its routings: flat pixels
//! are equal, and a pixel that a translucent write landed on is at most two levels off, since the
//! two forms round at different points. And the colour glyph's colour, not its alpha, is
//! darkened.

use super::*;
use crate::testing::reference::{OpaqueOrdering, render_clamped, render_ordered};

const SURFACE: Size = Size { w: 64, h: 64 };
const CLEAR: Rgba = Rgba(16, 20, 30, 255);
const PAGE: Rgba = Rgba(238, 238, 242, 255);
const CARD: Rgba = Rgba(250, 240, 120, 255);
/// The alpha bytes of the black quad: a first step, a middle, and the navigator's two ends
/// (`round(0.3 * 0.75 * 255)` and `round(0.3 * 255)`).
const BYTES: [u8; 4] = [1, 20, 58, 77];
/// Most levels two pixels of one frame may differ by.
const MOST_LEVELS: u8 = 2;

/// A grey coverage of 200 and a colour texel with an alpha of 200, in 8 texel atlases.
fn atlases() -> ReferenceAtlases {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(8),
        TextureUpload::region(Atlas::Grey, 0, 0, 8, 8, vec![200; 64]),
        TextureUpload::region(Atlas::Color, 0, 0, 8, 8, [90, 160, 220, 200].repeat(64)),
    ]);
    atlases
}

/// A page over the whole surface, then a black shadow with a translucent fill over part of it,
/// an opaque card, a glyph, a colour glyph, a line, and a rounded card with a border. At most
/// two translucent writes land on one pixel.
fn content(s: &mut Scene) {
    s.push_quad(quad(rect(0.0, 0.0, 64.0, 64.0), PAGE));
    s.push_shadow(Shadow {
        bounds: rect(8.0, 8.0, 24.0, 16.0),
        radius: 3.0,
        blur: 3.0,
        color: Rgba(0, 0, 0, 110),
    });
    s.push_quad(quad(rect(14.0, 10.0, 20.0, 12.0), Rgba(240, 200, 60, 140)));
    s.push_quad(quad(rect(40.0, 6.0, 20.0, 20.0), CARD));
    s.push_glyph(Glyph {
        bounds: rect(6.0, 36.0, 12.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(30, 30, 90, 255),
    });
    s.push_color_glyph(ColorGlyph {
        bounds: rect(24.0, 36.0, 12.0, 12.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 255,
    });
    s.push_line(Line {
        from: [6.0, 56.0],
        to: [58.0, 60.0],
        width: 2.0,
        color: Rgba(200, 60, 60, 255),
    });
    s.push_quad(Quad {
        bounds: rect(40.5, 34.25, 20.0, 20.0),
        radii: [6.0; 4],
        fill: Rgba(120, 220, 170, 255),
        border_width: 1.5,
        border: Rgba(30, 90, 60, 255),
    });
}

/// The content under a black quad of alpha `byte` over the whole surface: the form of today's
/// shield.
fn under_a_black_quad(byte: u8) -> Scene {
    let mut s = Scene::default();
    s.set_clear_color(CLEAR);
    content(&mut s);
    s.push_quad(quad(rect(0.0, 0.0, 64.0, 64.0), Rgba(0, 0, 0, byte)));
    s
}

/// The content drawn under the darken of `byte` 1/255 steps, with no black quad.
fn darkened(byte: u8) -> Scene {
    let mut s = Scene::default();
    s.set_clear_color(CLEAR);
    s.set_darken(f32::from(byte) / 255.0);
    content(&mut s);
    s
}

/// The images of `scene` through each routing: the position coordinates, the clamped routing,
/// and the opaque path with depth and in runs.
fn routings(scene: &Scene, atlases: &ReferenceAtlases) -> [(&'static str, Image); 4] {
    let ordered = |ordering| render_ordered(scene, CLEAR, SURFACE, atlases, ordering).image;
    [
        ("render", render(scene, CLEAR, SURFACE, atlases).image),
        (
            "render_clamped",
            render_clamped(scene, CLEAR, SURFACE, atlases).image,
        ),
        ("ordered depth", ordered(OpaqueOrdering::Depth)),
        ("ordered runs", ordered(OpaqueOrdering::Runs)),
    ]
}

/// Pixels inside flat areas: the page, and the opaque card.
const FLAT: [(u32, u32); 6] = [(2, 2), (62, 30), (50, 30), (45, 10), (55, 20), (2, 40)];

#[test]
fn a_darken_matches_the_black_quad_it_replaces() {
    let atlases = atlases();
    for byte in BYTES {
        let blended = routings(&under_a_black_quad(byte), &atlases);
        let darker = routings(&darkened(byte), &atlases);
        for ((routing, a), (_, b)) in blended.iter().zip(&darker) {
            let diff = compare_rgba(&a.pixels, &b.pixels, SURFACE.w);
            assert!(
                diff.max_channel_delta <= MOST_LEVELS,
                "byte {byte}, {routing}: {diff:?}"
            );
            for (x, y) in FLAT {
                assert_eq!(
                    a.pixel(x, y),
                    b.pixel(x, y),
                    "byte {byte}, {routing}, ({x}, {y})"
                );
            }
        }
    }
}

#[test]
fn the_darkened_frame_is_not_the_undarkened_one() {
    // The comparison above is not vacuous: the darken moves flat pixels a long way.
    let atlases = atlases();
    let plain = render(&under_a_black_quad(0), CLEAR, SURFACE, &atlases).image;
    let dark = render(&darkened(77), CLEAR, SURFACE, &atlases).image;
    assert_ne!(plain.pixel(2, 2), dark.pixel(2, 2));
    assert_ne!(plain.pixel(45, 10), dark.pixel(45, 10));
}

#[test]
fn darken_scales_colour_glyph_rgb_but_not_alpha() {
    // The texels of `colour_glyphs_decode_srgb_and_scale_by_opacity`, darkened by byte 77: the
    // premultiplied colour is scaled by the factor and the alpha is not.
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::ColorResize(2),
        TextureUpload::region(
            Atlas::Color,
            0,
            0,
            2,
            1,
            vec![200, 100, 50, 128, 255, 255, 255, 255],
        ),
    ]);
    let mut s = Scene::default();
    s.set_darken(77.0 / 255.0);
    s.push_color_glyph(ColorGlyph {
        bounds: rect(0.0, 0.0, 2.0, 1.0),
        uv: rect(0.0, 0.0, 2.0, 1.0),
        opacity: 200,
    });
    let blue = Rgba(0, 0, 255, 255);
    let image = render(&s, blue, Size { w: 2, h: 1 }, &atlases).image;
    let factor = 1.0 - 77.0 / 255.0;
    let opacity = 200.0 / 255.0;
    let k = (128.0 / 255.0) * opacity;
    assert_eq!(
        image.pixel(0, 0),
        [
            enc(dec(200) * k * factor),
            enc(dec(100) * k * factor),
            enc(dec(50) * k * factor + (1.0 - k)),
            255
        ]
    );
    // Opaque white at opacity 200, darkened: the alpha is `opacity`, so blue shows through by
    // `1 - opacity` all the same.
    assert_eq!(
        image.pixel(1, 0),
        [
            enc(opacity * factor),
            enc(opacity * factor),
            enc(opacity * factor + (1.0 - opacity)),
            255
        ]
    );
}
