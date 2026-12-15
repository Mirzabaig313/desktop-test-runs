//! Glyphs drawn scaled: the flag the vertex stage derives, the linear sampling it selects, and
//! the empty pixel around an atlas entry that keeps the filter off a neighbour's coverage.

use super::*;
use crate::instances::{ColorGlyphInstance, GlyphInstance};
use crate::scene::{ColorGlyph, Glyph};
use crate::testing::reference::shaders::{
    color_glyph_position_vs_main, color_glyph_vs_main, glyph_position_vs_main, glyph_vs_main,
};

/// A grey atlas of `side` px with each `(x, y, w, h, texels)` region uploaded.
fn atlas_of(side: u32, regions: &[(u32, u32, u32, u32, Vec<u8>)]) -> ReferenceAtlases {
    let mut uploads = vec![TextureUpload::Resize(side)];
    for (x, y, w, h, texels) in regions {
        uploads.push(TextureUpload::region(
            Atlas::Grey,
            *x,
            *y,
            *w,
            *h,
            texels.clone(),
        ));
    }
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&uploads);
    atlases
}

fn glyph_instance(bounds: [f32; 4], uv: [f32; 4]) -> GlyphInstance {
    GlyphInstance {
        bounds,
        uv,
        color: [1.0; 4],
        clip: [-1e9, -1e9, 2e9, 2e9],
    }
}

fn color_glyph_instance(bounds: [f32; 4], uv: [f32; 4]) -> ColorGlyphInstance {
    // The padding is private to the instance module, so start from zeros.
    let mut glyph: ColorGlyphInstance = bytemuck::Zeroable::zeroed();
    glyph.bounds = bounds;
    glyph.uv = uv;
    glyph.clip = [-1e9, -1e9, 2e9, 2e9];
    glyph.opacity = 1.0;
    glyph
}

#[test]
fn the_flag_is_set_only_when_the_sizes_differ() {
    // (bounds, uv, scaled): the sizes are compared, never the positions.
    let cases = [
        ([3.0, 4.0, 10.0, 12.0], [100.0, 200.0, 10.0, 12.0], false),
        ([0.0, 0.0, 10.0, 12.0], [0.0, 0.0, 10.0, 12.0], false),
        ([3.0, 4.0, 9.0, 12.0], [100.0, 200.0, 10.0, 12.0], true),
        ([3.0, 4.0, 10.0, 10.8], [100.0, 200.0, 10.0, 12.0], true),
        ([3.0, 4.0, 11.0, 13.2], [100.0, 200.0, 10.0, 12.0], true),
    ];
    for (bounds, uv, scaled) in cases {
        let (grey, colour) = (glyph_instance(bounds, uv), color_glyph_instance(bounds, uv));
        let flags = [
            glyph_vs_main(&grey, 64.0).is_scaled(),
            glyph_position_vs_main(&grey, 64.0).is_scaled(),
            color_glyph_vs_main(&colour, 64.0).is_scaled(),
            color_glyph_position_vs_main(&colour, 64.0).is_scaled(),
        ];
        assert_eq!(flags, [scaled; 4], "{bounds:?} over {uv:?}");
    }
}

/// The coverage of the bilinear read of `coverage` (a texel value by `(x, y)`) at the atlas
/// coordinates `(u, v)` in texels, clamped to the `side` px atlas, by the formula in `f64`.
pub(super) fn bilinear(coverage: impl Fn(i64, i64) -> f64, side: i64, u: f64, v: f64) -> f64 {
    let (tx, ty) = (u - 0.5, v - 0.5);
    let (x0, y0) = (tx.floor(), ty.floor());
    let (fx, fy) = (tx - x0, ty - y0);
    let at =
        |x: f64, y: f64| coverage((x as i64).clamp(0, side - 1), (y as i64).clamp(0, side - 1));
    let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1.0, y0) * fx;
    let bottom = at(x0, y0 + 1.0) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0) * fx;
    top * (1.0 - fy) + bottom * fy
}

