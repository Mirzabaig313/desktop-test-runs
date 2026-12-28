//! The replicas of the glyph shaders.

use super::*;
use crate::scene::{ColorGlyph, Glyph};
use crate::test_support::{normalise, wgsl_function};

#[test]
fn a_glyph_samples_the_nearest_texel_of_its_uploaded_region() {
    // Drawn 1:1 at a whole pixel, each pixel reads its own byte.
    let bytes: Vec<u8> = (0..16).map(|i| 15 * i + 10).collect();
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(32),
        TextureUpload::region(Atlas::Grey, 8, 8, 4, 4, bytes.clone()),
    ]);
    let mut s = Scene::default();
    s.push_glyph(Glyph {
        bounds: rect(2.0, 3.0, 4.0, 4.0),
        uv: rect(8.0, 8.0, 4.0, 4.0),
        color: WHITE,
    });
    let image = render(&s, BLACK, Size { w: 8, h: 8 }, &atlases).image;
    for (i, b) in bytes.iter().enumerate() {
        let (x, y) = (2 + i as u32 % 4, 3 + i as u32 / 4);
        let shown = enc(f64::from(*b) / 255.0);
        assert_eq!(image.pixel(x, y), [shown, shown, shown, 255], "({x}, {y})");
    }
    assert_eq!(image.pixel(1, 3), [0, 0, 0, 255]);
    assert_eq!(image.pixel(6, 3), [0, 0, 0, 255]);
    // With no grey atlas the glyph draws nothing.
    let bare = render(&s, BLACK, Size { w: 8, h: 8 }, &ReferenceAtlases::new()).image;
    assert!(bare.pixels.chunks(4).all(|p| p == [0, 0, 0, 255]));
}

/// `texels` at the origin of an atlas of `side` px, `w` texels wide.
fn grey_atlas(side: u32, w: u32, texels: &[u8]) -> ReferenceAtlases {
    let h = texels.len() as u32 / w;
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(side),
        TextureUpload::region(Atlas::Grey, 0, 0, w, h, texels.to_vec()),
    ]);
    atlases
}

/// The red channel over black, on a surface 1 px high.
fn glyph_row(atlases: &ReferenceAtlases, glyph: Glyph, width: u32) -> Vec<u8> {
    let mut s = Scene::default();
    s.push_glyph(glyph);
    let image = render(&s, BLACK, Size { w: width, h: 1 }, atlases).image;
    row(&image, 0, 0)
}

#[test]
fn a_glyph_larger_than_its_source_blends_texels() {
    // Twice as wide and three times as high as its source, so it is read with the linear sampler.
    let texels: Vec<u8> = (0..8).map(|i| 30 * i + 10).collect();
    let atlases = grey_atlas(32, 4, &texels);
    let mut s = Scene::default();
    s.push_glyph(Glyph {
        bounds: rect(0.0, 0.0, 8.0, 6.0),
        uv: rect(0.0, 0.0, 4.0, 2.0),
        color: WHITE,
    });
    let image = render(&s, BLACK, Size { w: 8, h: 6 }, &atlases).image;
    let coverage = |x: i64, y: i64| match (x, y) {
        (0..4, 0..2) => f64::from(texels[(y * 4 + x) as usize]) / 255.0,
        _ => 0.0,
    };
    for y in 0..6 {
        for x in 0..8 {
            let (u, v) = ((f64::from(x) + 0.5) / 2.0, (f64::from(y) + 0.5) / 3.0);
            let want = enc(super::scaled_glyph::bilinear(coverage, 32, u, v));
            let shown = image.pixel(x, y)[0];
            assert!(
                shown.abs_diff(want) <= 1,
                "({x}, {y}): {shown} against {want}"
            );
        }
    }
}

