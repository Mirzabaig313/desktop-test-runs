//! The shadow's vertex replica: the quad it draws, against the scene's extent and the cost
//! model, and its source snapshot.

use super::*;
use crate::scene::shadow_extent;
use crate::test_support::{normalise, wgsl_function};
use crate::testing::reference::shaders::{shadow_flat_outputs, shadow_fs_main, shadow_vs_main};

fn shadow(bounds: Rect, blur: f32) -> Shadow {
    Shadow {
        bounds,
        radius: 2.0,
        blur,
        color: WHITE,
    }
}

/// Runs the Rust replica of `vs_main`, not the WGSL: this test pins the clamp of a negative
/// blur in the replica, the scene's extent and the cost model; the WGSL's own clamp is pinned
/// by `the_shadow_vertex_replica_matches_the_shader_source`.
#[test]
fn the_shader_the_scene_and_the_cost_model_agree_on_a_shadows_quad() {
    let bounds = rect(10.0, 20.0, 30.0, 40.0);
    // Blur 2 reaches 6 px past each edge; a negative blur reaches nowhere past the bounds:
    // it draws a hard edge there, as blur 0 does, and its quad is the bounds.
    for (blur, drawn) in [
        (2.0, rect(4.0, 14.0, 42.0, 52.0)),
        (0.0, bounds),
        (-2.0, bounds),
    ] {
        let mut s = Scene::default();
        s.push_shadow(shadow(bounds, blur));
        let instance = s.shadow_instances().next().expect("kept");
        let quad = shadow_vs_main(&instance);
        assert_eq!(quad, drawn, "the shader's quad, blur {blur}");
        assert_eq!(
            shadow_extent(&shadow(bounds, blur)),
            drawn,
            "the scene's, blur {blur}"
        );
        let cost = s.cost(Size { w: 100, h: 100 });
        assert_eq!(
            cost.shadow.area_px,
            f64::from(drawn.w * drawn.h),
            "the cost model's, blur {blur}"
        );
    }
}

const SHADOW_WGSL: &str = include_str!("../../../../shaders/shadow.wgsl");

/// `vs_main` of shadow.wgsl as the replica copies it (the quad's corners).
const SHADOW_VS_MAIN: &str = "@vertex
    fn vs_main(@builtin(vertex_index) vertex_index: u32, shadow: ShadowInput) -> ShadowVarying {
        let corner = unit_corner(vertex_index);
        let spread = 3.0 * max(shadow.blur, 0.0);
        let origin = shadow.bounds.xy - vec2<f32>(spread);
        let size = shadow.bounds.zw + vec2<f32>(2.0 * spread);
        let pixel = origin + corner * size;
        var out: ShadowVarying;
        out.position = to_clip(pixel);
        out.half_size = shadow.bounds.zw * 0.5;
        out.local = pixel - (shadow.bounds.xy + out.half_size);
        out.color = shadow.color;
        out.radius = min(shadow.radius, min(out.half_size.x, out.half_size.y));
        out.sigma = max(shadow.blur, MIN_SIGMA);
        out.clip = shadow.clip;
        return out;
    }";

#[test]
fn the_shadow_vertex_replica_matches_the_shader_source() {
    assert_eq!(
        wgsl_function(SHADOW_WGSL, "vs_main"),
        normalise(SHADOW_VS_MAIN),
        "the shader changed: update the shadow replica in src/testing/reference/shaders.rs and this \
         snapshot (fn vs_main in shaders/shadow.wgsl)"
    );
}

