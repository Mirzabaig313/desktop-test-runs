//! Stage 1's clamped routing: each quad, shadow and glyph is cut to its snapped clip before it
//! is drawn and no pixel is tested against the clip, and the image is the clip test's.

use super::*;
use crate::clip::snap_clip;
use crate::lines::line_inside_clip;
use crate::scene::NO_CLIP;
use crate::test_support::{LINE_CLAMPED_WGSL, LINE_WGSL, normalise, wgsl_function};
use crate::testing::reference::Routing;
use crate::testing::reference::coordinates::Coordinates;
use crate::testing::reference::shaders::snap_clip_wgsl;

const CLAMP_WGSL: &str = include_str!("../../../../shaders/clamp.wgsl");
const QUAD_CLAMPED_WGSL: &str = include_str!("../../../../shaders/quad_clamped.wgsl");
const SHADOW_CLAMPED_WGSL: &str = include_str!("../../../../shaders/shadow_clamped.wgsl");
const GLYPH_CLAMPED_WGSL: &str = include_str!("../../../../shaders/glyph_clamped.wgsl");
const COLOR_GLYPH_CLAMPED_WGSL: &str = include_str!("../../../../shaders/color_glyph_clamped.wgsl");
const QUAD_POSITION_WGSL: &str = include_str!("../../../../shaders/quad_position.wgsl");
const SHADOW_POSITION_WGSL: &str = include_str!("../../../../shaders/shadow_position.wgsl");
const GLYPH_POSITION_WGSL: &str = include_str!("../../../../shaders/glyph_position.wgsl");
const COLOR_GLYPH_POSITION_WGSL: &str =
    include_str!("../../../../shaders/color_glyph_position.wgsl");

/// Both atlases 8 texels wide, with a different byte in every texel.
fn atlases() -> ReferenceAtlases {
    let grey: Vec<u8> = (0..64).map(|i| 4 * i + 3).collect();
    let color: Vec<u8> = (0..256).map(|i| 255 - i as u8).collect();
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(8),
        TextureUpload::region(Atlas::Grey, 0, 0, 8, 8, grey),
        TextureUpload::region(Atlas::Color, 0, 0, 8, 8, color),
    ]);
    atlases
}

/// `scene` drawn over black through the clip test and through the clamp, with position
/// coordinates in both.
fn both_routings(scene: &Scene, surface: Size) -> (Image, Image) {
    let draw_with = |routing| render_routed(scene, BLACK, surface, &atlases(), routing).image;
    (
        draw_with(Routing::FragmentClip(Coordinates::Position)),
        draw_with(Routing::Clamped),
    )
}

fn differing_pixels(a: &Image, b: &Image) -> u64 {
    compare_rgba(&a.pixels, &b.pixels, a.width).differing_pixels
}

