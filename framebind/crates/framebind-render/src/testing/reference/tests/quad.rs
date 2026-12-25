//! The quad replica: its edges, corners and border, and its source snapshot.

use super::*;
use crate::test_support::{COMMON_WGSL, normalise, wgsl_function};

#[test]
fn a_quad_with_a_fractional_edge_blends_its_partial_coverage() {
    // Left edge at x = 0.25: pixel 0's centre lies 0.25 px inside it, so `d = -0.25` and the
    // coverage `clamp(0.5 - d, 0, 1)` is 0.75. White over black: enc(0.75).
    let image = draw(Size { w: 6, h: 4 }, BLACK, |s| {
        s.push_quad(quad(rect(0.25, 0.0, 4.0, 4.0), WHITE));
    });
    // Pixel 4's centre (4.5) is past the right edge (4.25): not rasterised.
    assert_eq!(row(&image, 1, 0), [enc(0.75), 255, 255, 255, 0, 0]);
    assert_eq!(image.pixel(0, 1)[3], 255);
    // A wide quad with its top edge at y = 0.25: row 0 is covered 0.75 by the vertical
    // distance alone; row 2's centre (2.5) is past the bottom edge (2.25).
    let image = draw(Size { w: 10, h: 3 }, BLACK, |s| {
        s.push_quad(quad(rect(0.0, 0.25, 10.0, 2.0), WHITE));
    });
    let column: Vec<u8> = (0..3).map(|y| image.pixel(5, y)[0]).collect();
    assert_eq!(column, [enc(0.75), 255, 0]);
}

