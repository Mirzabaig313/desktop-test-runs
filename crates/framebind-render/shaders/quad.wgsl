// Rounded rectangle with optional border. Output is premultiplied.
// build.rs prepends `rounded_rect.wgsl` (corner_radius, rounded_rect_distance) after common.wgsl.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main, fs_main and those two; a
// snapshot test in `src/testing/reference/tests/` fails when these change.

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

struct QuadVarying {
    @builtin(position) position: vec4<f32>,
    // Pixel position relative to the rect centre.
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) half_size: vec2<f32>,
    @location(2) @interpolate(flat) radii: vec4<f32>,
    @location(3) @interpolate(flat) fill: vec4<f32>,
    @location(4) @interpolate(flat) border: vec4<f32>,
    @location(5) @interpolate(flat) border_width: f32,
    @location(6) @interpolate(flat) clip: vec4<f32>,
}

@vertex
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
}

@fragment
fn fs_main(in: QuadVarying) -> @location(0) vec4<f32> {
    if outside_clip(in.position.xy, in.clip) {
        discard;
    }
    let d = rounded_rect_distance(in.local, in.half_size, corner_radius(in.local, in.radii));
    // Analytic 1-pixel antialiasing: distances are in physical pixels.
    let outer = clamp(0.5 - d, 0.0, 1.0);
    // The border is the band between d and d + border_width; inside it is fill.
    let inner = clamp(0.5 - (d + in.border_width), 0.0, 1.0);
    // Coverage-weighted, so a zero-width border adds no fringe at the edge.
    return in.fill * inner + in.border * (outer - inner);
}
