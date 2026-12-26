//! Stage 0b's position variants (`shaders/*_position.wgsl`): the source snapshots their replicas
//! are guarded by, the replicas' exact maths against the interpolation they replace, and the
//! bound on how far the two routings of a scene may differ.

use super::*;
use crate::identity::{MAX_REFERENCE_CHANNEL_DELTA, MAX_REFERENCE_DIFFERING_PIXELS_PER_MILLE};
use crate::instances::{ColorGlyphInstance, GlyphInstance, QuadInstance, ShadowInstance};
use crate::scene::ColorGlyph;
use crate::test_support::{normalise, wgsl_function};
use crate::testing::reference::coordinates::{Coordinates, interpolate_strip};
use crate::testing::reference::fuzz::SplitMix64;
use crate::testing::reference::raster::for_each_covered;
use crate::testing::reference::shaders::{
    color_glyph_position_vs_main, glyph_position_vs_main, quad_vs_main, shadow_flat_outputs,
    shadow_vs_main,
};
use crate::testing::{InstanceData, instances};

const QUAD_POSITION_WGSL: &str = include_str!("../../../../shaders/quad_position.wgsl");
const SHADOW_POSITION_WGSL: &str = include_str!("../../../../shaders/shadow_position.wgsl");
const GLYPH_POSITION_WGSL: &str = include_str!("../../../../shaders/glyph_position.wgsl");
const COLOR_GLYPH_POSITION_WGSL: &str =
    include_str!("../../../../shaders/color_glyph_position.wgsl");
const QUAD_WGSL: &str = include_str!("../../../../shaders/quad.wgsl");
const SHADOW_WGSL: &str = include_str!("../../../../shaders/shadow.wgsl");

