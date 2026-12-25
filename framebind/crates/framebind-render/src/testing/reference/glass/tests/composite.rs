//! The glass shader's replica: the shader's source it copies, and what its parts promise: a bend
//! within the lens and on its own half, a normal that is the distance's gradient, the tone curve on
//! the encoded luma, and a rim brightest at the top and the bottom.

use crate::scene::{Glass, GlassRim, Scene};
use crate::test_support::{glass_at, lens_of, rect};
use crate::test_support::{normalise, wgsl_function};
use crate::testing::instances;
use crate::testing::reference::glass::Texels;
use crate::testing::reference::glass::composite::{
    LayerRungs, glass_fs_main, glass_vs_main, lens_bend, rounded_rect_normal,
};
use crate::testing::reference::shaders::rounded_rect_distance;

const GLASS_WGSL: &str = include_str!("../../../../../shaders/glass.wgsl");

/// The functions of `glass.wgsl` that `composite.rs` copies, as they were when it was last brought
/// in line with them.
const GLASS_REPLICATED_WGSL: [(&str, &str); 13] = [
    (
        "inside_place",
        "fn inside_place(read: f32, place: vec4<f32>) -> vec4<f32> {
            let texels = vec2<f32>(
                f32(1u << (max(u32(read), 1u) - 1u)),
                f32(1u << (max(u32(ceil(read)), 1u) - 1u)),
            );
            let finer = ceil(place.zw / texels.x) * texels.x - 0.5 * texels.x;
            let smaller = ceil(place.zw / texels.y) * texels.y - 0.5 * texels.y;
            let start = place.xy + 0.5 * texels.y;
            return vec4<f32>(start, max(start, place.xy + min(finer, smaller)));
        }",
    ),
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
            out.tone = glass.tone;
            out.border = glass.border;
            out.clip = glass.clip;
            out.lens_rim = glass.lens_rim;
            out.rim_c = glass.rim_c;
            out.rim_mix = glass.rim_mix;
            out.sharp_inside = inside_place(glass.sharp_read, place);
            out.blurred_inside = inside_place(glass.blurred_read, place);
            // A texel of the target is the mean of the two by two surface pixels it covers, so its centre is
            // theirs. `atlas_size` is the backdrop target's size for this pipeline.
            out.mapping = vec4<f32>(place.xy - origin, pc.atlas_size);
            out.border_width = glass.border_width;
            out.color_factor = glass.color_factor;
            out.opacity = glass.opacity;
            out.reads = vec3<f32>(glass.sharp_read, glass.blurred_read, glass.blurred_bend);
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
        "fn lens_bend(depth: f32, band: f32, curve: f32, half: f32) -> f32 {
            if depth >= curve {
                return 0.0;
            }
            let left = 1.0 - depth / curve;
            return min(band * left * left, max(half - depth, 0.0));
        }",
    ),
    (
        "backdrop_at",
        "fn backdrop_at(read: f32, at: vec2<f32>, inside: vec4<f32>, mapping: vec4<f32>) -> vec3<f32> {
            let uv = clamp(at * 0.5 + mapping.xy, inside.xy, inside.zw) / mapping.zw;
            if read >= 2.0 {
                return textureSampleLevel(wide_blurs, linear_sampler, uv, read - 2.0).rgb;
            }
            if read <= 0.0 {
                return textureSampleLevel(backdrop_target, linear_sampler, uv, 0.0).rgb;
            }
            let light = textureSampleLevel(light_blur, linear_sampler, uv, 0.0).rgb;
            if read <= 1.0 {
                return mix(textureSampleLevel(backdrop_target, linear_sampler, uv, 0.0).rgb, light, read);
            }
            return mix(light, textureSampleLevel(wide_blurs, linear_sampler, uv, 0.0).rgb, read - 1.0);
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
        "mixed",
        "fn mixed(sharp: vec3<f32>, blurred: vec3<f32>, mix: vec2<f32>) -> vec3<f32> {
            let apart = sharp - blurred;
            return blurred + mix.x * min(apart, vec3<f32>(0.0)) + mix.y * max(apart, vec3<f32>(0.0));
        }",
    ),
    (
        "toned",
        "fn toned(color: vec3<f32>, tone: vec4<f32>, factor: f32) -> vec3<f32> {
            let y = dot(color, REC709);
            let curve = tone.x * factor + tone.y * y + tone.z * (y * y);
            return vec3<f32>(curve) + tone.w * (color - vec3<f32>(y));
        }",
    ),
    (
        "side_share",
        "fn side_share(upright: f32, power: f32, floor: f32) -> f32 {
            var share = 1.0;
            if power > 0.0 {
                share = 0.0;
                if upright > 0.0 {
                    share = pow(upright, power);
                }
            }
            return floor + (1.0 - floor) * share;
        }",
    ),
    (
        "fall",
        "fn fall(depth: f32, width: f32) -> f32 {
            if width <= 0.0 {
                return 0.0;
            }
            return exp(-depth / width);
        }",
    ),
    (
        "rim_light",
        "fn rim_light(
            color: vec3<f32>,
            depth: f32,
            upright: f32,
            c: vec4<f32>,
            widths: vec2<f32>,
            side: vec2<f32>,
            factor: f32,
        ) -> f32 {
            let dark = clamp(1.0 - (color.x + color.y + color.z) / 3.0, 0.0, 1.0);
            let line = (c.x + c.z * dark) * fall(depth, widths.x);
            let glow = (c.y + c.w * dark) * fall(depth, widths.y);
            return side_share(upright, side.x, side.y) * (line + glow) / 255.0 * factor;
        }",
    ),
    (
        "band_share",
        "fn band_share(d: f32, width: f32, outer: f32) -> f32 {
            return (outer - clamp(0.5 - (d + width), 0.0, 1.0)) / outer;
        }",
    ),
    (
        "fs_main",
        "@fragment
        fn fs_main(in: GlassVarying) -> @location(0) vec4<f32> {
            let position = surface_px(in.position.xy);
            // Explicit-LOD sampling needs no derivatives, so discarding first is safe.
            if outside_clip(position, in.clip) {
                discard;
            }
            let local = position - in.rect.xy;
            let half_size = in.rect.zw;
            let radius = corner_radius(local, in.radii);
            let d = rounded_rect_distance(local, half_size, radius);
            // Analytic 1-pixel antialiasing, as the quad's edge.
            let outer = clamp(0.5 - d, 0.0, 1.0);
            if outer == 0.0 {
                return vec4<f32>(0.0);
            }
            // Not below 0 on the antialiased fringe: the bend never passes its most at the edge.
            let depth = max(-d, 0.0);
            let normal = rounded_rect_normal(local, half_size, radius);
            let bend = lens_bend(depth, in.lens_rim.x, in.lens_rim.y, min(half_size.x, half_size.y));
            // The lens bends the sharp read. A wide blur stays where it is, as Apple's does: bent, it would
            // carry the colour outside the surface further in.
            let sharp = backdrop_at(in.reads.x, position - normal * bend, in.sharp_inside, in.mapping);
            let blurred_from = position - normal * (bend * in.reads.z);
            let blurred = backdrop_at(in.reads.y, blurred_from, in.blurred_inside, in.mapping);
            let tonal = toned(mixed(sharp, blurred, in.rim_mix.zw), in.tone, in.color_factor);
            let upright = abs(normal.y);
            let rim = rim_light(tonal, depth, upright, in.rim_c, in.lens_rim.zw, in.rim_mix.xy, in.color_factor);
            var color = srgb_decoded(clamp(tonal + vec3<f32>(rim), vec3<f32>(0.0), vec3<f32>(1.0)));
            let line = band_share(d, in.border_width, outer);
            color = color * (1.0 - in.border.a * line) + in.border.rgb * line;
            // The glass holds the backdrop already, toned, so at an opacity of 1 it is opaque where it
            // covers. Below 1 the sharp content shows through by the rest, as through any faded element.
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
    let constant = "const REC709: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);";
    assert!(GLASS_WGSL.contains(constant), "{constant}");
}

#[test]
fn bend_stays_within_two_lenses() {
    // The surface's reach counts this much and no more.
    for lens in [0.5, 1.0, 12.0, 36.0, 256.0] {
        assert_eq!(
            lens_bend(0.0, 2.0 * lens, lens, f32::INFINITY),
            2.0 * lens,
            "the most at the edge"
        );
        assert_eq!(
            lens_bend(lens, 2.0 * lens, lens, f32::INFINITY),
            0.0,
            "none at its width"
        );
        let mut last = 2.0 * lens;
        for step in 1..=100 {
            let bend = lens_bend(lens * step as f32 / 100.0, 2.0 * lens, lens, f32::INFINITY);
            assert!(
                (0.0..=last).contains(&bend),
                "{lens} at {step}: {bend} after {last}"
            );
            last = bend;
        }
    }
    // No lens: a number, not 0 over 0.
    assert_eq!(lens_bend(0.0, 0.0, 0.0, f32::INFINITY), 0.0);
}

#[test]
fn guard_holds_the_bend_to_the_middle() {
    // A band of half the side whose curve is longer than the side: unguarded, the read near the
    // edge would pass the middle into the other half. The guard holds every read on its own half.
    let half = 10.0;
    for curve in [10.0, 40.0, 256.0] {
        for step in 0..=100 {
            let depth = half * step as f32 / 100.0;
            let reads = depth + lens_bend(depth, half, curve, half);
            assert!(reads <= half, "curve {curve} at {depth}: reads {reads}");
        }
    }
}

/// Rows of macOS's own glass at 2x (Liquid Glass at its clearest end, dark; 2026-12-17), each
/// matched with the row further in that it repeats (correlation 0.98 to 1.00): how far from the edge
/// a row is, and how far from it the row lies that it repeats. A band of 27 px and a curve of 13.5
/// px follow them.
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
        let reads = depth + lens_bend(depth, 27.0, 13.5, f32::INFINITY);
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
fn the_fringe_reads_within_the_lens() {
    // A pixel of the antialiased fringe lies outside the edge. It is bent as the edge is: more
    // would read past what the reach counts.
    let bounds = rect(40.0, 40.0, 40.0, 40.0);
    let mut scene = Scene::default();
    scene.push_glass(Glass {
        radii: [0.0; 4],
        blur_px: 0.0,
        sharp_px: 0.0,
        border_width: 0.0,
        lens: lens_of(8.0),
        tone: [0.0, 1.0, 0.0, 1.0],
        rim: NO_RIM,
        ..glass_at(bounds)
    });
    let mut glass = instances(&scene).glass[0];
    glass.backdrop = [0.0, 0.0, 64.0, 64.0];
    // Each column's red is its own number over 64, so the red read, encoded again, is the position
    // read.
    let mut level = Texels::zeroed(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            level.set(x, y, [x as f32 / 64.0, 0.0, 0.0, 1.0]);
        }
    }
    let [red, _, _, coverage] = glass_fs_main(
        &glass_vs_main(&glass),
        [39.6, 60.0],
        &LayerRungs::of_level(level.clone()),
    )
    .expect("inside the clip");
    assert!((coverage - 0.1).abs() < 1e-4, "{coverage} of the pixel");
    // A half-size texel's centre lies between the two pixels it covers.
    let read_px = (encoded(red / coverage) * 64.0 + 0.5) * 2.0;
    assert!((read_px - (39.6 + 16.0)).abs() < 0.01, "read at {read_px}");
}

