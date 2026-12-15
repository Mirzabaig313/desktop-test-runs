// Rounded rectangle with optional border. Output is premultiplied.
// The clamped variant of `quad_position.wgsl` (stage 1): the same maths and the same flat
// outputs, but the vertex stage clamps each corner to the clip snapped to whole pixels, so the
// fragment stage needs no clip test and has no `discard`. It exists beside `quad_position.wgsl`
// so the device can compare the two; the helper functions are copies of `quad_position.wgsl`'s,
// and a test fails when they differ. `snap_clip` comes from `clamp.wgsl`, which
// build.rs prepends to the clamped shaders only.
// The CPU replica in `src/testing/reference/shaders.rs` copies fs_main (as `quad_shade`) and
// `snap_clip`; a snapshot test in `src/testing/reference/tests/clamp.rs` fails when these change.

// Per-instance attributes; same order and sizes as `QuadInstance` (the
// trailing `_pad` is not read).
struct QuadInput {
    @location(0) bounds: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) fill: vec4<f32>,
    @location(3) border: vec4<f32>,
    @location(4) clip: vec4<f32>,
    @location(5) border_width: f32,
}

// No clip: the vertex stage has applied it.
struct QuadVarying {
    @builtin(position) position: vec4<f32>,
    // The rect centre in framebuffer pixels; the fragment stage subtracts it from its position.
    @location(0) @interpolate(flat) centre: vec2<f32>,
    @location(1) @interpolate(flat) half_size: vec2<f32>,
    @location(2) @interpolate(flat) radii: vec4<f32>,
    @location(3) @interpolate(flat) fill: vec4<f32>,
    @location(4) @interpolate(flat) border: vec4<f32>,
    @location(5) @interpolate(flat) border_width: f32,
}

@vertex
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
}

// Radii are top-left, top-right, bottom-right, bottom-left; y points down.
fn corner_radius(p: vec2<f32>, radii: vec4<f32>) -> f32 {
    if p.y < 0.0 {
        return select(radii.y, radii.x, p.x < 0.0);
    }
    return select(radii.z, radii.w, p.x < 0.0);
}

// Signed distance to a rounded rect centred on the origin; negative inside.
fn rounded_rect_distance(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - half_size + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_main(in: QuadVarying) -> @location(0) vec4<f32> {
    let local = in.position.xy - in.centre;
    let d = rounded_rect_distance(local, in.half_size, corner_radius(local, in.radii));
    // Analytic 1-pixel antialiasing: distances are in physical pixels.
    let outer = clamp(0.5 - d, 0.0, 1.0);
    // The border is the band between d and d + border_width; inside it is fill.
    let inner = clamp(0.5 - (d + in.border_width), 0.0, 1.0);
    // Coverage-weighted, so a zero-width border adds no fringe at the edge.
    return in.fill * inner + in.border * (outer - inner);
}