/// The functions of each variant its replica copies: `(shader, function, source text)`. A
/// helper function the variant shares with its base is not here: the test after this one holds
/// it equal to the base's, which `shaders.rs` replicates.
const POSITION_REPLICATED_WGSL: [(&str, &str, &str); 8] = [
    (
        "quad_position",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, quad: QuadInput) -> QuadVarying {
            let corner = unit_corner(vertex_index);
            let size = quad.bounds.zw;
            var out: QuadVarying;
            out.position = to_clip(quad.bounds.xy + corner * size);
            out.half_size = size * 0.5;
            out.centre = quad.bounds.xy + out.half_size;
            out.radii = quad.radii;
            out.fill = quad.fill;
            out.border = quad.border;
            out.border_width = quad.border_width;
            out.clip = quad.clip;
            return out;
        }",
    ),
    (
        "quad_position",
        "fs_main",
        "@fragment
        fn fs_main(in: QuadVarying) -> @location(0) vec4<f32> {
            let position = surface_px(in.position.xy);
            if outside_clip(position, in.clip) {
                discard;
            }
            let local = position - in.centre;
            let d = rounded_rect_distance(local, in.half_size, corner_radius(local, in.radii));
            let outer = clamp(0.5 - d, 0.0, 1.0);
            let inner = clamp(0.5 - (d + in.border_width), 0.0, 1.0);
            return in.fill * inner + in.border * (outer - inner);
        }",
    ),
    (
        "shadow_position",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, shadow: ShadowInput) -> ShadowVarying {
            let corner = unit_corner(vertex_index);
            let spread = 3.0 * max(shadow.blur, 0.0);
            let origin = shadow.bounds.xy - vec2<f32>(spread);
            let size = shadow.bounds.zw + vec2<f32>(2.0 * spread);
            let pixel = origin + corner * size;
            var out: ShadowVarying;
            out.position = to_clip(pixel);
            out.half_size = shadow.bounds.zw * 0.5;
            out.centre = shadow.bounds.xy + out.half_size;
            out.color = shadow.color;
            out.radius = min(shadow.radius, min(out.half_size.x, out.half_size.y));
            out.sigma = max(shadow.blur, MIN_SIGMA);
            out.clip = shadow.clip;
            return out;
        }",
    ),
    (
        "shadow_position",
        "fs_main",
        "@fragment
        fn fs_main(in: ShadowVarying) -> @location(0) vec4<f32> {
            let position = surface_px(in.position.xy);
            if outside_clip(position, in.clip) {
                discard;
            }
            let p = position - in.centre;
            return in.color * shadow_alpha(p, in.sigma, in.radius, in.half_size);
        }",
    ),
    (
        "glyph_position",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: GlyphInput) -> GlyphVarying {
            let corner = unit_corner(vertex_index);
            var out: GlyphVarying;
            out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
            out.bounds = glyph.bounds;
            out.uv_rect = glyph.uv / vec4<f32>(pc.atlas_size, pc.atlas_size);
            out.color = glyph.color;
            out.clip = glyph.clip;
            out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
            return out;
        }",
    ),
    (
        "glyph_position",
        "fs_main",
        "@fragment
        fn fs_main(in: GlyphVarying) -> @location(0) vec4<f32> {
            let position = surface_px(in.position.xy);
            if outside_clip(position, in.clip) {
                discard;
            }
            let uv = in.uv_rect.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw;
            var coverage: f32;
            if in.scaled != 0u {
                coverage = textureSampleLevel(atlas, atlas_sampler_linear, uv, 0.0).r;
            } else {
                coverage = textureSampleLevel(atlas, atlas_sampler, uv, 0.0).r;
            }
            return in.color * coverage;
        }",
    ),
    (
        "color_glyph_position",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: ColorGlyphInput) -> ColorGlyphVarying {
            let corner = unit_corner(vertex_index);
            var out: ColorGlyphVarying;
            out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
            out.bounds = glyph.bounds;
            out.uv_rect = glyph.uv / vec4<f32>(pc.atlas_size, pc.atlas_size);
            out.clip = glyph.clip;
            out.opacity = glyph.opacity;
            out.color_factor = glyph.color_factor;
            out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
            return out;
        }",
    ),
    (
        "color_glyph_position",
        "fs_main",
        "@fragment
        fn fs_main(in: ColorGlyphVarying) -> @location(0) vec4<f32> {
            let position = surface_px(in.position.xy);
            if outside_clip(position, in.clip) {
                discard;
            }
            let uv = in.uv_rect.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw;
            var texel: vec4<f32>;
            if in.scaled != 0u {
                texel = textureSampleLevel(atlas, atlas_sampler_linear, uv, 0.0);
            } else {
                texel = textureSampleLevel(atlas, atlas_sampler, uv, 0.0);
            }
            return vec4<f32>(texel.rgb * texel.a * in.color_factor, texel.a) * in.opacity;
        }",
    ),
];

fn variant_source(shader: &str) -> &'static str {
    match shader {
        "quad_position" => QUAD_POSITION_WGSL,
        "shadow_position" => SHADOW_POSITION_WGSL,
        "glyph_position" => GLYPH_POSITION_WGSL,
        "color_glyph_position" => COLOR_GLYPH_POSITION_WGSL,
        other => panic!("no variant {other}"),
    }
}

#[test]
fn the_position_replicas_match_the_variant_sources() {
    for (shader, name, snapshot) in POSITION_REPLICATED_WGSL {
        assert_eq!(
            wgsl_function(variant_source(shader), name),
            normalise(snapshot),
            "the shader changed: update its replica in src/testing/reference/shaders.rs and \
             this snapshot (fn {name} in shaders/{shader}.wgsl)"
        );
    }
}