#[test]
fn lens_bend_is_b_band_l_curve() {
    // B at the edge, B / 4 half way along the curve, nothing from the curve in.
    let (band, curve) = (27.0, 13.5);
    let at = |depth| lens_bend(depth, band, curve, f32::INFINITY);
    assert_eq!(at(0.0), band);
    assert_eq!(at(curve / 2.0), band / 4.0);
    assert_eq!(at(curve), 0.0);
    assert_eq!(at(2.0 * curve), 0.0);
}

#[test]
fn lens_never_reads_past_the_middle() {
    // A 24 dp capsule at 2x under Clear's lens (B 0.46 and L 0.32 of the shorter side): every read
    // lies on its own half, so the two edges' mirrored copies never meet in a seam.
    let half = [100.0, 24.0];
    let (band, curve) = (0.46 * 48.0, 0.32 * 48.0);
    for x in 0..200 {
        for y in 0..48 {
            let p = [x as f32 + 0.5 - half[0], y as f32 + 0.5 - half[1]];
            let d = rounded_rect_distance(p, half, 24.0);
            if d > 0.0 {
                continue;
            }
            let normal = rounded_rect_normal(p, half, 24.0);
            let bend = lens_bend(-d, band, curve, 24.0);
            let read = [p[0] - normal[0] * bend, p[1] - normal[1] * bend];
            assert!(
                read[1] * p[1] >= 0.0 && read[0] * p[0] >= -1e-3,
                "({x}, {y}) reads {read:?}"
            );
        }
    }
}

