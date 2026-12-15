//! The line replica: the capsule's quad and coverage, and its source snapshot.

use super::*;
use crate::color::Rgba;
use crate::instances::LineInstance;
use crate::scene::Line;
use crate::test_support::{COMMON_WGSL, LINE_WGSL, normalise, wgsl_function};
use crate::testing;
use crate::testing::reference::shaders::{line_coverage, line_quad_bounds, line_vertex};

fn line_instance(from: [f32; 2], to: [f32; 2], width: f32) -> LineInstance {
    let mut s = Scene::default();
    s.push_line(Line {
        from,
        to,
        width,
        color: Rgba(255, 255, 255, 255),
    });
    testing::instances(&s).lines[0]
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn line_coverage_is_a_capsule_with_a_one_pixel_edge() {
    // Horizontal, 4 px wide, from (10, 10) to (30, 10).
    let l = line_instance([10.0, 10.0], [30.0, 10.0], 4.0);
    let cases = [
        // On the segment, and well inside the stroke.
        ([20.0, 10.0], 1.0),
        ([20.0, 11.5], 1.0),
        // On the stroke's edge: half covered, as quad.wgsl's edges are.
        ([20.0, 12.0], 0.5),
        ([20.0, 8.0], 0.5),
        ([20.0, 11.75], 0.75),
        // Half a pixel out: nothing.
        ([20.0, 12.5], 0.0),
        ([20.0, 40.0], 0.0),
        // Round caps: the edge is 2 px from each endpoint in every direction.
        ([8.0, 10.0], 0.5),
        ([32.0, 10.0], 0.5),
        ([7.5, 10.0], 0.0),
        ([10.0 - 2f32.sqrt(), 10.0 - 2f32.sqrt()], 0.5),
        ([30.0 + 1.0, 10.0 + 1.0], 1.0),
    ];
    for (p, want) in cases {
        let got = line_coverage(&l, p);
        assert!(close(got, want), "at {p:?}: {got}, want {want}");
    }

    // Diagonal: the distance is measured across the slanted stroke.
    let l = line_instance([0.0, 0.0], [10.0, 10.0], 2.0);
    let n = std::f32::consts::FRAC_1_SQRT_2;
    assert!(close(line_coverage(&l, [5.0, 5.0]), 1.0));
    assert!(close(line_coverage(&l, [5.0 + n, 5.0 - n]), 0.5));
    assert!(close(
        line_coverage(&l, [5.0 + 1.5 * n, 5.0 - 1.5 * n]),
        0.0
    ));

    // Zero length: a dot of diameter `width`.
    let dot = line_instance([5.0, 5.0], [5.0, 5.0], 3.0);
    assert!(close(line_coverage(&dot, [5.0, 5.0]), 1.0));
    assert!(close(line_coverage(&dot, [6.5, 5.0]), 0.5));
    assert!(close(line_coverage(&dot, [5.0, 3.5]), 0.5));
    assert!(close(line_coverage(&dot, [5.0, 7.0]), 0.0));

    // A hairline thinner than a pixel is drawn 1 px wide with its colour scaled by its
    // width (see `thin_lines_keep_their_total_coverage_wherever_they_sit`).
    let hair = line_instance([0.0, 0.0], [10.0, 0.0], 0.5);
    assert_eq!(hair.half_width, 0.5);
    assert!(close(line_coverage(&hair, [5.0, 0.0]), 1.0));
    assert!(close(hair.color[3], 0.5));
}

/// The colour alpha `fs_main` writes at `p`: coverage times the instance's alpha.
fn line_alpha(l: &LineInstance, p: [f32; 2]) -> f32 {
    line_coverage(l, p) * l.color[3]
}

#[test]
fn thin_lines_keep_their_total_coverage_wherever_they_sit() {
    // A horizontal line crossing one column of pixels: the alpha summed down the column
    // is what the eye sees. A thin line must not brighten and dim as it moves between a
    // pixel centre and a pixel boundary.
    let column_total =
        |l: &LineInstance| -> f32 { (0..40).map(|y| line_alpha(l, [20.5, y as f32 + 0.5])).sum() };
    for width in [0.1_f32, 0.25, 0.5, 0.75, 1.0, 1.5, 3.0] {
        let totals: Vec<f32> = [10.5_f32, 10.0, 10.25, 10.125]
            .into_iter()
            .map(|y| column_total(&line_instance([0.0, y], [40.0, y], width)))
            .collect();
        for t in &totals {
            assert!(
                (t - totals[0]).abs() < 1e-3,
                "width {width}: totals {totals:?} differ by position"
            );
        }
        // And the total is the line's width: its area per pixel of length.
        assert!(
            (totals[0] - width).abs() < 1e-3,
            "width {width}: total {}",
            totals[0]
        );
    }
    // The two cases the shimmer showed in: a 0.25 px line on a pixel centre and on a
    // pixel boundary.
    let centre = column_total(&line_instance([0.0, 10.5], [40.0, 10.5], 0.25));
    let boundary = column_total(&line_instance([0.0, 10.0], [40.0, 10.0], 0.25));
    assert!((centre - boundary).abs() < 1e-3, "{centre} vs {boundary}");
}

/// The shader functions the CPU replica in `src/testing/reference/shaders.rs` copies, as they were
/// when it was last brought in line with them.
const REPLICATED_WGSL: [(&str, &str, &str); 6] = [
        (
            "common.wgsl",
            "unit_corner",
            "fn unit_corner(vertex_index: u32) -> vec2<f32> {
                return vec2<f32>(f32(vertex_index & 1u), f32((vertex_index >> 1u) & 1u));
            }",
        ),
        (
            "common.wgsl",
            "to_clip",
            "fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
                return vec4<f32>(pixel / pc.viewport * 2.0 - 1.0, 0.0, 1.0);
            }",
        ),
        (
            "common.wgsl",
            "outside_clip",
            "fn outside_clip(position: vec2<f32>, clip: vec4<f32>) -> bool {
                return any(position < clip.xy) || any(position >= clip.xy + clip.zw);
            }",
        ),
        (
            "line.wgsl",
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
                out.clip = line.clip;
                out.half_width = line.half_width;
                return out;
            }",
        ),
        (
            "line.wgsl",
            "segment_distance",
            "fn segment_distance(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
                let pa = p - a;
                let ba = b - a;
                let len2 = dot(ba, ba);
                var t = 0.0;
                if len2 > 0.0 {
                    t = clamp(dot(pa, ba) / len2, 0.0, 1.0);
                }
                return length(pa - ba * t);
            }",
        ),
        (
            "line.wgsl",
            "fs_main",
            "@fragment
            fn fs_main(in: LineVarying) -> @location(0) vec4<f32> {
                if outside_clip(in.position.xy, in.clip) {
                    discard;
                }
                let d = segment_distance(in.position.xy, in.points.xy, in.points.zw) - in.half_width;
                let coverage = clamp(0.5 - d, 0.0, 1.0);
                return in.color * coverage;
            }",
        ),
    ];

