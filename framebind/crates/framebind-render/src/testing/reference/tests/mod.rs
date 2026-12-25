use super::*;
use crate::backend::{Atlas, TextureUpload, wiped_by};
use crate::geometry::Rect;
use crate::identity::ImageDifference;
use crate::identity::compare_rgba;
use crate::scene::{ColorGlyph, Glyph, Line, Quad, Shadow};
use crate::test_support::rect;

mod clamp;
mod damage;
mod darken;
mod depth_shader;
mod fuzz;
mod glyph;
mod hidden;
mod image;
mod line;
mod opaque;
mod opaque_shader;
mod picture;
mod position;
mod quad;
mod scaled_glyph;
mod shadow;
mod shadow_straight;

const BLACK: Rgba = Rgba(0, 0, 0, 255);
const WHITE: Rgba = Rgba(255, 255, 255, 255);

/// A plain quad: no radius, no border.
fn quad(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

/// The scene `push` builds, drawn over `clear` with no atlas.
fn draw(surface: Size, clear: Rgba, push: impl FnOnce(&mut Scene)) -> Image {
    let mut s = Scene::default();
    push(&mut s);
    render(&s, clear, surface, &ReferenceAtlases::new()).image
}

/// Channel `channel` of every pixel of row `y`.
fn row(image: &Image, y: u32, channel: usize) -> Vec<u8> {
    (0..image.width)
        .map(|x| image.pixel(x, y)[channel])
        .collect()
}

/// The sRGB decode of a byte, by the formula in `f64`: what the tables are checked against.
fn dec(b: u8) -> f64 {
    decode_formula(f64::from(b) / 255.0)
}

fn decode_formula(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The sRGB encode of a linear value to a byte, by the formula in `f64`, rounded to nearest in
/// the encoded domain.
fn enc(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let c = if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

#[test]
fn an_empty_scene_is_the_cleared_surface_in_srgb() {
    let image = draw(Size { w: 3, h: 2 }, Rgba(14, 14, 18, 255), |_| {});
    assert_eq!((image.width, image.height, image.pixels.len()), (3, 2, 24));
    assert!(image.pixels.chunks(4).all(|p| p == [14, 14, 18, 255]));
    // A translucent clear is premultiplied in linear light, then encoded; alpha is linear.
    let image = draw(Size { w: 1, h: 1 }, Rgba(200, 100, 50, 128), |_| {});
    let a = 128.0 / 255.0;
    assert_eq!(
        image.pixel(0, 0),
        [enc(dec(200) * a), enc(dec(100) * a), enc(dec(50) * a), 128]
    );
}

#[test]
fn a_pixel_is_covered_when_its_centre_is_inside_with_left_and_top_edges_included() {
    let surface = Size { w: 10, h: 10 };
    assert_eq!(
        covered_pixels(rect(1.5, 1.5, 2.0, 2.0), surface),
        (1..3, 1..3)
    );
    assert_eq!(
        covered_pixels(rect(1.0, 1.0, 2.0, 2.0), surface),
        (1..3, 1..3)
    );
    // The centre 0.5 is on the left edge (kept) and on the bottom edge (not kept).
    assert_eq!(
        covered_pixels(rect(0.5, 0.0, 1.0, 0.5), surface),
        (0..1, 0..0)
    );
    // Drawn: the left edge's pixel is half covered by the shader's 1 px ramp; the pixel
    // whose centre is on the right edge would be half covered too, but is not rasterised.
    let image = draw(Size { w: 5, h: 1 }, BLACK, |s| {
        s.push_quad(quad(rect(1.5, 0.0, 2.0, 1.0), WHITE));
    });
    assert_eq!(row(&image, 0, 0), [0, enc(0.5), 255, 0, 0]);
}

#[test]
fn a_negative_size_quad_covers_leftwards() {
    let surface = Size { w: 10, h: 10 };
    assert_eq!(
        covered_pixels(rect(6.0, 0.0, -4.0, 2.0), surface),
        (2..6, 0..2)
    );
    assert_eq!(
        covered_pixels(rect(1.0, 8.0, 2.0, -3.0), surface),
        (1..3, 5..8)
    );
    // Its pixels are rasterised, but the shader's distance with a negative half size is
    // positive everywhere: it writes zero alpha and the surface stays cleared.
    let drawn = draw(surface, BLACK, |s| {
        s.push_quad(quad(rect(6.0, 0.0, -4.0, 2.0), WHITE));
    });
    let cleared = draw(surface, BLACK, |_| {});
    assert_eq!(
        compare_rgba(&drawn.pixels, &cleared.pixels, surface.w).differing_pixels,
        0
    );
}

#[test]
fn the_clip_keeps_pixels_whose_centre_is_inside() {
    let image = draw(Size { w: 10, h: 1 }, BLACK, |s| {
        s.push_clip(rect(2.5, 0.0, 5.0, 1.0));
        s.push_quad(quad(rect(0.0, 0.0, 10.0, 1.0), WHITE));
    });
    // Centres 2.5 to 6.5 are inside; 7.5 is on the clip's right edge, outside.
    assert_eq!(row(&image, 0, 0), [0, 0, 255, 255, 255, 255, 255, 0, 0, 0]);
    // The same down a column: the top edge is inside, the bottom edge outside.
    let image = draw(Size { w: 1, h: 10 }, BLACK, |s| {
        s.push_clip(rect(0.0, 2.5, 1.0, 5.0));
        s.push_quad(quad(rect(0.0, 0.0, 1.0, 10.0), WHITE));
    });
    let column: Vec<u8> = (0..10).map(|y| image.pixel(0, y)[0]).collect();
    assert_eq!(column, [0, 0, 255, 255, 255, 255, 255, 0, 0, 0]);
}

#[test]
fn blending_is_premultiplied_over_in_linear_and_written_as_8_bit_srgb() {
    let image = draw(Size { w: 1, h: 1 }, Rgba(0, 0, 255, 255), |s| {
        s.push_quad(quad(rect(-1.0, -1.0, 3.0, 3.0), Rgba(255, 0, 0, 128)));
    });
    let a = 128.0 / 255.0;
    assert_eq!(image.pixel(0, 0), [enc(a), 0, enc(1.0 - a), 255]);
}

#[test]
fn two_translucent_quads_round_after_each_draw() {
    // White at alpha 90 twice over black. Each draw writes 8 bits: 160, then
    // enc(a + dec(160) (1 - a)) = 200. One blend of the two in f32 gives 201.
    let a = 90.0 / 255.0;
    let image = draw(Size { w: 1, h: 1 }, BLACK, |s| {
        for _ in 0..2 {
            s.push_quad(quad(rect(-1.0, -1.0, 3.0, 3.0), Rgba(255, 255, 255, 90)));
        }
    });
    let first = enc(a);
    let second = enc(a + dec(first) * (1.0 - a));
    assert_eq!((first, second), (160, 200));
    assert_eq!(image.pixel(0, 0)[0], second);
    assert_ne!(
        second,
        enc(a + a * (1.0 - a)),
        "the two roundings differ here"
    );
}

#[test]
fn the_srgb_tables_match_the_formula() {
    let tables = srgb();
    for b in 0..=255u8 {
        let decoded = tables.decode(b);
        assert!(
            (f64::from(decoded) - dec(b)).abs() < 1e-6,
            "{b}: {decoded} against {}",
            dec(b)
        );
        assert_eq!(tables.encode(decoded), b, "encode is the inverse of decode");
    }
    // Rounding is to the nearest encoded value, not the nearest decoded one. Between 100
    // and 101, the encoded midpoint decodes below the midpoint of the two linear values; a
    // value between the two is 101 in the encoded domain and 100 in the linear one.
    let encoded_mid = decode_formula(100.5 / 255.0);
    let linear_mid = (dec(100) + dec(101)) / 2.0;
    assert!(encoded_mid < linear_mid);
    let between = (encoded_mid + linear_mid) / 2.0;
    assert_eq!(tables.encode(between as f32), 101);
    assert_eq!(tables.encode((2.0 * encoded_mid - linear_mid) as f32), 100);
    assert_eq!(tables.encode(-0.5), 0);
    assert_eq!(tables.encode(1.5), 255);
}

fn region(atlas: Atlas, x: u32, y: u32, w: u32, h: u32, data: &[u8]) -> TextureUpload {
    TextureUpload::region(atlas, x, y, w, h, data.to_vec())
}

#[test]
fn the_atlas_applies_resize_regions_and_clear_in_order() {
    let mut grey = ReferenceAtlas::new(Atlas::Grey);
    assert_eq!(grey.side(), None);
    grey.apply(&[
        TextureUpload::Resize(4),
        region(Atlas::Grey, 1, 1, 2, 1, &[7, 8]),
    ]);
    assert_eq!(grey.side(), Some(4));
    assert_eq!(grey.texel(1, 1), [7]);
    assert_eq!(grey.texel(2, 1), [8]);
    assert_eq!(grey.texel(0, 0), [0]);
    // A clear, then a region: the clear empties what was there, the region lands after it.
    grey.apply(&[TextureUpload::Clear, region(Atlas::Grey, 0, 0, 1, 1, &[9])]);
    assert_eq!(grey.texel(1, 1), [0]);
    assert_eq!(grey.texel(0, 0), [9]);
    // A region before a resize is lost with the texture it was written to.
    grey.apply(&[
        region(Atlas::Grey, 1, 1, 1, 1, &[5]),
        TextureUpload::Resize(2),
    ]);
    assert_eq!(grey.side(), Some(2));
    assert!((0..2).all(|y| (0..2).all(|x| grey.texel(x, y) == [0])));
    // Each atlas takes its own steps from one list.
    let mut color = ReferenceAtlas::new(Atlas::Color);
    color.apply(&[
        TextureUpload::ColorResize(2),
        TextureUpload::Resize(8),
        region(Atlas::Color, 1, 0, 1, 1, &[1, 2, 3, 4]),
        region(Atlas::Grey, 0, 0, 1, 1, &[6]),
    ]);
    assert_eq!(color.side(), Some(2));
    assert_eq!(color.texel(1, 0), [1, 2, 3, 4]);
    assert_eq!(color.texel(0, 0), [0, 0, 0, 0]);
}

#[test]
fn the_atlas_drops_a_region_that_does_not_fit_as_the_backend_does() {
    let mut grey = ReferenceAtlas::new(Atlas::Grey);
    // Before any resize: no texture to write to.
    grey.apply(&[region(Atlas::Grey, 0, 0, 1, 1, &[1])]);
    assert_eq!(grey.side(), None);
    grey.apply(&[
        TextureUpload::Resize(4),
        // Past the right edge, and data of the wrong length: both dropped.
        region(Atlas::Grey, 3, 3, 2, 1, &[2, 2]),
        region(Atlas::Grey, 0, 0, 2, 2, &[3, 3, 3]),
        // A good one after them still lands.
        region(Atlas::Grey, 3, 3, 1, 1, &[4]),
    ]);
    let texels: Vec<u8> = (0..4)
        .flat_map(|y| (0..4).map(move |x| (x, y)))
        .map(|(x, y)| grey.texel(x, y)[0])
        .collect();
    let mut want = [0; 16];
    want[15] = 4;
    assert_eq!(texels, want);
    // A resize past the side limit is refused; the texture stays.
    grey.apply(&[TextureUpload::Resize(MAX_ATLAS_SIDE_PX + 1)]);
    assert_eq!(grey.side(), Some(4));
}

#[test]
fn the_atlas_wipes_its_pixels_on_drop_and_on_resize() {
    let mut grey = ReferenceAtlas::new(Atlas::Grey);
    let uploads = [
        TextureUpload::Resize(4),
        region(Atlas::Grey, 0, 0, 1, 1, &[9]),
    ];
    grey.apply(&uploads);
    let resize = [TextureUpload::Resize(2)];
    assert_eq!(wiped_by(|| grey.apply(&resize)), 4 * 4, "the old texture");
    assert_eq!(wiped_by(|| drop(grey)), 2 * 2);
    let mut color = ReferenceAtlas::new(Atlas::Color);
    let resize = [TextureUpload::ColorResize(2)];
    color.apply(&resize);
    assert_eq!(wiped_by(|| drop(color)), 2 * 2 * 4);
}

#[test]
fn the_hash_is_fnv1a_64() {
    assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
}

/// Every kind the reference draws so far, overlapping, translucent and clipped.
fn mixed(s: &mut Scene) {
    s.push_quad(Quad {
        radii: [3.0, 0.0, 5.5, 1.0],
        border_width: 1.25,
        border: Rgba(10, 200, 30, 180),
        ..quad(rect(1.3, 2.7, 17.4, 11.1), Rgba(250, 120, 0, 200))
    });
    s.push_clip(rect(4.0, 0.0, 9.5, 20.0));
    s.push_quad(quad(rect(0.0, 5.25, 20.0, 3.5), Rgba(0, 90, 255, 77)));
    s.pop_clip();
}

#[test]
fn rendering_twice_gives_the_same_bytes() {
    let surface = Size { w: 20, h: 16 };
    let first = draw(surface, Rgba(14, 14, 18, 255), mixed);
    let second = draw(surface, Rgba(14, 14, 18, 255), mixed);
    assert_eq!(
        compare_rgba(&first.pixels, &second.pixels, surface.w),
        ImageDifference::default()
    );
    assert_eq!(fnv1a_64(&first.pixels), fnv1a_64(&second.pixels));
    // Not a blank image: the scene changed pixels.
    let cleared = draw(surface, Rgba(14, 14, 18, 255), |_| {});
    assert!(compare_rgba(&first.pixels, &cleared.pixels, surface.w).differing_pixels > 100);
}

#[test]
fn a_later_batch_draws_over_an_earlier_one() {
    // Text, then a quad over it: the scene starts a new layer for the quad, so the glyph's
    // batch draws first and the quad's batch covers it.
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(1),
        TextureUpload::region(Atlas::Grey, 0, 0, 1, 1, vec![255]),
    ]);
    let mut s = Scene::default();
    s.push_glyph(crate::scene::Glyph {
        bounds: rect(0.0, 0.0, 2.0, 1.0),
        uv: rect(0.0, 0.0, 1.0, 1.0),
        color: WHITE,
    });
    s.push_quad(quad(rect(1.0, 0.0, 2.0, 1.0), Rgba(255, 0, 0, 255)));
    assert_eq!(s.batches().len(), 2);
    let image = render(&s, BLACK, Size { w: 3, h: 1 }, &atlases).image;
    assert_eq!(image.pixel(0, 0), [255, 255, 255, 255]);
    assert_eq!(image.pixel(1, 0), [255, 0, 0, 255], "the quad is on top");
}

/// The five kinds, each covering pixel (2, 2) of a 5 × 5 surface with an opaque colour at full
/// coverage there (the shadow's blur keeps it just short of full, so the shadow is only ever
/// drawn first), in this order: shadow, quad, line, grey glyph, colour glyph.
const KIND_COLOURS: [[u8; 4]; 5] = [
    [255, 0, 0, 255],
    [0, 0, 255, 255],
    [255, 255, 0, 255],
    [255, 0, 255, 255],
    [10, 200, 30, 255],
];

/// Pushes kind `kind` of [`KIND_COLOURS`].
fn push_kind(s: &mut Scene, kind: usize) {
    let [r, g, b, _] = KIND_COLOURS[kind];
    match kind {
        0 => s.push_shadow(Shadow {
            bounds: rect(0.0, 0.0, 5.0, 5.0),
            radius: 0.0,
            blur: 1.0,
            color: Rgba(r, g, b, 255),
        }),
        1 => s.push_quad(quad(rect(1.0, 1.0, 3.0, 3.0), Rgba(r, g, b, 255))),
        2 => s.push_line(Line {
            from: [0.5, 2.5],
            to: [4.5, 2.5],
            width: 2.0,
            color: Rgba(r, g, b, 255),
        }),
        3 => s.push_glyph(Glyph {
            bounds: rect(2.0, 2.0, 1.0, 1.0),
            uv: rect(0.0, 0.0, 1.0, 1.0),
            color: Rgba(r, g, b, 255),
        }),
        _ => s.push_color_glyph(ColorGlyph {
            bounds: rect(2.0, 2.0, 1.0, 1.0),
            uv: rect(1.0, 0.0, 1.0, 1.0),
            opacity: 255,
        }),
    }
}

/// Pixel (2, 2) after drawing the kinds `order` names, in that push order.
fn overlap_pixel(order: &[usize]) -> [u8; 4] {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(2),
        region(Atlas::Grey, 0, 0, 1, 1, &[255]),
        TextureUpload::ColorResize(2),
        region(Atlas::Color, 1, 0, 1, 1, &KIND_COLOURS[4]),
    ]);
    let mut s = Scene::default();
    for kind in order {
        push_kind(&mut s, *kind);
    }
    render(&s, BLACK, Size { w: 5, h: 5 }, &atlases)
        .image
        .pixel(2, 2)
}

#[test]
fn every_kind_renders_in_batch_order() {
    // Pushed in kind order they share one layer, drawn shadow, quad, line, glyph, colour glyph:
    // each opaque kind replaces what is under it, and the quad replaces the shadow below it.
    for count in 2..=5 {
        let order: Vec<usize> = (0..count).collect();
        assert_eq!(
            overlap_pixel(&order),
            KIND_COLOURS[count - 1],
            "{count} kinds"
        );
    }
    // Pushed against the kind order, each one overlaps a kind drawn later in a layer, so it
    // opens a layer of its own and draws above: the last pushed is on top.
    for count in 2..=4 {
        let order: Vec<usize> = (1..5).rev().take(count).collect();
        assert_eq!(
            overlap_pixel(&order),
            KIND_COLOURS[order[count - 1]],
            "{order:?}"
        );
    }
}