#[test]
fn the_variants_keep_their_bases_helper_functions() {
    // The quads keep no copy: build.rs prepends the one `rounded_rect.wgsl` to them, and none
    // defines a second.
    for quad in [QUAD_WGSL, QUAD_POSITION_WGSL] {
        for helper in ["corner_radius", "rounded_rect_distance"] {
            assert!(!quad.contains(&format!("fn {helper}")), "a second {helper}");
        }
    }
    // WGSL has no includes, so a shadow variant carries its own copy of the maths functions it
    // calls; the replicas copy them once, so each copy must equal the base's.
    for (base, variant, helpers) in [(
        SHADOW_WGSL,
        SHADOW_POSITION_WGSL,
        &[
            "gaussian",
            "erf2",
            "shadow_x",
            "blurred_rect",
            "on_straight_edge",
            "four_samples",
            "shadow_alpha",
        ][..],
    )] {
        for helper in helpers {
            assert_eq!(
                wgsl_function(variant, helper),
                wgsl_function(base, helper),
                "fn {helper} differs between a variant and its base"
            );
        }
    }
    for constant in [
        "const PI: f32 = 3.141592653589793;",
        "const MIN_SIGMA: f32 = 0.001;",
    ] {
        assert!(SHADOW_WGSL.contains(constant), "{constant}");
        assert!(SHADOW_POSITION_WGSL.contains(constant), "{constant}");
    }
}

// ---- The replicas' maths against the interpolation they replace, in f64 -------------------