/// Each pixel's encoded red of `image` against `want`, within one step of the encode.
fn assert_close(image: &Image, want: impl Fn(u32, u32) -> f64) {
    for y in 0..image.height {
        for x in 0..image.width {
            let shown = i32::from(image.pixel(x, y)[0]);
            let expected = i32::from(enc(want(x, y)));
            assert!(
                (shown - expected).abs() <= 1,
                "({x}, {y}): drew {shown}, the linear read is {expected}"
            );
        }
    }
}

#[test]
fn a_scaled_glyph_is_sampled_linearly() {
    // A 4 x 2 region at (2, 3) of a 16 px atlas, drawn at 0.9 of its size about the corner.
    let texels: Vec<u8> = vec![0, 100, 200, 255, 255, 200, 100, 0];
    let atlases = atlas_of(16, &[(2, 3, 4, 2, texels.clone())]);
    let (bounds, uv) = (rect(0.0, 0.0, 3.6, 1.8), rect(2.0, 3.0, 4.0, 2.0));
    let mut s = Scene::default();
    s.push_glyph(Glyph {
        bounds,
        uv,
        color: WHITE,
    });
    let coverage = |x: i64, y: i64| match (x - 2, y - 3) {
        (cx @ 0..4, cy @ 0..2) => f64::from(texels[(cy * 4 + cx) as usize]) / 255.0,
        _ => 0.0,
    };
    let surface = Size { w: 4, h: 2 };
    let drawn = [
        render(&s, BLACK, surface, &atlases).image,
        render_clamped(&s, BLACK, surface, &atlases).image,
    ];
    for image in &drawn {
        assert_close(image, |x, y| {
            let u = 2.0 + (f64::from(x) + 0.5) / 3.6 * 4.0;
            let v = 3.0 + (f64::from(y) + 0.5) / 1.8 * 2.0;
            if f64::from(x) + 0.5 >= 3.6 || f64::from(y) + 0.5 >= 1.8 {
                return 0.0;
            }
            bilinear(coverage, 16, u, v)
        });
    }
}

#[test]
fn an_unscaled_glyph_stays_at_the_nearest_texel() {
    // The same region drawn 1:1 beside a scaled copy, both half a pixel in from the left edge so
    // that a linear read would blend each pixel with its neighbour: the 1:1 glyph reads whole
    // texels, so the sampler is chosen per glyph.
    let texels: Vec<u8> = vec![0, 100, 200, 255];
    let atlases = atlas_of(16, &[(2, 3, 4, 1, texels.clone())]);
    let mut s = Scene::default();
    s.push_glyph(Glyph {
        bounds: rect(0.5, 0.0, 4.0, 1.0),
        uv: rect(2.0, 3.0, 4.0, 1.0),
        color: WHITE,
    });
    s.push_glyph(Glyph {
        bounds: rect(0.5, 1.0, 3.6, 1.0),
        uv: rect(2.0, 3.0, 4.0, 1.0),
        color: WHITE,
    });
    let image = render(&s, BLACK, Size { w: 5, h: 2 }, &atlases).image;
    let mut first: Vec<u8> = texels.iter().map(|b| enc(f64::from(*b) / 255.0)).collect();
    first.push(0);
    assert_eq!(row(&image, 0, 0), first);
    // The scaled copy blends neighbouring texels, so it is not the nearest read.
    assert_ne!(row(&image, 1, 0), first);
}

/// The first red byte of every pixel of `glyph` drawn over black at `surface`.
fn drawn_red(atlases: &ReferenceAtlases, glyph: Glyph, surface: Size) -> Vec<u8> {
    let mut s = Scene::default();
    s.push_glyph(glyph);
    let image = render(&s, BLACK, surface, atlases).image;
    (0..image.height)
        .flat_map(|y| row(&image, y, 0))
        .collect::<Vec<u8>>()
}