#[test]
fn the_cpu_replica_matches_the_shader_source() {
    for (file, name, snapshot) in REPLICATED_WGSL {
        let source = if file == "common.wgsl" {
            COMMON_WGSL
        } else {
            LINE_WGSL
        };
        assert_eq!(
            wgsl_function(source, name),
            normalise(snapshot),
            "the shader changed: update the CPU replica in src/testing/reference/shaders.rs and this snapshot \
             (fn {name} in shaders/{file})"
        );
    }
}

/// True when `p` is inside (or on) the quad drawn from the strip's four vertices. The
/// strip's vertex order around the quad is 0, 1, 3, 2.
fn inside_strip_quad(l: &LineInstance, p: [f32; 2]) -> bool {
    let v = [0, 1, 3, 2].map(|i| line_vertex(l, i));
    let side =
        |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let s: Vec<f32> = (0..4).map(|i| side(v[i], v[(i + 1) % 4])).collect();
    s.iter().all(|&x| x >= -1e-3) || s.iter().all(|&x| x <= 1e-3)
}

#[test]
fn the_line_quad_covers_the_capsule_and_its_feather() {
    let lines = [
        line_instance([10.0, 10.0], [30.0, 10.0], 4.0),
        line_instance([3.0, 40.0], [37.0, 7.0], 2.5),
        line_instance([30.0, 30.0], [12.0, 31.0], 0.5),
        line_instance([20.0, 20.0], [20.0, 20.0], 6.0),
        line_instance([20.0, 5.0], [20.0, 35.0], 9.0),
    ];
    for l in &lines {
        let mut covered = 0;
        // Pixel centres, and quarter steps between them, over the whole area.
        for yi in 0..200 {
            for xi in 0..200 {
                let p = [xi as f32 * 0.25, yi as f32 * 0.25];
                if line_coverage(l, p) > 0.0 {
                    covered += 1;
                    assert!(
                        inside_strip_quad(l, p),
                        "{l:?}: {p:?} has coverage but no fragment"
                    );
                }
            }
        }
        assert!(covered > 0);
    }
}