#[test]
fn a_source_rectangle_past_the_atlas_edge_reads_the_edge_texel() {
    // The source runs from -2 to 6 over 4 texels, so the ends clamp to the edge.
    let atlases = grey_atlas(4, 4, &[10, 60, 120, 250]);
    let shown = glyph_row(
        &atlases,
        Glyph {
            bounds: rect(0.0, 0.0, 8.0, 1.0),
            uv: rect(-2.0, 0.0, 8.0, 1.0),
            color: WHITE,
        },
        8,
    );
    let texel_of_pixel = [0, 0, 0, 1, 2, 3, 3, 3];
    let want: Vec<u8> = texel_of_pixel
        .iter()
        .map(|&t| enc(f64::from([10u8, 60, 120, 250][t]) / 255.0))
        .collect();
    assert_eq!(shown, want);
}

#[test]
fn a_tinted_glyph_scales_its_premultiplied_colour_by_the_coverage() {
    // At coverage 1 and at coverage 128 / 255.
    let atlases = grey_atlas(2, 2, &[255, 128]);
    let mut s = Scene::default();
    s.push_glyph(Glyph {
        bounds: rect(0.0, 0.0, 2.0, 1.0),
        uv: rect(0.0, 0.0, 2.0, 1.0),
        color: Rgba(200, 100, 50, 128),
    });
    let image = render(&s, BLACK, Size { w: 2, h: 1 }, &atlases).image;
    let a = 128.0 / 255.0;
    for (x, coverage) in [(0, 1.0), (1, 128.0 / 255.0)] {
        let k = a * coverage;
        assert_eq!(
            image.pixel(x, 0),
            [enc(dec(200) * k), enc(dec(100) * k), enc(dec(50) * k), 255],
            "pixel {x}"
        );
    }
}

#[test]
fn a_glyph_is_cut_by_its_clip() {
    let atlases = grey_atlas(1, 1, &[255]);
    let mut s = Scene::default();
    s.push_clip(rect(1.5, 0.0, 2.0, 1.0));
    s.push_glyph(Glyph {
        bounds: rect(0.0, 0.0, 4.0, 1.0),
        uv: rect(0.0, 0.0, 1.0, 1.0),
        color: WHITE,
    });
    let image = render(&s, BLACK, Size { w: 4, h: 1 }, &atlases).image;
    // The centres 1.5 and 2.5 are inside the clip, 3.5 is on its right edge.
    assert_eq!(row(&image, 0, 0), [0, 255, 255, 0]);
}

const GLYPH_WGSL: &str = include_str!("../../../../shaders/glyph.wgsl");

/// The functions the grey-glyph replica copies. `outside_clip` is checked with the quad's.
const GLYPH_REPLICATED_WGSL: [(&str, &str); 2] = [
    (
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: GlyphInput) -> GlyphVarying {
            let corner = unit_corner(vertex_index);
            var out: GlyphVarying;
            out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
            out.uv = (glyph.uv.xy + corner * glyph.uv.zw) / pc.atlas_size;
            out.color = glyph.color;
            out.clip = glyph.clip;
            out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
            return out;
        }",
    ),
    (
        "fs_main",
        "@fragment
        fn fs_main(in: GlyphVarying) -> @location(0) vec4<f32> {
            if outside_clip(in.position.xy, in.clip) {
                discard;
            }
            var coverage: f32;
            if in.scaled != 0u {
                coverage = textureSampleLevel(atlas, atlas_sampler_linear, in.uv, 0.0).r;
            } else {
                coverage = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0).r;
            }
            return in.color * coverage;
        }",
    ),
];

#[test]
fn the_glyph_replica_matches_the_shader_source() {
    for (name, snapshot) in GLYPH_REPLICATED_WGSL {
        assert_eq!(
            wgsl_function(GLYPH_WGSL, name),
            normalise(snapshot),
            "the shader changed: update the glyph replica in src/testing/reference/shaders.rs and \
             this snapshot (fn {name} in shaders/glyph.wgsl)"
        );
    }
}

