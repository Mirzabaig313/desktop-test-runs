//! The glass shader's replica: the shader's source it copies, and what its parts promise: a bend
//! within the lens, a normal that is the distance's gradient, filters that leave a colour alone at
//! their neutral values.

use crate::glass::LENS_BEND;
use crate::scene::{Glass, GlassBand, GlassLift, Scene};
use crate::test_support::{glass_at, rect};
use crate::test_support::{normalise, wgsl_function};
use crate::testing::instances;
use crate::testing::reference::glass::Texels;
use crate::testing::reference::glass::composite::{
    glass_fs_main, glass_vs_main, lens_bend, processed, rounded_rect_normal,
};
use crate::testing::reference::shaders::rounded_rect_distance;

/// `LENS_BEND` in the shader is the number the reach counts in Rust.
#[test]
fn lens_bend_is_one_number() {
    assert!(GLASS_WGSL.contains(&format!("const LENS_BEND: f32 = {LENS_BEND:.1};")));
}

const GLASS_WGSL: &str = include_str!("../../../../../shaders/glass.wgsl");

/// The functions of `glass.wgsl` that `composite.rs` copies, as they were when it was last brought
/// in line with them.
const GLASS_REPLICATED_WGSL: [(&str, &str); 13] = [
    (
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, glass: GlassInput) -> GlassVarying {
            let corner = unit_corner(vertex_index);
            let size = glass.bounds.zw;
            let half_size = size * 0.5;
            let origin = vec2<f32>(f32(glass.backdrop_origin & 0xffffu), f32(glass.backdrop_origin >> 16u));
            let place = glass.backdrop;
            var out: GlassVarying;
            out.position = to_clip(glass.bounds.xy + corner * size);
            out.rect = vec4<f32>(glass.bounds.xy + half_size, half_size);
            out.radii = glass.radii;
            out.tint = glass.tint;
            out.border = glass.border;
            out.clip = glass.clip;
            out.stops_a = glass.stops_a;
            out.stops_b = glass.stops_b;
            out.stops_c = glass.stops_c;
            out.inside = vec4<f32>(place.xy + 0.5, place.xy + place.zw - 0.5);
            out.mapping = vec4<f32>(place.xy - origin + 0.25, pc.atlas_size);
            out.bands = glass.bands;
            out.filters = glass.filters;
            out.color_factor = glass.color_factor;
            out.opacity = glass.opacity;
            return out;
        }",
    ),
    (
        "rounded_rect_normal",
        "fn rounded_rect_normal(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> vec2<f32> {
            let r = min(radius, min(half_size.x, half_size.y));
            let q = abs(p) - half_size + vec2<f32>(r);
            let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
            if q.x > 0.0 && q.y > 0.0 {
                return side * normalize(q);
            }
            if q.x > q.y {
                return vec2<f32>(side.x, 0.0);
            }
            return vec2<f32>(0.0, side.y);
        }",
    ),
    (
        "lens_bend",
        "fn lens_bend(depth: f32, lens_px: f32) -> f32 {
            if depth >= lens_px {
                return 0.0;
            }
            let left = 1.0 - depth / lens_px;
            return LENS_BEND * lens_px * left * left;
        }",
    ),
    (
        "backdrop_at",
        "fn backdrop_at(at: vec2<f32>, inside: vec4<f32>, mapping: vec4<f32>) -> vec3<f32> {
            let texel = clamp(at * 0.5 + mapping.xy, inside.xy, inside.zw);
            return textureSampleLevel(backdrop_target, linear_sampler, texel / mapping.zw, 0.0).rgb;
        }",
    ),
    (
        "srgb_encoded",
        "fn srgb_encoded(linear: vec3<f32>) -> vec3<f32> {
            let low = linear * 12.92;
            let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
            return select(high, low, linear <= vec3<f32>(0.0031308));
        }",
    ),
    (
        "srgb_decoded",
        "fn srgb_decoded(encoded: vec3<f32>) -> vec3<f32> {
            let low = encoded / 12.92;
            let high = pow((encoded + 0.055) / 1.055, vec3<f32>(2.4));
            return select(high, low, encoded <= vec3<f32>(0.04045));
        }",
    ),
    (
        "processed",
        "fn processed(linear: vec3<f32>, filters: vec3<f32>) -> vec3<f32> {
            let zero = vec3<f32>(0.0);
            let one = vec3<f32>(1.0);
            let encoded = srgb_encoded(clamp(linear, zero, one));
            let grey = vec3<f32>(dot(encoded, LUMINANCE));
            let saturated = clamp(grey + (encoded - grey) * filters.x, zero, one);
            let contrasted = clamp((saturated - 0.5) * filters.y + 0.5, zero, one);
            return srgb_decoded(clamp(contrasted * filters.z, zero, one));
        }",
    ),
    (
        "band_share",
        "fn band_share(d: f32, width: f32, outer: f32) -> f32 {
            return (outer - clamp(0.5 - (d + width), 0.0, 1.0)) / outer;
        }",
    ),
    (
        "glow_fall",
        "fn glow_fall(depth: f32, width: f32) -> f32 {
            if depth >= width {
                return 0.0;
            }
            let left = 1.0 - depth / width;
            return left * left;
        }",
    ),
    (
        "ramp",
        "fn ramp(t: f32, low: f32, high: f32, start: f32, end: f32) -> f32 {
            return start + (end - start) * ((t - low) / (high - low));
        }",
    ),
    (
        "highlight_alpha",
        "fn highlight_alpha(t: f32, a: vec4<f32>, b: vec4<f32>, c: vec4<f32>) -> f32 {
            if t <= a.x {
                return b.y;
            }
            if t <= a.y {
                return ramp(t, a.x, a.y, b.y, b.z);
            }
            if t <= a.z {
                return ramp(t, a.y, a.z, b.z, b.w);
            }
            if t <= a.w {
                return ramp(t, a.z, a.w, b.w, c.x);
            }
            if t <= b.x {
                return ramp(t, a.w, b.x, c.x, c.y);
            }
            return c.y;
        }",
    ),
    (
        "lit",
        "fn lit(color: vec3<f32>, factor: f32, alpha: f32) -> vec3<f32> {
            return color + (vec3<f32>(factor) - color) * alpha;
        }",
    ),
    (
        "fs_main",
        "@fragment
        fn fs_main(in: GlassVarying) -> @location(0) vec4<f32> {
            let position = surface_px(in.position.xy);
            if outside_clip(position, in.clip) {
                discard;
            }
            let local = position - in.rect.xy;
            let half_size = in.rect.zw;
            let radius = corner_radius(local, in.radii);
            let d = rounded_rect_distance(local, half_size, radius);
            let outer = clamp(0.5 - d, 0.0, 1.0);
            if outer == 0.0 {
                return vec4<f32>(0.0);
            }
            let depth = max(-d, 0.0);
            let normal = rounded_rect_normal(local, half_size, radius);
            let bent = position - normal * lens_bend(depth, in.filters.w);
            let seen = processed(backdrop_at(bent, in.inside, in.mapping), in.filters.xyz);
            var color = in.tint.rgb + seen * (1.0 - in.tint.a);
            color = lit(color, in.color_factor, in.bands.w * glow_fall(depth, in.bands.z));
            let facing = max(dot(normal, LIGHT), 0.0);
            color = lit(color, in.color_factor, in.bands.y * facing * band_share(d, in.bands.x, outer));
            let line = band_share(d, in.stops_c.w, outer);
            color = color * (1.0 - in.border.a * line) + in.border.rgb * line;
            let t = 0.5 + 0.5 * (local.x + local.y) / (half_size.x + half_size.y);
            let rim = highlight_alpha(t, in.stops_a, in.stops_b, in.stops_c);
            color = lit(color, in.color_factor, rim * band_share(d, in.stops_c.z, outer));
            return vec4<f32>(color * outer, outer) * in.opacity;
        }",
    ),
];