/// The coverage of the pixel centre `(x + 0.5, y + 0.5)` by the capsule from `a` to `b` of
/// half width `half`, in f64 and from the distance formula: what the replica is drawn against.
fn capsule_coverage(x: u32, y: u32, a: [f64; 2], b: [f64; 2], half: f64) -> f64 {
    let p = [f64::from(x) + 0.5, f64::from(y) + 0.5];
    let (pa, ba) = ([p[0] - a[0], p[1] - a[1]], [b[0] - a[0], b[1] - a[1]]);
    let t = ((pa[0] * ba[0] + pa[1] * ba[1]) / (ba[0] * ba[0] + ba[1] * ba[1])).clamp(0.0, 1.0);
    let d = (pa[0] - ba[0] * t).hypot(pa[1] - ba[1] * t) - half;
    (0.5 - d).clamp(0.0, 1.0)
}

#[test]
fn a_line_blends_its_coverage_over_the_image() {
    // A diagonal 1.5 px line over black: each pixel is white at the capsule's coverage, as a
    // premultiplied write blended in linear light. The rounding of the f32 maths against the
    // f64 formula may move a byte by one level.
    let (a, b) = ([0.5, 0.5], [9.5, 6.5]);
    let image = draw(Size { w: 10, h: 8 }, BLACK, |s| {
        s.push_line(Line {
            from: a,
            to: b,
            width: 1.5,
            color: WHITE,
        });
    });
    let (mut partial, mut full) = (0, 0);
    for y in 0..8 {
        for x in 0..10 {
            let coverage = capsule_coverage(x, y, a.map(f64::from), b.map(f64::from), 0.75);
            let got = image.pixel(x, y);
            assert!(
                got[0].abs_diff(enc(coverage)) <= 1,
                "({x}, {y}): {got:?} against {coverage}"
            );
            assert_eq!(got[0], got[1], "grey stays grey");
            assert_eq!(got[3], 255, "over an opaque surface");
            partial += u32::from(coverage > 0.05 && coverage < 0.95);
            full += u32::from(coverage >= 0.95);
        }
    }
    assert!(
        partial > 10 && full > 5,
        "{partial} partial and {full} full pixels"
    );
}

#[test]
fn a_line_is_cut_by_its_clip() {
    let image = draw(Size { w: 8, h: 3 }, BLACK, |s| {
        s.push_clip(rect(2.0, 0.0, 3.0, 3.0));
        s.push_line(Line {
            from: [0.0, 1.5],
            to: [8.0, 1.5],
            width: 3.0,
            color: WHITE,
        });
    });
    // The 3 px line covers all three rows. The clip keeps the centres 2.5, 3.5 and 4.5.
    for y in 0..3 {
        assert_eq!(row(&image, y, 0), [0, 0, 255, 255, 255, 0, 0, 0], "row {y}");
    }
}