/// One of each kind, over a 16 by 16 px surface and across the clip's edges.
fn one_of_each_kind(s: &mut Scene) {
    s.push_quad(Quad {
        bounds: rect(0.5, 1.25, 15.0, 13.0),
        radii: [3.0, 0.0, 5.5, 1.0],
        fill: Rgba(200, 80, 40, 255),
        border_width: 1.5,
        border: Rgba(10, 200, 90, 200),
    });
    s.push_shadow(Shadow {
        bounds: rect(3.0, 4.0, 9.0, 7.0),
        radius: 2.0,
        blur: 2.5,
        color: Rgba(0, 0, 0, 180),
    });
    s.push_line(Line {
        from: [-3.0, 2.5],
        to: [20.0, 12.25],
        width: 3.0,
        color: Rgba(255, 255, 255, 255),
    });
    s.push_glyph(Glyph {
        bounds: rect(1.0, 2.0, 8.0, 8.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(240, 240, 20, 255),
    });
    s.push_color_glyph(ColorGlyph {
        bounds: rect(6.0, 6.0, 8.0, 8.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        opacity: 230,
    });
}

#[test]
fn clamped_and_clip_test_images_are_equal() {
    let surface = Size { w: 16, h: 16 };
    let mut clipped = Scene::default();
    clipped.push_clip(rect(2.5, 3.25, 9.5, 8.75));
    one_of_each_kind(&mut clipped);
    let (tested, clamped) = both_routings(&clipped, surface);
    assert_eq!(differing_pixels(&tested, &clamped), 0);
    // The clip cuts something, or equal images prove nothing.
    let mut unclipped = Scene::default();
    one_of_each_kind(&mut unclipped);
    let (whole, _) = both_routings(&unclipped, surface);
    assert!(differing_pixels(&tested, &whole) > 100);
    // Every kind drew into the clip: a quad, a shadow, a line, two glyph kinds.
    assert_eq!(clipped.instance_counts(), [1, 0, 1, 0, 1, 1, 1]);
}

#[test]
fn a_quad_clamped_to_nothing_draws_nothing() {
    let surface = Size { w: 8, h: 4 };
    let mut s = Scene::default();
    // No pixel centre lies in 2.6 to 2.9.
    s.push_clip(rect(2.6, 0.0, 0.3, 4.0));
    s.push_quad(quad(rect(0.0, 0.0, 8.0, 4.0), WHITE));
    let quads = crate::scene::Kind::Quad.index();
    assert_eq!(s.instance_counts()[quads], 1, "the scene keeps the quad");
    let (tested, clamped) = both_routings(&s, surface);
    let cleared = draw(surface, BLACK, |_| {});
    assert_eq!(differing_pixels(&tested, &cleared), 0);
    assert_eq!(differing_pixels(&clamped, &cleared), 0);
}

#[test]
fn a_rounded_clip_width_matches_the_test() {
    let surface = Size { w: 16_384, h: 1 };
    // Pushed through the scene, a clip stores its width as `fl(x1 - x)`. For these edges the
    // `f32` sum `x + w` is the half pixel `edge` while the exact sum is past it, so the clip
    // test drops the centre `edge` and a right edge taken from the exact sum would keep it.
    for (x, edge) in [(0.010_009_767_f32, 1_267.5_f32), (0.01, 8_192.5)] {
        let mut s = Scene::default();
        s.push_clip(rect(x, 0.0, edge - x, 1.0));
        s.push_quad(quad(rect(0.0, 0.0, 16_384.0, 1.0), WHITE));
        let [stored_x, _, stored_w, _] = instances(&s).quads[0].clip;
        assert_eq!(stored_x + stored_w, edge, "the premise: the f32 sum");
        assert!(
            f64::from(stored_x) + f64::from(stored_w) > f64::from(edge),
            "the premise: the exact sum is past it"
        );
        let (tested, clamped) = both_routings(&s, surface);
        assert_eq!(differing_pixels(&tested, &clamped), 0, "edge {edge}");
        let dropped_centre = edge as u32;
        assert_eq!(clamped.pixel(dropped_centre, 0)[0], 0, "edge {edge}");
        assert_eq!(clamped.pixel(dropped_centre - 1, 0)[0], 255, "edge {edge}");
    }
}

#[test]
fn nested_clips_clamp_to_their_intersection() {
    let surface = Size { w: 12, h: 1 };
    let mut s = Scene::default();
    // The inner clip reaches past the outer one: alone it keeps pixels 3 to 11, the outer
    // alone keeps 1 to 6, and the intersection, 3.25 to 7.5, keeps 3 to 6.
    s.push_clip(rect(1.5, 0.0, 6.0, 1.0));
    s.push_clip(rect(3.25, 0.0, 8.75, 1.0));
    s.push_quad(quad(rect(0.0, 0.0, 12.0, 1.0), WHITE));
    let (tested, clamped) = both_routings(&s, surface);
    assert_eq!(
        row(&clamped, 0, 0),
        [0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 0]
    );
    assert_eq!(differing_pixels(&tested, &clamped), 0);
}

// ---- The clamped shaders and their replicas -------------------------------------------------

/// The text of `snap_clip` in `clamp.wgsl`, which `build.rs` prepends to the clamped shaders
/// only; `snap_clip_wgsl` copies it.
const SNAP_CLIP_WGSL: &str = "fn snap_clip(clip: vec4<f32>) -> vec4<f32> {
        let first = clamp(ceil(clip.xy - vec2<f32>(0.5)), vec2<f32>(0.0), pc.viewport);
        let past = clamp(ceil(clip.xy + clip.zw - vec2<f32>(0.5)), vec2<f32>(0.0), pc.viewport);
        let size = max(past - first, vec2<f32>(0.0));
        if size.x == 0.0 || size.y == 0.0 {
            return vec4<f32>(0.0);
        }
        return vec4<f32>(first, size);
    }";

/// The two stages of each clamped shader that the reference copies: `(shader, function, text)`.
/// The fragment stages are the lines of the position variants' after the clip test, which the
/// `*_shade` functions of `shaders.rs` copy; the vertex stages differ from the position
/// variants' by the clamp of the corner and the missing `clip` output, which `clamped.rs`
/// models with `clip::snap_clip`.
const CLAMPED_REPLICATED_WGSL: [(&str, &str, &str); 8] = [
    (
        "quad_clamped",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, quad: QuadInput) -> QuadVarying {
            let corner = unit_corner(vertex_index);
            let size = quad.bounds.zw;
            let snapped = snap_clip(quad.clip);
            let pixel = quad.bounds.xy + corner * size;
            var out: QuadVarying;
            out.position = to_clip(clamp(pixel, snapped.xy, snapped.xy + snapped.zw));
            out.half_size = size * 0.5;
            out.centre = quad.bounds.xy + out.half_size;
            out.radii = quad.radii;
            out.fill = quad.fill;
            out.border = quad.border;
            out.border_width = quad.border_width;
            return out;
        }",
    ),
    (
        "quad_clamped",
        "fs_main",
        "@fragment
        fn fs_main(in: QuadVarying) -> @location(0) vec4<f32> {
            let local = in.position.xy - in.centre;
            let d = rounded_rect_distance(local, in.half_size, corner_radius(local, in.radii));
            let outer = clamp(0.5 - d, 0.0, 1.0);
            let inner = clamp(0.5 - (d + in.border_width), 0.0, 1.0);
            return in.fill * inner + in.border * (outer - inner);
        }",
    ),
    (
        "shadow_clamped",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, shadow: ShadowInput) -> ShadowVarying {
            let corner = unit_corner(vertex_index);
            let spread = 3.0 * max(shadow.blur, 0.0);
            let origin = shadow.bounds.xy - vec2<f32>(spread);
            let size = shadow.bounds.zw + vec2<f32>(2.0 * spread);
            let snapped = snap_clip(shadow.clip);
            let pixel = origin + corner * size;
            var out: ShadowVarying;
            out.position = to_clip(clamp(pixel, snapped.xy, snapped.xy + snapped.zw));
            out.half_size = shadow.bounds.zw * 0.5;
            out.centre = shadow.bounds.xy + out.half_size;
            out.color = shadow.color;
            out.radius = min(shadow.radius, min(out.half_size.x, out.half_size.y));
            out.sigma = max(shadow.blur, MIN_SIGMA);
            return out;
        }",
    ),
    (
        "shadow_clamped",
        "fs_main",
        "@fragment
        fn fs_main(in: ShadowVarying) -> @location(0) vec4<f32> {
            let p = in.position.xy - in.centre;
            return in.color * shadow_alpha(p, in.sigma, in.radius, in.half_size);
        }",
    ),
    (
        "glyph_clamped",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: GlyphInput) -> GlyphVarying {
            let corner = unit_corner(vertex_index);
            let snapped = snap_clip(glyph.clip);
            let pixel = glyph.bounds.xy + corner * glyph.bounds.zw;
            var out: GlyphVarying;
            out.position = to_clip(clamp(pixel, snapped.xy, snapped.xy + snapped.zw));
            out.bounds = glyph.bounds;
            out.uv_rect = glyph.uv / vec4<f32>(pc.atlas_size, pc.atlas_size);
            out.color = glyph.color;
            out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
            return out;
        }",
    ),
    (
        "glyph_clamped",
        "fs_main",
        "@fragment
        fn fs_main(in: GlyphVarying) -> @location(0) vec4<f32> {
            let uv = in.uv_rect.xy + (in.position.xy - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw;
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
        "color_glyph_clamped",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: ColorGlyphInput) -> ColorGlyphVarying {
            let corner = unit_corner(vertex_index);
            let snapped = snap_clip(glyph.clip);
            let pixel = glyph.bounds.xy + corner * glyph.bounds.zw;
            var out: ColorGlyphVarying;
            out.position = to_clip(clamp(pixel, snapped.xy, snapped.xy + snapped.zw));
            out.bounds = glyph.bounds;
            out.uv_rect = glyph.uv / vec4<f32>(pc.atlas_size, pc.atlas_size);
            out.opacity = glyph.opacity;
            out.color_factor = glyph.color_factor;
            out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
            return out;
        }",
    ),
    (
        "color_glyph_clamped",
        "fs_main",
        "@fragment
        fn fs_main(in: ColorGlyphVarying) -> @location(0) vec4<f32> {
            let uv = in.uv_rect.xy + (in.position.xy - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw;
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

fn clamped_source(shader: &str) -> &'static str {
    match shader {
        "quad_clamped" => QUAD_CLAMPED_WGSL,
        "shadow_clamped" => SHADOW_CLAMPED_WGSL,
        "glyph_clamped" => GLYPH_CLAMPED_WGSL,
        "color_glyph_clamped" => COLOR_GLYPH_CLAMPED_WGSL,
        other => panic!("no clamped shader {other}"),
    }
}

#[test]
fn the_clamped_replicas_match_the_sources() {
    for (shader, name, snapshot) in CLAMPED_REPLICATED_WGSL {
        assert_eq!(
            wgsl_function(clamped_source(shader), name),
            normalise(snapshot),
            "the shader changed: update its replica in src/testing/reference/shaders.rs and \
             this snapshot (fn {name} in shaders/{shader}.wgsl)"
        );
    }
    // The one `snap_clip` is `clamp.wgsl`'s, and no clamped shader defines a second.
    assert_eq!(
        wgsl_function(CLAMP_WGSL, "snap_clip"),
        normalise(SNAP_CLIP_WGSL),
        "fn snap_clip of clamp.wgsl changed: update snap_clip_wgsl and this snapshot"
    );
    for shader in [
        "quad_clamped",
        "shadow_clamped",
        "glyph_clamped",
        "color_glyph_clamped",
    ] {
        assert!(
            !clamped_source(shader).contains("fn snap_clip"),
            "{shader}.wgsl defines its own snap_clip"
        );
    }
    // The helpers each shader keeps are its position twin's, which the replicas copy once.
    for (clamped, twin, helpers) in [
        (
            QUAD_CLAMPED_WGSL,
            QUAD_POSITION_WGSL,
            &["corner_radius", "rounded_rect_distance"][..],
        ),
        (
            SHADOW_CLAMPED_WGSL,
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
        ),
    ] {
        for helper in helpers {
            assert_eq!(
                wgsl_function(clamped, helper),
                wgsl_function(twin, helper),
                "fn {helper} differs between a clamped shader and its twin"
            );
        }
    }
    // The bindings of the glyph kinds are their twins' text, line for line.
    for (clamped, twin) in [
        (GLYPH_CLAMPED_WGSL, GLYPH_POSITION_WGSL),
        (COLOR_GLYPH_CLAMPED_WGSL, COLOR_GLYPH_POSITION_WGSL),
    ] {
        for binding in [
            "@group(0) @binding(0) var atlas: texture_2d<f32>;",
            "@group(0) @binding(1) var atlas_sampler: sampler;",
        ] {
            assert!(
                clamped.contains(binding) && twin.contains(binding),
                "{binding}"
            );
        }
    }
}

/// Fails unless the WGSL `snap_clip` gives the rectangle `snap_clip` gives, for `clip` on
/// `surface`: the same whole numbers, and all zeros for an empty rectangle.
fn assert_same_snap(clip: [f32; 4], surface: Size) {
    let rust = snap_clip(clip, surface);
    let wgsl = snap_clip_wgsl(clip, [surface.w as f32, surface.h as f32]);
    let want = [rust.x, rust.y, rust.w, rust.h].map(|n| n as f32);
    assert_eq!(wgsl, want, "clip {clip:?} on {surface:?}");
}

/// Steps of 1/64 px, which an `f32` holds exactly up to 2^18.
const STEP_PX: f32 = 1.0 / 64.0;

#[test]
fn the_wgsl_snap_matches_the_rust_snap() {
    let poco = Size { w: 1268, h: 2756 };
    let widest = Size {
        w: 16_384,
        h: 16_384,
    };
    // The cases of the Rust snap's own tests: whole and half pixel clips, clips narrower than
    // a centre, NaN and negative clips, clips past the surface. The NaN and infinity cases check
    // the replica, whose `max` and `min` drop a NaN as Rust's do; SPIR-V leaves `FClamp` and
    // `FMax` undefined for NaN, so they are no promise about a GPU. A real clip is finite
    // (`Scene::push_clip` intersects with `NO_CLIP` through `f32::max` and `f32::min`).
    let small = Size { w: 12, h: 12 };
    for clip in [
        [0.0, 0.0, 12.0, 12.0],
        [1.5, 2.5, 4.0, 4.5],
        [1.25, 2.75, 3.5, 0.5],
        [2.4, 2.6, 5.1, 5.9],
        [-3.0, -3.0, 8.5, 8.5],
        [7.5, 7.5, 40.0, 40.0],
        [2.6, 2.6, 0.3, 0.3],
        [2.5, 2.5, 0.0, 0.0],
        [f32::NAN, 0.0, 5.0, 5.0],
        [0.0, 0.0, f32::NAN, 5.0],
        [f32::NEG_INFINITY, 0.0, f32::INFINITY, 5.0],
        [0.0, 0.0, -5.0, 5.0],
        [9.0, 9.0, -3.0, -3.0],
        [-1e30, -1e30, 3e30, 3e30],
        [0.0, 0.0, f32::INFINITY, f32::INFINITY],
        [100.0, 0.0, 5.0, 5.0],
        NO_CLIP.to_array(),
    ] {
        assert_same_snap(clip, small);
    }
    // Every half pixel and its two `f32` neighbours, as a left and as a right edge, on both
    // axes.
    let neighbours = |k: u32, surface: Size| {
        let half = k as f32 + 0.5;
        for edge in [half, half.next_up(), half.next_down()] {
            for clip in [
                [edge, 0.0, 50.0, 1.0],
                [0.0, 0.0, edge, 1.0],
                [0.0, edge, 1.0, 50.0],
                [0.0, 0.0, 1.0, edge],
            ] {
                assert_same_snap(clip, surface);
            }
        }
    };
    for k in 0..=poco.h {
        neighbours(k, poco);
    }
    for k in (8_190..=8_194).chain(16_318..=16_383) {
        neighbours(k, widest);
    }
    // The sum rounded to `f32` first: the exact sum is past the half pixel, the `f32` sum is on it.
    assert_same_snap([8_190.25, 0.0, 2.25 + 2.0_f32.powi(-12), 1.0], widest);
    assert_same_snap([0.010_009_767, 0.0, 1_267.5 - 0.010_009_767, 1.0], widest);
    // Every edge at 1/64 px steps over a 64 px row and the last 64 px of the widest one.
    let edges = |from: f32| (0..66 * 64).map(move |i| from + i as f32 * STEP_PX);
    for (surface, from) in [(Size { w: 64, h: 1 }, -2.0), (widest, 16_320.0 - 2.0)] {
        for x in edges(from) {
            for w in [0.0, STEP_PX, 0.5, 1.0, 3.25, 70.0] {
                assert_same_snap([x, 0.0, w, 1.0], surface);
            }
        }
        for x in [from + 2.0, from + 2.25, from + 3.5] {
            for w in edges(-2.0) {
                assert_same_snap([x, 0.0, w, 1.0], surface);
            }
        }
    }
}

// ---- Lines ----------------------------------------------------------------------------------

/// The two stages of `line_clamped.wgsl` that the reference copies: `(function, text)`. The
/// vertex stage is `line.wgsl`'s without the `clip` output, so `line_vertex` copies both; the
/// fragment stage is `line.wgsl`'s after its clip test, which `line_shade` copies.
const LINE_CLAMPED_REPLICATED_WGSL: [(&str, &str); 2] = [
    (
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, line: LineInput) -> LineVarying {
            let start = line.points.xy;
            let delta = line.points.zw - start;
            let len = length(delta);
            var dir = vec2<f32>(1.0, 0.0);
            if len > 0.0 {
                dir = delta / len;
            }
            let normal = vec2<f32>(-dir.y, dir.x);
            let pad = line.half_width + FEATHER_PAD;
            let corner = unit_corner(vertex_index);
            let along = -pad + corner.x * (len + 2.0 * pad);
            let across = -pad + corner.y * (2.0 * pad);
            var out: LineVarying;
            out.position = to_clip(start + dir * along + normal * across);
            out.points = line.points;
            out.color = line.color;
            out.half_width = line.half_width;
            return out;
        }",
    ),
    (
        "fs_main",
        "@fragment
        fn fs_main(in: LineVarying) -> @location(0) vec4<f32> {
            let d = segment_distance(in.position.xy, in.points.xy, in.points.zw) - in.half_width;
            let coverage = clamp(0.5 - d, 0.0, 1.0);
            return in.color * coverage;
        }",
    ),
];

#[test]
fn the_clamped_line_replica_matches_its_source() {
    for (name, snapshot) in LINE_CLAMPED_REPLICATED_WGSL {
        assert_eq!(
            wgsl_function(LINE_CLAMPED_WGSL, name),
            normalise(snapshot),
            "the shader changed: update its replica in src/testing/reference/shaders.rs and \
             this snapshot (fn {name} in shaders/line_clamped.wgsl)"
        );
    }
    // The helper is line.wgsl's, which the replica copies once, and the vertex stage keeps
    // every line of line.wgsl's but the `clip` output.
    assert_eq!(
        wgsl_function(LINE_CLAMPED_WGSL, "segment_distance"),
        wgsl_function(LINE_WGSL, "segment_distance")
    );
    assert_eq!(
        wgsl_function(LINE_CLAMPED_WGSL, "vs_main"),
        wgsl_function(LINE_WGSL, "vs_main").replace(" out.clip = line.clip;", "")
    );
    // No stage of the clamped shader tests the clip, in the function bodies the replica reads
    // or anywhere else in the file's code.
    let code = normalise(LINE_CLAMPED_WGSL);
    for token in ["outside_clip", "discard"] {
        assert!(!code.contains(token), "line_clamped.wgsl has {token}");
    }
}

/// One line in each of its two routes, over a 24 by 20 px surface and a clip of
/// `x 4.5 to 19.5, y 3.25 to 17.75`: a diagonal, a thin horizontal and a dot inside it, a line
/// across it, and a dot that reaches over its top edge.
fn lines_in_a_clip(s: &mut Scene) {
    let line = |from: [f32; 2], to: [f32; 2], width: f32, color: Rgba| Line {
        from,
        to,
        width,
        color,
    };
    s.push_clip(rect(4.5, 3.25, 15.0, 14.5));
    s.push_line(line([8.0, 8.0], [15.0, 13.0], 2.5, WHITE));
    s.push_line(line(
        [7.0, 10.0],
        [16.0, 10.0],
        0.5,
        Rgba(250, 120, 20, 200),
    ));
    s.push_line(line(
        [12.0, 12.5],
        [12.0, 12.5],
        2.0,
        Rgba(20, 200, 90, 255),
    ));
    s.push_line(line([0.0, 12.0], [24.0, 9.0], 3.0, Rgba(200, 40, 40, 230)));
    s.push_line(line([10.0, 5.0], [10.0, 5.0], 3.0, Rgba(40, 90, 250, 255)));
}

#[test]
fn routed_lines_draw_like_the_clip_test() {
    let surface = Size { w: 24, h: 20 };
    let mut clipped = Scene::default();
    lines_in_a_clip(&mut clipped);
    let routes: Vec<bool> = clipped
        .lines
        .iter()
        .map(|c| line_inside_clip(&c.item, c.clip, surface))
        .collect();
    // Both routes are in the scene, or equal images prove nothing about the router.
    assert_eq!(routes, [true, true, true, false, false]);
    let (tested, clamped) = both_routings(&clipped, surface);
    assert_eq!(differing_pixels(&tested, &clamped), 0);
    // The clip cuts something: the same lines drawn with no clip at all differ.
    let (no_clip, _) = both_routings(&without_clip(&clipped), surface);
    assert!(differing_pixels(&tested, &no_clip) > 10);
    // The routes decide: a line that crosses its clip, drawn with no test, is another image.
    let crossing = instances(&clipped).lines[3];
    let [with_test, without_test] =
        [draw_line, clamped::draw_line_without_test].map(|draw: fn(&mut Target, &LineInstance)| {
            let mut target = Target::new(Image::filled(surface, clear_pixel(BLACK)));
            draw(&mut target, &crossing);
            target.finish().image
        });
    assert!(differing_pixels(&with_test, &without_test) > 10);
    dividers_past_the_edge_draw_like_the_clip_test(surface);
}

/// Two dividers drawn from past the left edge to past the right edge of a 24 px wide surface:
/// the first under a clip that ends at the surface's right edge, the second under a clip that
/// ends 5 px short of it.
fn dividers_past_the_edge(s: &mut Scene) {
    let divider = |y| Line {
        from: [-6.0, y],
        to: [30.0, y],
        width: 2.0,
        color: Rgba(240, 240, 240, 255),
    };
    s.push_clip(rect(0.0, 3.25, 24.0, 14.5));
    s.push_line(divider(6.0));
    s.pop_clip();
    s.push_clip(rect(0.0, 3.25, 19.0, 14.5));
    s.push_line(divider(12.0));
    s.pop_clip();
}

/// A divider under a clip on the surface's edge needs no test and a divider under a clip short of
/// it does, and both routings give the same image.
fn dividers_past_the_edge_draw_like_the_clip_test(surface: Size) {
    let mut s = Scene::default();
    dividers_past_the_edge(&mut s);
    let routes: Vec<bool> = s
        .lines
        .iter()
        .map(|c| line_inside_clip(&c.item, c.clip, surface))
        .collect();
    assert_eq!(routes, [true, false]);
    let (tested, clamped) = both_routings(&s, surface);
    assert_eq!(differing_pixels(&tested, &clamped), 0);
    // Both dividers draw something, and the second, drawn with no test, would cross its clip.
    assert!(differing_pixels(&tested, &draw(surface, BLACK, |_| {})) > 40);
    let past = instances(&s).lines[1];
    let mut target = Target::new(Image::filled(surface, clear_pixel(BLACK)));
    let mut with_test = Target::new(Image::filled(surface, clear_pixel(BLACK)));
    clamped::draw_line_without_test(&mut target, &past);
    draw_line(&mut with_test, &past);
    assert!(differing_pixels(&target.finish().image, &with_test.finish().image) > 5);
}

/// `scene`'s lines pushed again with no clip.
fn without_clip(scene: &Scene) -> Scene {
    let mut out = Scene::default();
    for c in &scene.lines {
        out.push_line(c.item);
    }
    out
}