/// The coverage of the pixel `(x, y)` near the top-left corner of a quad at the origin with
/// radius 8: the distance from the corner circle's centre (8, 8), less the radius.
fn corner_coverage(x: u32, y: u32) -> f64 {
    let (cx, cy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
    let d = (8.0 - cx).hypot(8.0 - cy) - 8.0;
    (0.5 - d).clamp(0.0, 1.0)
}

#[test]
fn a_rounded_corner_matches_the_distance_formula_at_three_pixels() {
    let image = draw(Size { w: 20, h: 20 }, BLACK, |s| {
        s.push_quad(Quad {
            radii: [8.0; 4],
            ..quad(rect(0.0, 0.0, 20.0, 20.0), WHITE)
        });
    });
    for (x, y) in [(2, 2), (1, 3), (0, 6)] {
        let coverage = corner_coverage(x, y);
        assert!(
            coverage > 0.0 && coverage < 1.0,
            "({x}, {y}) is on the ramp"
        );
        assert_eq!(image.pixel(x, y)[0], enc(coverage), "({x}, {y})");
    }
    // Outside the circle, and well inside it.
    assert_eq!(image.pixel(0, 0)[0], 0);
    assert_eq!(image.pixel(4, 4)[0], 255);
}

/// The coverage at the centre of pixel `(x, y)` against a corner circle of radius `r` centred
/// at `centre`, or `None` where the pixel is not in that corner's square.
fn corner_ramp(x: u32, y: u32, centre: [f64; 2], r: f64, toward: [f64; 2]) -> Option<f64> {
    let p = [f64::from(x) + 0.5, f64::from(y) + 0.5];
    // Inside the corner's square: beyond the circle's centre, toward the corner.
    let in_corner = (0..2).all(|i| (p[i] - centre[i]) * toward[i] > 0.0);
    in_corner.then(|| {
        let d = (p[0] - centre[0]).hypot(p[1] - centre[1]) - r;
        (0.5 - d).clamp(0.0, 1.0)
    })
}

#[test]
fn each_corner_takes_its_own_radius() {
    // Radii top-left, top-right, bottom-right, bottom-left: 2, 5, 8, 11 on a 30 px square.
    let radii = [2.0, 5.0, 8.0, 11.0];
    let image = draw(Size { w: 30, h: 30 }, BLACK, |s| {
        s.push_quad(Quad {
            radii,
            ..quad(rect(0.0, 0.0, 30.0, 30.0), WHITE)
        });
    });
    // The corner's pixel along the diagonal at step k, and the direction toward the corner.
    type Corner = (fn(u32) -> (u32, u32), [f64; 2]);
    let corners: [Corner; 4] = [
        (|k| (k, k), [-1.0, -1.0]),
        (|k| (29 - k, k), [1.0, -1.0]),
        (|k| (29 - k, 29 - k), [1.0, 1.0]),
        (|k| (k, 29 - k), [-1.0, 1.0]),
    ];
    for (i, (at, toward)) in corners.into_iter().enumerate() {
        let r = f64::from(radii[i]);
        let centre = [15.0 + toward[0] * (15.0 - r), 15.0 + toward[1] * (15.0 - r)];
        // The first pixel along the diagonal whose coverage is on the ramp.
        let (x, y, coverage) = (0..15)
            .map(at)
            .find_map(|(x, y)| {
                let c = corner_ramp(x, y, centre, r, toward)?;
                (c > 0.0 && c < 1.0).then_some((x, y, c))
            })
            .unwrap_or_else(|| panic!("corner {i} has a ramp pixel on its diagonal"));
        assert_eq!(
            image.pixel(x, y)[0],
            enc(coverage),
            "corner {i} at ({x}, {y})"
        );
    }
}

#[test]
fn a_radius_past_half_the_shorter_side_is_limited_to_it() {
    // A 10 × 4 quad asking for radius 8 gets 2: pixel (0, 0) lies 2.12 px from the corner
    // circle's centre (2, 2), so `d = 0.12` and its coverage is 0.38.
    let image = draw(Size { w: 10, h: 4 }, BLACK, |s| {
        s.push_quad(Quad {
            radii: [8.0; 4],
            ..quad(rect(0.0, 0.0, 10.0, 4.0), WHITE)
        });
    });
    let d = 1.5f64.hypot(1.5) - 2.0;
    assert_eq!(image.pixel(0, 0)[0], enc((0.5 - d).clamp(0.0, 1.0)));
    assert_eq!(image.pixel(5, 2)[0], 255);
}

#[test]
fn a_border_band_blends_border_over_fill() {
    // Red fill, blue border 1.5 px wide, on black. Along row 5 the distance to the edge is
    // `-(x + 0.5)`: pixel 0 (d = -0.5) is all border; pixel 1 (d = -1.5) is half border, half
    // fill, as the border's inner edge passes through its centre; pixel 5 is fill.
    let image = draw(Size { w: 10, h: 10 }, BLACK, |s| {
        s.push_quad(Quad {
            border_width: 1.5,
            border: Rgba(0, 0, 255, 255),
            ..quad(rect(0.0, 0.0, 10.0, 10.0), Rgba(255, 0, 0, 255))
        });
    });
    assert_eq!(image.pixel(0, 5), [0, 0, 255, 255]);
    assert_eq!(image.pixel(1, 5), [enc(0.5), 0, enc(0.5), 255]);
    assert_eq!(image.pixel(5, 5), [255, 0, 0, 255]);
}

const QUAD_WGSL: &str = include_str!("../../../../shaders/quad.wgsl");
const ROUNDED_RECT_WGSL: &str = include_str!("../../../../shaders/rounded_rect.wgsl");

/// The shader functions the quad replica copies, as they were when it was last brought in
/// line with them.
const QUAD_REPLICATED_WGSL: [(&str, &str, &str); 5] = [
    (
        "common.wgsl",
        "outside_clip",
        "fn outside_clip(position: vec2<f32>, clip: vec4<f32>) -> bool {
            return any(position < clip.xy) || any(position >= clip.xy + clip.zw);
        }",
    ),
    (
        "quad.wgsl",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, quad: QuadInput) -> QuadVarying {
            let corner = unit_corner(vertex_index);
            let size = quad.bounds.zw;
            var out: QuadVarying;
            out.position = to_clip(quad.bounds.xy + corner * size);
            out.local = (corner - 0.5) * size;
            out.half_size = size * 0.5;
            out.radii = quad.radii;
            out.fill = quad.fill;
            out.border = quad.border;
            out.border_width = quad.border_width;
            out.clip = quad.clip;
            return out;
        }",
    ),
    (
        "rounded_rect.wgsl",
        "corner_radius",
        "fn corner_radius(p: vec2<f32>, radii: vec4<f32>) -> f32 {
            if p.y < 0.0 {
                return select(radii.y, radii.x, p.x < 0.0);
            }
            return select(radii.z, radii.w, p.x < 0.0);
        }",
    ),
    (
        "rounded_rect.wgsl",
        "rounded_rect_distance",
        "fn rounded_rect_distance(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
            let r = min(radius, min(half_size.x, half_size.y));
            let q = abs(p) - half_size + vec2<f32>(r);
            return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
        }",
    ),
    (
        "quad.wgsl",
        "fs_main",
        "@fragment
        fn fs_main(in: QuadVarying) -> @location(0) vec4<f32> {
            if outside_clip(in.position.xy, in.clip) {
                discard;
            }
            let d = rounded_rect_distance(in.local, in.half_size, corner_radius(in.local, in.radii));
            let outer = clamp(0.5 - d, 0.0, 1.0);
            let inner = clamp(0.5 - (d + in.border_width), 0.0, 1.0);
            return in.fill * inner + in.border * (outer - inner);
        }",
    ),
];

#[test]
fn the_quad_replica_matches_the_shader_source() {
    for (file, name, snapshot) in QUAD_REPLICATED_WGSL {
        let source = match file {
            "common.wgsl" => COMMON_WGSL,
            "rounded_rect.wgsl" => ROUNDED_RECT_WGSL,
            _ => QUAD_WGSL,
        };
        assert_eq!(
            wgsl_function(source, name),
            normalise(snapshot),
            "the shader changed: update the quad replica in src/testing/reference/shaders.rs and this \
             snapshot (fn {name} in shaders/{file})"
        );
    }
}