/// True when the pixel centre `p` lies at least `margin` outside the line's rotated quad.
fn outside_strip_quad(l: &LineInstance, p: [f32; 2], margin: f32) -> bool {
    let v = [0, 1, 3, 2].map(|i| line_vertex(l, i));
    (0..4).any(|i| {
        let (a, b) = (v[i], v[(i + 1) % 4]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        // The quad's corners run the same way round, so its inside is the side where the
        // cross product has the sign of `area`.
        let cross = dx * (p[1] - a[1]) - dy * (p[0] - a[0]);
        let toward = dx * (v[(i + 2) % 4][1] - a[1]) - dy * (v[(i + 2) % 4][0] - a[0]);
        cross * toward.signum() < -margin * dx.hypot(dy)
    })
}

#[test]
fn a_line_leaves_pixels_outside_its_quad_unchanged() {
    // The reference writes a line only at the pixel centres inside its quad (so does a
    // rasteriser; `a_line_hides_only_pixels_inside_its_quad` holds that). A pixel of the
    // quad's bounding box outside the quad has coverage 0, and a write there would change no
    // byte, whatever the destination holds: translucent, and different from pixel to pixel.
    // This test holds that equivalence: the image outside the quad is the backdrop's.
    let surface = Size { w: 16, h: 12 };
    let backdrop = |s: &mut Scene| {
        s.push_quad(quad(rect(0.0, 0.0, 8.0, 12.0), Rgba(200, 40, 40, 128)));
        s.push_quad(quad(rect(6.0, 2.0, 10.0, 8.0), Rgba(40, 200, 60, 70)));
    };
    let clear = Rgba(30, 60, 120, 90);
    let without = draw(surface, clear, backdrop);
    let with = draw(surface, clear, |s| {
        backdrop(s);
        s.push_line(Line {
            from: [1.5, 1.5],
            to: [14.5, 8.5],
            width: 2.0,
            color: WHITE,
        });
    });
    let mut line = Scene::default();
    line.push_line(Line {
        from: [1.5, 1.5],
        to: [14.5, 8.5],
        width: 2.0,
        color: WHITE,
    });
    let instance = testing::instances(&line).lines[0];
    let (columns, rows) = covered_pixels(line_quad_bounds(&instance), surface);
    let (mut outside, mut inside_changed) = (0, 0);
    for y in rows {
        for x in columns.clone() {
            let centre = [x as f32 + 0.5, y as f32 + 0.5];
            if outside_strip_quad(&instance, centre, 1e-3) {
                outside += 1;
                assert_eq!(with.pixel(x, y), without.pixel(x, y), "({x}, {y})");
            } else {
                inside_changed += usize::from(with.pixel(x, y) != without.pixel(x, y));
            }
        }
    }
    assert!(
        outside > 20,
        "only {outside} box pixels lie outside the quad"
    );
    assert!(
        inside_changed > 10,
        "the line changed {inside_changed} pixels"
    );
}

#[test]
fn a_steep_line_is_drawn_along_its_whole_length() {
    // Taller than wide: the quad's rows reach further than its columns.
    let image = draw(Size { w: 8, h: 12 }, BLACK, |s| {
        s.push_line(Line {
            from: [2.5, 0.5],
            to: [4.5, 11.5],
            width: 2.0,
            color: WHITE,
        });
    });
    for y in [1, 5, 10] {
        // The segment's x at the row's centre, to within the half pixel full coverage allows.
        let x = (2.5 + 2.0 * y as f32 / 11.0) as u32;
        assert_eq!(image.pixel(x, y)[0], 255, "({x}, {y})");
    }
}