/// The shader functions the fragment replica copies, as they were when it was last brought in
/// line with them (`outside_clip` is checked with the quad's, `vs_main` above).
const SHADOW_FRAGMENT_REPLICATED_WGSL: [(&str, &str); 8] = [
    (
        "gaussian",
        "fn gaussian(x: f32, sigma: f32) -> f32 {
            return exp(-(x * x) / (2.0 * sigma * sigma)) / (sqrt(2.0 * PI) * sigma);
        }",
    ),
    (
        "erf2",
        "fn erf2(v: vec2<f32>) -> vec2<f32> {
            let s = sign(v);
            let a = abs(v);
            var x = 1.0 + (0.278393 + (0.230389 + 0.000972 * a + 0.078108 * a * a) * a) * a;
            x = x * x;
            return s - s / (x * x);
        }",
    ),
    (
        "shadow_x",
        "fn shadow_x(x: f32, y: f32, sigma: f32, radius: f32, half_size: vec2<f32>) -> f32 {
            let delta = min(half_size.y - radius - abs(y), 0.0);
            let curved = half_size.x - radius + sqrt(max(0.0, radius * radius - delta * delta));
            let integral = 0.5 + 0.5 * erf2((x + vec2<f32>(-curved, curved)) * (sqrt(0.5) / sigma));
            return integral.y - integral.x;
        }",
    ),
    (
        "blurred_rect",
        "fn blurred_rect(p: vec2<f32>, sigma: f32, half_size: vec2<f32>) -> f32 {
            let scale = sqrt(0.5) / sigma;
            let across = erf2((p.x + vec2<f32>(-half_size.x, half_size.x)) * scale);
            let down = erf2((p.y + vec2<f32>(-half_size.y, half_size.y)) * scale);
            return 0.25 * (across.y - across.x) * (down.y - down.x);
        }",
    ),
    (
        "on_straight_edge",
        "fn on_straight_edge(p: vec2<f32>, sigma: f32, radius: f32, half_size: vec2<f32>) -> bool {
            let reach = half_size - vec2<f32>(radius + 3.0 * sigma);
            return radius >= 0.0 && (abs(p.x) <= reach.x || abs(p.y) <= reach.y);
        }",
    ),
    (
        "four_samples",
        "fn four_samples(p: vec2<f32>, sigma: f32, radius: f32, half_size: vec2<f32>) -> f32 {
            let low = p.y - half_size.y;
            let high = p.y + half_size.y;
            let start = clamp(-3.0 * sigma, low, high);
            let end = clamp(3.0 * sigma, low, high);
            let step = (end - start) / 4.0;
            var y = start + step * 0.5;
            var alpha = 0.0;
            for (var i = 0; i < 4; i++) {
                alpha += shadow_x(p.x, p.y - y, sigma, radius, half_size) * gaussian(y, sigma) * step;
                y += step;
            }
            return alpha;
        }",
    ),
    (
        "shadow_alpha",
        "fn shadow_alpha(p: vec2<f32>, sigma: f32, radius: f32, half_size: vec2<f32>) -> f32 {
            if on_straight_edge(p, sigma, radius, half_size) {
                return blurred_rect(p, sigma, half_size);
            }
            return four_samples(p, sigma, radius, half_size);
        }",
    ),
    (
        "fs_main",
        "@fragment
        fn fs_main(in: ShadowVarying) -> @location(0) vec4<f32> {
            if outside_clip(in.position.xy, in.clip) {
                discard;
            }
            let p = in.local;
            return in.color * shadow_alpha(p, in.sigma, in.radius, in.half_size);
        }",
    ),
];

#[test]
fn the_shadow_replica_matches_the_shader_source() {
    for (name, snapshot) in SHADOW_FRAGMENT_REPLICATED_WGSL {
        assert_eq!(
            wgsl_function(SHADOW_WGSL, name),
            normalise(snapshot),
            "the shader changed: update the shadow replica in src/testing/reference/shaders.rs and \
             this snapshot (fn {name} in shaders/shadow.wgsl)"
        );
    }
    // The two constants the replica copies.
    for constant in [
        "const PI: f32 = 3.141592653589793;",
        "const MIN_SIGMA: f32 = 0.001;",
    ] {
        assert!(
            SHADOW_WGSL.contains(constant),
            "shadow.wgsl lost `{constant}`"
        );
    }
}

/// `erf2` of shadow.wgsl in f64 with `sign`'s WGSL meaning (0 at 0): the form the replica is
/// checked against.
pub(super) fn erf_f64(v: f64) -> f64 {
    let s = if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    };
    let a = v.abs();
    let mut x = 1.0 + (0.278393 + (0.230389 + 0.000972 * a + 0.078108 * a * a) * a) * a;
    x *= x;
    s - s / (x * x)
}

/// The blurred coverage `fs_main` gives the pixel centre `p`, relative to the shadow's centre,
/// in f64: four samples down the column, exact blur along the row.
fn shadow_alpha_f64(p: [f64; 2], half: [f64; 2], radius: f64, sigma: f64) -> f64 {
    let gaussian = |x: f64| {
        (-(x * x) / (2.0 * sigma * sigma)).exp() / ((2.0 * std::f64::consts::PI).sqrt() * sigma)
    };
    let row = |y: f64| {
        let delta = (half[1] - radius - y.abs()).min(0.0);
        let curved = half[0] - radius + (radius * radius - delta * delta).max(0.0).sqrt();
        let k = 0.5f64.sqrt() / sigma;
        let integral = |edge: f64| 0.5 + 0.5 * erf_f64((p[0] + edge) * k);
        integral(curved) - integral(-curved)
    };
    let (low, high) = (p[1] - half[1], p[1] + half[1]);
    // WGSL's `clamp` is `min(max(e, low), high)` when `low <= high`; `f64::clamp` panics
    // otherwise, so the form is written out.
    let start = (-3.0 * sigma).max(low).min(high);
    let end = (3.0 * sigma).max(low).min(high);
    let step = (end - start) / 4.0;
    (0..4)
        .map(|i| {
            let y = start + step * (f64::from(i) + 0.5);
            row(p[1] - y) * gaussian(y) * step
        })
        .sum()
}