/// The four corners of a triangle strip's quad, as `unit_corner` gives them.
const STRIP: [[f64; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];

/// The value of a varying at `p` as linear interpolation across the strip's two triangles gives
/// it, in `f64`: the quad's corners sit at `origin + corner * size` and carry `values`.
fn interpolated_f64(
    origin: [f64; 2],
    size: [f64; 2],
    values: [[f64; 2]; 4],
    p: [f64; 2],
) -> [f64; 2] {
    let at = STRIP.map(|c| [origin[0] + c[0] * size[0], origin[1] + c[1] * size[1]]);
    let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let sub = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
    // The strip's triangles: (0, 1, 2) and (1, 3, 2).
    for [i, j, k] in [[0, 1, 2], [1, 3, 2]] {
        let (a, b, c) = (at[i], at[j], at[k]);
        let area = cross(sub(b, a), sub(c, a));
        let l1 = cross(sub(p, a), sub(c, a)) / area;
        let l2 = cross(sub(b, a), sub(p, a)) / area;
        let l0 = 1.0 - l1 - l2;
        if l0 >= -1e-12 && l1 >= -1e-12 && l2 >= -1e-12 {
            return [0, 1].map(|n| l0 * values[i][n] + l1 * values[j][n] + l2 * values[k][n]);
        }
    }
    panic!("{p:?} is outside the strip");
}

/// A multiple of 1/8 in `[lo, hi)`: such values, their halves and their sums stay exact in
/// `f32`, so a replica's result equals the `f64` one to the last bit and the 1e-9 bound below
/// tests the formula, not the rounding.
fn eighths(rng: &mut SplitMix64, lo: i32, hi: i32) -> f32 {
    let steps = (hi - lo) as u64 * 8;
    (lo as f32) + (rng.next_u64() % steps) as f32 / 8.0
}

/// A quad and a shadow from the scene's own conversion, with dyadic bounds, so each is a real
/// instance of its kind.
fn dyadic_instances(seed: u64) -> (QuadInstance, ShadowInstance) {
    let mut rng = SplitMix64::new(seed);
    let bounds = rect(
        eighths(&mut rng, -4, 100),
        eighths(&mut rng, -4, 100),
        eighths(&mut rng, 1, 40),
        eighths(&mut rng, 1, 40),
    );
    let mut s = Scene::default();
    s.push_quad(quad(bounds, WHITE));
    s.push_shadow(Shadow {
        bounds,
        radius: eighths(&mut rng, 0, 8),
        blur: eighths(&mut rng, 0, 6),
        color: BLACK,
    });
    let InstanceData {
        quads, mut shadows, ..
    } = instances(&s);
    (quads[0], shadows.remove(0))
}

fn f64s<const N: usize>(values: [f32; N]) -> [f64; N] {
    values.map(f64::from)
}

#[test]
fn position_derived_local_equals_interpolated_local_in_f64() {
    let mut checked = 0;
    for seed in 0..60 {
        let (quad, shadow) = dyadic_instances(seed);

        // A quad's `local` at a corner is `(corner - 0.5) * size`.
        let [x, y, w, h] = f64s(quad.bounds);
        let quad_values = STRIP.map(|c| [(c[0] - 0.5) * w, (c[1] - 0.5) * h]);
        let varying = quad_vs_main(&quad);
        for_each_covered(rect_of(quad.bounds), Size { w: 160, h: 160 }, |_, _, p| {
            let want = interpolated_f64([x, y], [w, h], quad_values, f64s(p));
            let got = f64s(varying.position_local(p));
            assert!(
                (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
                "seed {seed}, quad at {p:?}: {got:?} against {want:?}"
            );
            checked += 1;
        });

        // A shadow's `local` at a corner is the corner's pixel less the unblurred centre.
        let grown = shadow_vs_main(&shadow);
        let [gx, gy, gw, gh] = f64s([grown.x, grown.y, grown.w, grown.h]);
        let [bx, by, bw, bh] = f64s(shadow.bounds);
        let centre = [bx + bw * 0.5, by + bh * 0.5];
        let shadow_values = STRIP.map(|c| [gx + c[0] * gw - centre[0], gy + c[1] * gh - centre[1]]);
        let varying = shadow_flat_outputs(&shadow);
        for_each_covered(grown, Size { w: 200, h: 200 }, |_, _, p| {
            let want = interpolated_f64([gx, gy], [gw, gh], shadow_values, f64s(p));
            let got = f64s(varying.position_local(p));
            assert!(
                (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
                "seed {seed}, shadow at {p:?}: {got:?} against {want:?}"
            );
            checked += 1;
        });
    }
    assert!(checked > 10_000, "only {checked} pixels were compared");
}

/// A grey and a colour glyph instance of power-of-two size at a dyadic origin, reading a dyadic
/// source rectangle of a 256 texel atlas: every step of the variant's formula is exact in `f32`.
fn dyadic_glyphs(seed: u64) -> (GlyphInstance, ColorGlyphInstance, f32) {
    let mut rng = SplitMix64::new(seed);
    let side = [1.0, 2.0, 4.0, 8.0, 16.0][(rng.next_u64() % 5) as usize];
    let bounds = rect(
        eighths(&mut rng, -2, 40),
        eighths(&mut rng, -2, 40),
        side,
        side * [1.0, 2.0][(rng.next_u64() % 2) as usize],
    );
    let uv = rect(
        eighths(&mut rng, 0, 100),
        eighths(&mut rng, 0, 100),
        eighths(&mut rng, 1, 32),
        eighths(&mut rng, 1, 32),
    );
    let mut s = Scene::default();
    s.push_glyph(Glyph {
        bounds,
        uv,
        color: WHITE,
    });
    s.push_color_glyph(ColorGlyph {
        bounds,
        uv,
        opacity: 255,
    });
    let data = instances(&s);
    (data.glyphs[0], data.color_glyphs[0], 256.0)
}

/// The texel coordinates the strip's four corners carry in today's `glyph.wgsl`: the source
/// rectangle's corners.
fn corner_texels(uv: [f64; 4]) -> [[f64; 2]; 4] {
    STRIP.map(|c| [uv[0] + c[0] * uv[2], uv[1] + c[1] * uv[3]])
}

#[test]
fn position_derived_uv_equals_interpolated_uv_in_f64() {
    let mut checked = 0;
    for seed in 0..80 {
        let (glyph, colour_glyph, atlas) = dyadic_glyphs(seed);
        let [x, y, w, h] = f64s(glyph.bounds);
        let values = corner_texels(f64s(glyph.uv));
        let grey = glyph_position_vs_main(&glyph, atlas);
        let colour = color_glyph_position_vs_main(&colour_glyph, atlas);
        for_each_covered(rect_of(glyph.bounds), Size { w: 64, h: 96 }, |_, _, p| {
            let want = interpolated_f64([x, y], [w, h], values, f64s(p));
            for (kind, uv) in [("grey", grey.uv_at(p)), ("colour", colour.uv_at(p))] {
                let got = f64s(uv).map(|u| u * f64::from(atlas));
                assert!(
                    (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
                    "seed {seed}, {kind} glyph at {p:?}: {got:?} texels against {want:?}"
                );
            }
            checked += 1;
        });
    }
    assert!(checked > 2_000, "only {checked} pixels were compared");
}

// ---- The interpolation model ----------------------------------------------------------------

#[test]
fn the_interpolation_model_is_close_to_f64() {
    // At phone-sized coordinates the f32 model is within a thousandth of a pixel of the exact
    // value; a wrong triangle or a swapped corner is off by whole pixels.
    for seed in 0..40 {
        let mut rng = SplitMix64::new(seed);
        let (x, y) = (
            f64::from(eighths(&mut rng, 0, 1000)),
            f64::from(eighths(&mut rng, 0, 2000)),
        );
        let (w, h) = (
            f64::from(eighths(&mut rng, 1, 300)),
            f64::from(eighths(&mut rng, 1, 300)),
        );
        let values = STRIP.map(|c| [(c[0] - 0.5) * w, (c[1] - 0.5) * h]);
        let positions = STRIP.map(|c| [(x + c[0] * w) as f32, (y + c[1] * h) as f32]);
        let values32 = values.map(|v| [v[0] as f32, v[1] as f32]);
        for step in 0..50 {
            // Pixel centres across the whole quad, on both sides of the diagonal.
            let p = [
                x + w * f64::from(step) / 50.0,
                y + h * f64::from(49 - step) / 50.0,
            ];
            let want = interpolated_f64([x, y], [w, h], values, p);
            let got = f64s(interpolate_strip(
                &positions,
                &values32,
                [p[0] as f32, p[1] as f32],
            ));
            assert!(
                (got[0] - want[0]).abs() < 1e-3 && (got[1] - want[1]).abs() < 1e-3,
                "seed {seed} at {p:?}: {got:?} against {want:?}"
            );
        }
    }
}

// ---- The bound ------------------------------------------------------------------------------

/// A feed of rounded, bordered cards over soft shadows with a row of grey glyphs and a colour
/// glyph on each, scrolled `offset` px, drawn on a `surface`: the kinds the scene set draws.
/// Cards and shadows sit at fractional positions, where an interpolated and a computed
/// coordinate can round differently; glyphs sit where the text layout puts them.
fn card_feed(surface: Size, offset: f32) -> (Scene, ReferenceAtlases) {
    let mut atlases = ReferenceAtlases::new();
    let grey: Vec<u8> = (0..16 * 16).map(|i| (i * 7 % 251) as u8).collect();
    let emoji: Vec<u8> = (0..16 * 16 * 4).map(|i| (i * 13 % 253) as u8).collect();
    atlases.apply(&[
        TextureUpload::Resize(64),
        TextureUpload::region(Atlas::Grey, 0, 0, 16, 16, grey),
        TextureUpload::region(Atlas::Color, 0, 0, 16, 16, emoji),
    ]);
    let mut s = Scene::default();
    s.set_clear_color(Rgba(14, 14, 18, 255));
    let width = surface.w as f32;
    let (card_h, gap) = (88.25, 12.5);
    let mut y = 12.5 - offset;
    while y < surface.h as f32 {
        let card = rect(16.5, y, width - 33.0, card_h);
        s.push_shadow(Shadow {
            bounds: rect(card.x, card.y + 4.0, card.w, card.h),
            radius: 12.0,
            blur: 8.0,
            color: Rgba(0, 0, 0, 90),
        });
        s.push_quad(Quad {
            bounds: card,
            radii: [12.0; 4],
            fill: Rgba(30, 30, 38, 255),
            border_width: 1.0,
            border: Rgba(70, 70, 84, 255),
        });
        // Glyphs as `framebind-text` places them: a whole-pixel origin (`push_glyphs` floors the
        // pen position and adds whole-pixel bearings; the icon path rounds) and a size equal to
        // the source rectangle's, so each pixel centre is in the middle of a texel.
        for k in 0..12 {
            s.push_glyph(Glyph {
                bounds: rect(
                    (28.25 + 5.0 * k as f32).floor(),
                    (y + 20.75).floor(),
                    4.0,
                    14.0,
                ),
                uv: rect((k % 4) as f32 * 4.0, 0.0, 4.0, 14.0),
                color: Rgba(230, 230, 240, 255),
            });
        }
        s.push_color_glyph(ColorGlyph {
            bounds: rect(28.5_f32.round(), (y + 50.25).round(), 16.0, 16.0),
            uv: rect(0.0, 0.0, 16.0, 16.0),
            opacity: 255,
        });
        y += card_h + gap;
    }
    (s, atlases)
}

/// Whether `difference` over an image of `pixels` pixels is within stage 0b's bound: at most
/// one level in any channel, on at most `MAX_REFERENCE_DIFFERING_PIXELS_PER_MILLE` pixels of a
/// thousand.
fn within_bound(difference: ImageDifference, pixels: u64) -> bool {
    difference.max_channel_delta <= MAX_REFERENCE_CHANNEL_DELTA
        && difference.differing_pixels * 1000 <= MAX_REFERENCE_DIFFERING_PIXELS_PER_MILLE * pixels
}

#[test]
fn the_bound_is_a_tenth_of_a_percent() {
    let pixels = 3_494_608;
    let at = |differing_pixels, max_channel_delta| {
        let difference = ImageDifference {
            differing_pixels,
            max_channel_delta,
            ..ImageDifference::default()
        };
        within_bound(difference, pixels)
    };
    assert!(at(3_494, 1));
    assert!(!at(3_495, 1));
    assert!(!at(0, 2), "two levels on one pixel fail it");
}

#[test]
fn position_coordinates_stay_within_the_bound() {
    let surface = Size { w: 360, h: 780 };
    let pixels = u64::from(surface.w) * u64::from(surface.h);
    let mut differing = 0;
    for offset in [0.0, 0.3, 17.55, 100.125] {
        let (scene, atlases) = card_feed(surface, offset);
        let clear = Rgba(14, 14, 18, 255);
        let position = render_with(&scene, clear, surface, &atlases, Coordinates::Position).image;
        let interpolated =
            render_with(&scene, clear, surface, &atlases, Coordinates::Interpolated).image;
        let difference = compare_rgba(&position.pixels, &interpolated.pixels, surface.w);
        assert!(
            within_bound(difference, pixels),
            "offset {offset}: {difference:?} of {pixels} pixels"
        );
        differing += difference.differing_pixels;
    }
    // The two routings do differ in the model (the offsets that are not on the sub-pixel grid
    // move a few edge pixels by one level), so the bound is not met by two equal images.
    assert!(differing > 0, "the model changed no pixel at any offset");
}

#[test]
fn the_default_render_is_the_position_one() {
    // An offset off the sub-pixel grid, so the two routings give different images.
    let surface = Size { w: 360, h: 780 };
    let (scene, atlases) = card_feed(surface, 0.3);
    let clear = Rgba(14, 14, 18, 255);
    let default = render(&scene, clear, surface, &atlases).image;
    let interpolated =
        render_with(&scene, clear, surface, &atlases, Coordinates::Interpolated).image;
    assert_ne!(
        default, interpolated,
        "the routings must differ for this scene"
    );
    assert_eq!(
        default,
        render_with(&scene, clear, surface, &atlases, Coordinates::Position).image
    );
}