#[test]
fn glass_replica_matches_the_shader_source() {
    for (name, snapshot) in GLASS_REPLICATED_WGSL {
        assert_eq!(
            wgsl_function(GLASS_WGSL, name),
            normalise(snapshot),
            "the shader changed: update src/testing/reference/glass/composite.rs and this snapshot \
             (fn {name} in shaders/glass.wgsl)"
        );
    }
    let functions = GLASS_WGSL.matches("\nfn ").count();
    assert_eq!(
        functions,
        GLASS_REPLICATED_WGSL.len(),
        "a function with no snapshot"
    );
    for constant in [
        "const LIGHT: vec2<f32> = vec2<f32>(-0.70710678, -0.70710678);",
        "const LUMINANCE: vec3<f32> = vec3<f32>(0.213, 0.715, 0.072);",
    ] {
        assert!(GLASS_WGSL.contains(constant), "{constant}");
    }
}

#[test]
fn bend_stays_within_two_lenses() {
    // The surface's reach counts this much and no more.
    for lens in [0.5, 1.0, 12.0, 36.0, 256.0] {
        assert_eq!(lens_bend(0.0, lens), 2.0 * lens, "the most at the edge");
        assert_eq!(lens_bend(lens, lens), 0.0, "none at its width");
        let mut last = 2.0 * lens;
        for step in 1..=100 {
            let bend = lens_bend(lens * step as f32 / 100.0, lens);
            assert!(
                (0.0..=last).contains(&bend),
                "{lens} at {step}: {bend} after {last}"
            );
            last = bend;
        }
    }
    // No lens: a number, not 0 over 0.
    assert_eq!(lens_bend(0.0, 0.0), 0.0);
}