/// The shadow `bounds` with `radius` and `blur`, as the scene hands it to the shader.
pub(super) fn shadow_instance(
    bounds: Rect,
    radius: f32,
    blur: f32,
) -> crate::instances::ShadowInstance {
    let mut s = Scene::default();
    s.push_shadow(Shadow {
        bounds,
        radius,
        blur,
        color: WHITE,
    });
    s.shadow_instances().next().expect("kept")
}

/// The alpha the replica writes at the pixel centre `position`.
fn replica_alpha(shadow: &crate::instances::ShadowInstance, position: [f32; 2]) -> f32 {
    let varying = shadow_flat_outputs(shadow);
    shadow_fs_main(&varying, position).expect("inside the clip")[3]
}

#[test]
fn a_shadow_pixel_matches_the_formula_in_f64() {
    // Bounds (10, 10, 20, 12): centre (20, 16), half size (10, 6), radius 4, sigma 3.
    let shadow = shadow_instance(rect(10.0, 10.0, 20.0, 12.0), 4.0, 3.0);
    let points = [
        [20.5, 16.5],
        [29.5, 15.5],
        [31.5, 16.5],
        [34.5, 12.5],
        [8.5, 9.5],
        [12.5, 5.5],
        [20.5, 24.5],
        [28.5, 25.5],
        [37.5, 16.5],
    ];
    for [x, y] in points {
        let want = shadow_alpha_f64(
            [f64::from(x) - 20.0, f64::from(y) - 16.0],
            [10.0, 6.0],
            4.0,
            3.0,
        );
        let got = f64::from(replica_alpha(&shadow, [x, y]));
        assert!(
            (got - want).abs() < 1e-5,
            "({x}, {y}): {got} against {want}"
        );
    }
}

#[test]
fn a_shadow_is_symmetric_about_its_centre() {
    // Centre (16, 16) on a 32 px surface: pixel x mirrors to 31 - x, and y to 31 - y.
    let image = draw(Size { w: 32, h: 32 }, BLACK, |s| {
        s.push_shadow(shadow(rect(4.0, 4.0, 24.0, 24.0), 3.0));
    });
    let mut checked = 0;
    for y in 0..32 {
        for x in 0..32 {
            let here = image.pixel(x, y);
            for there in [image.pixel(31 - x, y), image.pixel(x, 31 - y)] {
                // Equal up to the rounding of the four-sample sum, which depends on the order
                // the samples are added in.
                for c in 0..4 {
                    assert!(here[c].abs_diff(there[c]) <= 1, "({x}, {y}) channel {c}");
                }
            }
            checked += u32::from(here[0] > 0);
        }
    }
    assert!(checked > 400, "the shadow reached {checked} pixels");
    // The unrounded value is symmetric to float precision.
    let instance = shadow_instance(rect(4.0, 4.0, 24.0, 24.0), 2.0, 3.0);
    for (a, b) in [([5.5, 9.5], [26.5, 9.5]), ([5.5, 9.5], [5.5, 22.5])] {
        let (left, right) = (replica_alpha(&instance, a), replica_alpha(&instance, b));
        assert!(
            (left - right).abs() < 1e-6,
            "{a:?} and {b:?}: {left}, {right}"
        );
    }
}

#[test]
fn a_shadow_is_invisible_at_three_sigma() {
    // Past the drawn quad's edge, 3 sigma out from a long straight edge, the alpha is under
    // half a level of the 8-bit alpha channel, so the quad's cut loses nothing visible.
    let sigma = 4.0;
    let shadow = shadow_instance(rect(0.0, 0.0, 200.0, 200.0), 0.0, sigma);
    let (right_edge, middle) = (200.0, 100.5);
    let at_edge = replica_alpha(&shadow, [right_edge, middle]);
    assert!(
        (at_edge - 0.5).abs() < 0.01,
        "half covered at the edge: {at_edge}"
    );
    let at_three_sigma = replica_alpha(&shadow, [right_edge + 3.0 * sigma, middle]);
    assert!(at_three_sigma > 0.0, "the tail is not cut off before it");
    assert!(
        at_three_sigma * 255.0 < 0.5,
        "{at_three_sigma} is a level or more"
    );
}

