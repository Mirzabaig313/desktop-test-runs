// `line.wgsl` without the clip test, so the fragment stage has no `discard`. It draws only a line
// whose quad lies inside its clip snapped to whole pixels (`line_inside_clip` in src/lines/mod.rs).
// A line that crosses its clip keeps `line.wgsl`. The vertex stage cannot clamp it, since the quad
// is turned and an axis-aligned clamp cannot express the clip. `segment_distance` is a copy of
// `line.wgsl`'s that a test holds equal.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main (as `line_vertex`),
// segment_distance and fs_main (as `line_shade`). A snapshot test in
// `src/testing/reference/tests/clamp.rs` fails when they change, and another checks FEATHER_PAD
// against the Rust constant.

// As `line.wgsl`. The vertex stage does not read `clip`, but the pipeline feeds it.
struct LineInput {
    // Endpoints in pixels: from = xy, to = zw.
    @location(0) points: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) clip: vec4<f32>,
    @location(3) half_width: f32,
}

// No clip: the line is known to lie inside it.
struct LineVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) points: vec4<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) half_width: f32,
}

// `LINE_FEATHER_PAD` in src/scene/mod.rs, as in `line.wgsl`.
const FEATHER_PAD: f32 = 1.0;

@vertex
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
}

fn segment_distance(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let len2 = dot(ba, ba);
    var t = 0.0;
    if len2 > 0.0 {
        t = clamp(dot(pa, ba) / len2, 0.0, 1.0);
    }
    return length(pa - ba * t);
}

@fragment
fn fs_main(in: LineVarying) -> @location(0) vec4<f32> {
    let d = segment_distance(in.position.xy, in.points.xy, in.points.zw) - in.half_width;
    let coverage = clamp(0.5 - d, 0.0, 1.0);
    return in.color * coverage;
}