/// Rows of macOS's own glass at 2x, as `LENS_BEND`'s doc gives them: how far from the edge a row
/// is, and how far from it the row lies that it repeats.
const MEASURED_ROWS: [(f32, f32); 8] = [
    (1.5, 23.5),
    (2.5, 20.5),
    (3.5, 18.5),
    (4.5, 16.5),
    (5.5, 15.5),
    (6.5, 13.5),
    (7.5, 12.5),
    (8.5, 11.5),
];

#[test]
fn lens_follows_the_measured_rows() {
    // The rows are whole ones, so half a row is the measure's own step; two of them round worse.
    let mut squares = 0.0;
    for (depth, repeats) in MEASURED_ROWS {
        let reads = depth + lens_bend(depth, 13.5);
        assert!(
            (reads - repeats).abs() <= 0.75,
            "{depth}: reads {reads}, not {repeats}"
        );
        squares += (reads - repeats).powi(2);
    }
    let rms = (squares / MEASURED_ROWS.len() as f32).sqrt();
    assert!(rms < 0.45, "{rms} px off in the mean");
}

#[test]
fn normal_is_the_distance_gradient() {
    let half = [60.0, 24.0];
    let step = 1.0 / 16.0;
    for radius in [0.0, 8.0, 24.0] {
        for (x, y) in [
            (-59.5, 0.5),
            (3.5, -23.5),
            (-57.5, -22.5),
            (58.5, 21.5),
            (44.5, 22.5),
        ] {
            let d = |x: f32, y: f32| rounded_rect_distance([x, y], half, radius);
            let gradient = [
                (d(x + step, y) - d(x - step, y)) / (2.0 * step),
                (d(x, y + step) - d(x, y - step)) / (2.0 * step),
            ];
            let normal = rounded_rect_normal([x, y], half, radius);
            let length = (normal[0] * normal[0] + normal[1] * normal[1]).sqrt();
            assert!((length - 1.0).abs() < 1e-5, "{normal:?} is no unit vector");
            for axis in 0..2 {
                assert!(
                    (normal[axis] - gradient[axis]).abs() < 0.02,
                    "radius {radius} at ({x}, {y}): {normal:?} against {gradient:?}"
                );
            }
        }
    }
}

#[test]
fn neutral_filters_leave_the_colour() {
    let colour = [0.04, 0.5, 0.91];
    let same = processed(colour, [1.0, 1.0, 1.0, 0.0]);
    for c in 0..3 {
        assert!((same[c] - colour[c]).abs() < 1e-5, "{same:?}");
    }
    let [r, g, b] = processed(colour, [0.0, 1.0, 1.0, 0.0]);
    assert!(
        (r - g).abs() < 1e-6 && (g - b).abs() < 1e-6,
        "no saturation is grey"
    );
    // The strongest values the scene lets through stay inside 0..1.
    for filters in [[4.0, 2.0, 2.0, 0.0], [4.0, 0.0, 2.0, 0.0], [0.0; 4]] {
        for c in processed(colour, filters) {
            assert!((0.0..=1.0).contains(&c), "{filters:?}: {c}");
        }
    }
}

#[test]
fn the_fringe_reads_within_the_lens() {
    // A pixel of the antialiased fringe lies outside the edge. It is bent as the edge is: more
    // would read past what the reach counts.
    let no_band = GlassBand {
        width_px: 0.0,
        alpha: 0.0,
    };
    let bounds = rect(40.0, 40.0, 40.0, 40.0);
    let mut scene = Scene::default();
    scene.push_glass(Glass {
        radii: [0.0; 4],
        tint: crate::color::Rgba(0, 0, 0, 0),
        border_width: 0.0,
        lens_px: 8.0,
        saturation: 1.0,
        lift: GlassLift {
            contrast: 1.0,
            brightness: 1.0,
        },
        highlight_width_px: 0.0,
        specular: no_band,
        glow: no_band,
        ..glass_at(bounds)
    });
    let mut glass = instances(&scene).glass[0];
    glass.backdrop = [0.0, 0.0, 64.0, 64.0];
    // Each column's red is its own number over 64, so the red read is the position read.
    let mut level = Texels::zeroed(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            level.set(x, y, [x as f32 / 64.0, 0.0, 0.0, 1.0]);
        }
    }
    let [red, _, _, coverage] =
        glass_fs_main(&glass_vs_main(&glass), [39.6, 60.0], &level).expect("inside the clip");
    assert!((coverage - 0.1).abs() < 1e-4, "{coverage} of the pixel");
    // A texel's centre stands for a point a quarter of a texel, half a pixel, before it.
    let read_px = (red / coverage * 64.0 + 0.5) * 2.0 - 0.5;
    assert!((read_px - (39.6 + 16.0)).abs() < 0.01, "read at {read_px}");
}
