// Straight segment with round caps (a capsule). Output is premultiplied.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main,
// segment_distance and fs_main; a snapshot test in `src/testing/reference/tests/` fails when these change,
// and another checks FEATHER_PAD against the Rust constant. Lines thinner than
// a pixel arrive already widened to 1 px and faded (`Scene::line_instances`).

// Per-instance attributes; same order and sizes as `LineInstance` (the
// trailing `_pad` is not read).
struct LineInput {
    // Endpoints in pixels: from = xy, to = zw.
    @location(0) points: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) clip: vec4<f32>,
    @location(3) half_width: f32,
}

struct LineVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) points: vec4<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) clip: vec4<f32>,
    @location(3) @interpolate(flat) half_width: f32,
}

// How far the quad reaches past the half-width, in pixels: coverage ends
// half a pixel past the stroke's edge. `LINE_FEATHER_PAD` in scene.rs.
const FEATHER_PAD: f32 = 1.0;

// The quad is the segment's own rectangle, grown by the pad on every side
// and turned along the segment, so a diagonal line shades no more pixels
// than it needs to. A zero-length line has no direction; any will do.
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
    out.clip = line.clip;
    out.half_width = line.half_width;
    return out;
}

// Distance from `p` to the segment from `a` to `b`.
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
    // The fragment's pixel centre, in the same pixels as the endpoints.
    let position = surface_px(in.position.xy);
    if outside_clip(position, in.clip) {
        discard;
    }
    let d = segment_distance(position, in.points.xy, in.points.zw) - in.half_width;
    // Analytic 1-pixel antialiasing, as quad.wgsl's edges.
    let coverage = clamp(0.5 - d, 0.0, 1.0);
    return in.color * coverage;
}