#[test]
fn a_zero_blur_shadow_is_a_hard_rectangle() {
    // `MIN_SIGMA` keeps the maths finite: inside, the four samples cover the whole Gaussian
    // (alpha 0.998); the quad is the bounds, so nothing is drawn outside them.
    let image = draw(Size { w: 8, h: 8 }, BLACK, |s| {
        s.push_shadow(Shadow {
            radius: 0.0,
            ..shadow(rect(2.0, 2.0, 4.0, 4.0), 0.0)
        });
    });
    let inside = image.pixel(3, 3);
    assert!(inside[0] >= 253 && inside[3] >= 253, "{inside:?}");
    for y in 0..8 {
        for x in 0..8 {
            let in_bounds = (2..6).contains(&x) && (2..6).contains(&y);
            let want = if in_bounds { inside } else { [0, 0, 0, 255] };
            assert_eq!(image.pixel(x, y), want, "({x}, {y})");
        }
    }
}

#[test]
fn a_shadow_is_cut_by_its_clip() {
    // The clip also cuts the blur that spreads past the bounds: the bounds are (6, 6, 4, 4),
    // the blur reaches 6 px past them, and the clip keeps the columns 4 and 5 only.
    let image = draw(Size { w: 16, h: 16 }, BLACK, |s| {
        s.push_clip(rect(4.0, 0.0, 2.0, 16.0));
        s.push_shadow(shadow(rect(6.0, 6.0, 4.0, 4.0), 2.0));
    });
    for y in 0..16 {
        for x in 0..16 {
            let kept = (4..6).contains(&x);
            let drawn = image.pixel(x, y) != [0, 0, 0, 255];
            assert!(!drawn || kept, "({x}, {y}) is outside the clip");
        }
    }
    assert!(
        image.pixel(5, 8)[0] > 0,
        "inside the clip the blur is drawn"
    );
}

#[test]
fn a_negative_height_shadow_matches_the_f64_form() {
    // The scene keeps a shadow of negative height when its blur makes the drawn quad positive
    // (`rect(4, 4, 8, -2)` with blur 3 reaches 9 px each way). Its half height is -1, so the
    // column's `low` lies above its `high`: the replica must not panic there (`f32::clamp`
    // does), and takes `min(max(e, low), high)`.
    let bounds = rect(4.0, 4.0, 8.0, -2.0);
    let shadow = shadow_instance(bounds, 2.0, 3.0);
    let [cx, cy] = [8.0_f64, 3.0];
    // `vs_main` limits the radius to the smaller half side, here the negative -1.
    let radius = f64::from(shadow.radius).min(4.0_f64.min(-1.0));
    assert_eq!(radius, -1.0);
    for [x, y] in [
        [8.5, 3.5],
        [2.5, 2.5],
        [12.5, 9.5],
        [0.5, 8.5],
        [8.5, -3.5],
        [14.5, 3.5],
    ] {
        let want = shadow_alpha_f64(
            [f64::from(x) - cx, f64::from(y) - cy],
            [4.0, -1.0],
            radius,
            3.0,
        );
        let got = f64::from(replica_alpha(&shadow, [x, y]));
        assert!(want.is_finite(), "({x}, {y}): the f64 form gives {want}");
        assert!(
            (got - want).abs() < 1e-5,
            "({x}, {y}): {got} against {want}"
        );
        // With `low > high`, `min(max(e, low), high)` is `high` for both ends: the column has
        // no height, so the shadow draws nothing. A GPU may return the median instead.
        assert_eq!(got, 0.0, "({x}, {y})");
    }
}

#[test]
fn the_shadow_replica_keeps_its_exact_f32_result() {
    // The bits of the replica's alpha at a few points of one shadow. They pin the order of
    // the f32 operations, so a change shows here before it moves a golden hash; they hold for
    // the platform's `exp` and `sqrt` that the hashes also bind to (aarch64-apple-darwin).
    let shadow = shadow_instance(rect(10.0, 10.0, 20.0, 12.0), 4.0, 3.0);
    let points = [
        [20.5, 16.5],
        [29.5, 15.5],
        [34.5, 12.5],
        [12.5, 5.5],
        [28.5, 25.5],
    ];
    let bits: Vec<u32> = points
        .iter()
        .map(|p| replica_alpha(&shadow, *p).to_bits())
        .collect();
    assert_eq!(
        bits,
        [1064657809, 1057183012, 1026310384, 1026228114, 1032029819]
    );
}