#[test]
fn a_scaled_edge_reads_no_neighbouring_entry() {
    // An empty 4 x 4 entry with the packer's empty pixel on every side and a full entry just
    // beyond that pixel: on its right, left, below and above. Drawn at 0.9 and at 1.1 the
    // filter reads one texel past the entry's edge, which is the empty pixel: nothing shows.
    let full = vec![255u8; 4 * 4];
    let cases = [
        ("right", (1, 1), (6, 1)),
        ("left", (6, 1), (1, 1)),
        ("below", (1, 1), (1, 6)),
        ("above", (1, 6), (1, 1)),
    ];
    for (side, entry, neighbour) in cases {
        let atlases = atlas_of(16, &[(neighbour.0, neighbour.1, 4, 4, full.clone())]);
        for scale in [0.9f32, 1.1] {
            let size = 4.0 * scale;
            let glyph = Glyph {
                bounds: rect(0.0, 0.0, size, size),
                uv: rect(entry.0 as f32, entry.1 as f32, 4.0, 4.0),
                color: WHITE,
            };
            let shown = drawn_red(&atlases, glyph, Size { w: 5, h: 5 });
            assert!(
                shown.iter().all(|&b| b == 0),
                "neighbour {side}, scale {scale}: {shown:?}"
            );
        }
    }
}

#[test]
fn no_gutter_lets_the_edge_read_a_neighbour() {
    // The same read with the full entry flush against the empty one, no gutter between: the
    // right edge of the drawn glyph shows the neighbour's coverage, so the test above can fail.
    let atlases = atlas_of(16, &[(5, 1, 4, 4, vec![255u8; 16])]);
    let glyph = Glyph {
        bounds: rect(0.0, 0.0, 3.6, 3.6),
        uv: rect(1.0, 1.0, 4.0, 4.0),
        color: WHITE,
    };
    let shown = drawn_red(&atlases, glyph, Size { w: 4, h: 4 });
    assert!(shown.iter().any(|&b| b != 0), "{shown:?}");
}

/// A colour atlas of `side` px with one region.
fn colour_atlas(side: u32, x: u32, y: u32, w: u32, h: u32, texels: Vec<u8>) -> ReferenceAtlases {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::ColorResize(side),
        TextureUpload::region(Atlas::Color, x, y, w, h, texels),
    ]);
    atlases
}

#[test]
fn a_scaled_colour_glyph_is_sampled_linearly() {
    // Two texels side by side, opaque white and fully transparent, at (2, 2) of an 8 px atlas.
    // At 1:1 the first pixel reads white and the second nothing. Drawn at 1.1 of the width the
    // second pixel's centre falls where the filter blends the pair, so it shows some white
    // where the nearest texel would show none.
    let texels = vec![255, 255, 255, 255, 0, 0, 0, 0];
    let atlases = colour_atlas(8, 2, 2, 2, 1, texels);
    let draw = |width: f32| {
        let mut s = Scene::default();
        s.push_color_glyph(ColorGlyph {
            bounds: rect(0.0, 0.0, width, 1.0),
            uv: rect(2.0, 2.0, 2.0, 1.0),
            opacity: 255,
        });
        render(&s, BLACK, Size { w: 3, h: 1 }, &atlases).image
    };
    let unscaled = draw(2.0);
    assert_eq!((unscaled.pixel(0, 0)[0], unscaled.pixel(1, 0)[0]), (255, 0));
    let scaled = draw(2.2);
    let blended = scaled.pixel(1, 0)[0];
    assert!(
        blended > 0 && blended < 255,
        "the second pixel reads a blend: {blended}"
    );
    // The clamped routing agrees byte for byte.
    let mut s = Scene::default();
    s.push_color_glyph(ColorGlyph {
        bounds: rect(0.0, 0.0, 2.2, 1.0),
        uv: rect(2.0, 2.0, 2.0, 1.0),
        opacity: 255,
    });
    let clamped = render_clamped(&s, BLACK, Size { w: 3, h: 1 }, &atlases).image;
    assert_eq!(clamped, scaled);
}