const COLOR_GLYPH_WGSL: &str = include_str!("../../../../shaders/color_glyph.wgsl");

/// The functions the colour-glyph replica copies. `outside_clip` is checked with the quad's.
const COLOR_GLYPH_REPLICATED_WGSL: [(&str, &str); 2] = [
    (
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: ColorGlyphInput) -> ColorGlyphVarying {
            let corner = unit_corner(vertex_index);
            var out: ColorGlyphVarying;
            out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
            out.uv = (glyph.uv.xy + corner * glyph.uv.zw) / pc.atlas_size;
            out.clip = glyph.clip;
            out.opacity = glyph.opacity;
            out.color_factor = glyph.color_factor;
            out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
            return out;
        }",
    ),
    (
        "fs_main",
        "@fragment
        fn fs_main(in: ColorGlyphVarying) -> @location(0) vec4<f32> {
            if outside_clip(in.position.xy, in.clip) {
                discard;
            }
            var texel: vec4<f32>;
            if in.scaled != 0u {
                texel = textureSampleLevel(atlas, atlas_sampler_linear, in.uv, 0.0);
            } else {
                texel = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0);
            }
            return vec4<f32>(texel.rgb * texel.a * in.color_factor, texel.a) * in.opacity;
        }",
    ),
];

#[test]
fn the_colour_glyph_replica_matches_the_shader_source() {
    for (name, snapshot) in COLOR_GLYPH_REPLICATED_WGSL {
        assert_eq!(
            wgsl_function(COLOR_GLYPH_WGSL, name),
            normalise(snapshot),
            "the shader changed: update the colour-glyph replica in src/testing/reference/shaders.rs \
             and this snapshot (fn {name} in shaders/color_glyph.wgsl)"
        );
    }
}

#[test]
fn colour_glyphs_decode_srgb_and_scale_by_opacity() {
    // The colour is decoded and premultiplied by the texel's alpha, and both are scaled by the
    // opacity.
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
    s.push_color_glyph(ColorGlyph {
        bounds: rect(0.0, 0.0, 2.0, 1.0),
        uv: rect(0.0, 0.0, 2.0, 1.0),
        opacity: 200,
    });
    let blue = Rgba(0, 0, 255, 255);
    let image = render(&s, blue, Size { w: 2, h: 1 }, &atlases).image;
    let opacity = 200.0 / 255.0;
    let k = (128.0 / 255.0) * opacity;
    assert_eq!(
        image.pixel(0, 0),
        [
            enc(dec(200) * k),
            enc(dec(100) * k),
            enc(dec(50) * k + (1.0 - k)),
            255
        ]
    );
    // White at weight `opacity` over blue.
    assert_eq!(
        image.pixel(1, 0),
        [
            enc(opacity),
            enc(opacity),
            enc(opacity + (1.0 - opacity)),
            255
        ]
    );
    // With no colour atlas it draws nothing.
    let bare = render(&s, blue, Size { w: 2, h: 1 }, &ReferenceAtlases::new()).image;
    assert!(bare.pixels.chunks(4).all(|p| p == [0, 0, 255, 255]));
}

#[test]
fn a_colour_glyph_is_cut_by_its_clip() {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::ColorResize(1),
        TextureUpload::region(Atlas::Color, 0, 0, 1, 1, vec![255, 255, 255, 255]),
    ]);
    let mut s = Scene::default();
    s.push_clip(rect(1.5, 0.0, 2.0, 1.0));
    s.push_color_glyph(ColorGlyph {
        bounds: rect(0.0, 0.0, 4.0, 1.0),
        uv: rect(0.0, 0.0, 1.0, 1.0),
        opacity: 255,
    });
    let image = render(&s, BLACK, Size { w: 4, h: 1 }, &atlases).image;
    // The centres 1.5 and 2.5 are inside the clip, 3.5 is on its right edge.
    assert_eq!(row(&image, 0, 0), [0, 255, 255, 0]);
}