/// `linear` sRGB-encoded, as the tests' own copy.
fn encoded(linear: f32) -> f32 {
    if linear <= 0.0031308 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// `encoded` back in linear light.
fn decoded(encoded: f32) -> f32 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// A 96 by 48 px glass with square corners, no lens and no border, over a level of one colour.
fn model_glass(tone: [f32; 4], rim: GlassRim) -> (crate::instances::GlassInstance, Texels) {
    let mut scene = Scene::default();
    scene.push_glass(Glass {
        radii: [0.0; 4],
        blur_px: 0.0,
        sharp_px: 0.0,
        border_width: 0.0,
        lens: lens_of(0.0),
        tone,
        rim,
        ..glass_at(rect(0.0, 0.0, 96.0, 48.0))
    });
    let mut glass = instances(&scene).glass[0];
    glass.backdrop = [0.0, 0.0, 48.0, 24.0];
    let mut level = Texels::zeroed(48, 24);
    for y in 0..24 {
        for x in 0..48 {
            level.set(x, y, [0.2, 0.4, 0.6, 1.0]);
        }
    }
    (glass, level)
}

const NO_RIM: GlassRim = GlassRim {
    line: [0.0; 2],
    glow: [0.0; 2],
    line_px: 0.0,
    glow_px: 0.0,
    side_power: 0.0,
    floor: 0.0,
};

/// The tone curve on the encoded `[0.2, 0.4, 0.6]`, with q0 times `factor`: encoded values.
fn toned(tone: [f32; 4], factor: f32) -> [f32; 3] {
    let c = [0.2f32, 0.4, 0.6];
    let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let [q0, q1, q2, s] = tone;
    c.map(|c| q0 * factor + q1 * y + q2 * y * y + s * (c - y))
}

#[test]
fn tone_curve_reads_the_luma_in_srgb() {
    let tone = [0.08, 0.7, 0.3, 1.4];
    let (mut glass, level) = model_glass(tone, NO_RIM);
    for factor in [1.0, 0.5] {
        glass.color_factor = factor;
        let [r, g, b, a] = glass_fs_main(
            &glass_vs_main(&glass),
            [48.5, 24.5],
            &LayerRungs::of_level(level.clone()),
        )
        .expect("inside");
        let want = toned(tone, factor).map(|c| decoded(c.clamp(0.0, 1.0)));
        for (got, want) in [r, g, b].into_iter().zip(want) {
            assert!(
                (got - want).abs() < 1e-5,
                "darken {factor}: {got} not {want}"
            );
        }
        assert_eq!(a, 1.0);
    }
    // The identity curve gives the backdrop back, in the linear light the pass blends in.
    let (glass, level) = model_glass([0.0, 1.0, 0.0, 1.0], NO_RIM);
    let out = glass_fs_main(
        &glass_vs_main(&glass),
        [48.5, 24.5],
        &LayerRungs::of_level(level.clone()),
    )
    .expect("inside");
    for (got, want) in out.into_iter().zip([0.2, 0.4, 0.6].map(decoded)) {
        assert!((got - want).abs() < 1e-5, "{got} not {want}");
    }
}

#[test]
fn rim_is_brightest_top_and_bottom() {
    let tone = [0.0, 1.0, 0.0, 1.0];
    let rim = GlassRim {
        line: [40.0, 20.0],
        glow: [10.0, 30.0],
        line_px: 1.5,
        glow_px: 12.0,
        side_power: 2.0,
        floor: 0.25,
    };
    let (mut glass, level) = model_glass(tone, rim);
    // The pixel at (x, y) is `depth` px in on a side whose normal's vertical part is `side`.
    let expect = |depth: f32, side: f32, factor: f32| {
        let out = toned(tone, factor);
        let dark = 1.0 - (out[0] + out[1] + out[2]) / 3.0;
        let side = 0.25 + 0.75 * side.powf(2.0);
        let add = side
            * ((40.0 + 20.0 * dark) * (-depth / 1.5).exp()
                + (10.0 + 30.0 * dark) * (-depth / 12.0).exp())
            / 255.0
            * factor;
        out.map(|c| decoded((c + add).clamp(0.0, 1.0)))
    };
    for factor in [1.0, 0.5] {
        glass.color_factor = factor;
        let v = glass_vs_main(&glass);
        for (at, depth, side) in [
            ([48.5, 0.5], 0.5, 1.0),
            ([48.5, 47.5], 0.5, 1.0),
            ([48.5, 4.5], 4.5, 1.0),
            ([0.5, 24.5], 0.5, 0.0),
            ([92.5, 24.5], 3.5, 0.0),
        ] {
            let got = glass_fs_main(&v, at, &LayerRungs::of_level(level.clone())).expect("inside");
            let want = expect(depth, side, factor);
            for c in 0..3 {
                assert!(
                    (got[c] - want[c]).abs() < 1e-5,
                    "{at:?} darken {factor}: {got:?} not {want:?}"
                );
            }
        }
    }
    // The sides are darker than the top by the floor.
    let v = glass_vs_main(&glass);
    let top = glass_fs_main(&v, [48.5, 0.5], &LayerRungs::of_level(level.clone())).expect("inside");
    let side =
        glass_fs_main(&v, [0.5, 24.5], &LayerRungs::of_level(level.clone())).expect("inside");
    assert!(top[1] > side[1], "{top:?} against {side:?}");
}

#[test]
fn sampler_weighs_in_steps_of_1_256() {
    // Black then white: the read is the weight of the second texel, 0.3 rounded to 77 / 256.
    let mut level = Texels::zeroed(2, 1);
    level.set(1, 0, [1.0; 4]);
    assert_eq!(level.sampled(0.8, 0.5)[0], 77.0 / 256.0);
    assert_eq!(level.sampled(1.0, 0.5)[0], 0.5);
}
