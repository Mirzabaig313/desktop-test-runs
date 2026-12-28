// `shadow_position.wgsl`, but the vertex stage clamps each corner of the blurred quad to the clip
// snapped to whole pixels (`snap_clip`, clamp.wgsl), so the fragment stage needs no clip test and
// has no `discard`. The helper functions are copies of `shadow_position.wgsl`'s, documented in
// `shadow.wgsl`, and a test fails when they differ.
// The CPU replica in `src/testing/reference/shaders.rs` copies fs_main (as `shadow_shade`, with the
// helpers) and `snap_clip`. A snapshot test in `src/testing/reference/tests/clamp.rs` fails when
// they change.

// As in `shadow.wgsl`.
struct ShadowInput {
    @location(0) bounds: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) clip: vec4<f32>,
    @location(3) radius: f32,
    @location(4) blur: f32,
}

// No clip: the vertex stage has applied it.
struct ShadowVarying {
    @builtin(position) position: vec4<f32>,
    // The unblurred rect's centre, in framebuffer pixels.
    @location(0) @interpolate(flat) centre: vec2<f32>,
    @location(1) @interpolate(flat) half_size: vec2<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) radius: f32,
    @location(4) @interpolate(flat) sigma: f32,
}

const PI: f32 = 3.141592653589793;

const MIN_SIGMA: f32 = 0.001;

@vertex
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
}

fn gaussian(x: f32, sigma: f32) -> f32 {
    return exp(-(x * x) / (2.0 * sigma * sigma)) / (sqrt(2.0 * PI) * sigma);
}

fn erf2(v: vec2<f32>) -> vec2<f32> {
    let s = sign(v);
    let a = abs(v);
    var x = 1.0 + (0.278393 + (0.230389 + 0.000972 * a + 0.078108 * a * a) * a) * a;
    x = x * x;
    return s - s / (x * x);
}

fn shadow_x(x: f32, y: f32, sigma: f32, radius: f32, half_size: vec2<f32>) -> f32 {
    let delta = min(half_size.y - radius - abs(y), 0.0);
    let curved = half_size.x - radius + sqrt(max(0.0, radius * radius - delta * delta));
    let integral = 0.5 + 0.5 * erf2((x + vec2<f32>(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}

fn blurred_rect(p: vec2<f32>, sigma: f32, half_size: vec2<f32>) -> f32 {
    let scale = sqrt(0.5) / sigma;
    let across = erf2((p.x + vec2<f32>(-half_size.x, half_size.x)) * scale);
    let down = erf2((p.y + vec2<f32>(-half_size.y, half_size.y)) * scale);
    return 0.25 * (across.y - across.x) * (down.y - down.x);
}

fn on_straight_edge(p: vec2<f32>, sigma: f32, radius: f32, half_size: vec2<f32>) -> bool {
    let reach = half_size - vec2<f32>(radius + 3.0 * sigma);
    return radius >= 0.0 && (abs(p.x) <= reach.x || abs(p.y) <= reach.y);
}

fn four_samples(p: vec2<f32>, sigma: f32, radius: f32, half_size: vec2<f32>) -> f32 {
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
}

fn shadow_alpha(p: vec2<f32>, sigma: f32, radius: f32, half_size: vec2<f32>) -> f32 {
    if on_straight_edge(p, sigma, radius, half_size) {
        return blurred_rect(p, sigma, half_size);
    }
    return four_samples(p, sigma, radius, half_size);
}

@fragment
fn fs_main(in: ShadowVarying) -> @location(0) vec4<f32> {
    let p = in.position.xy - in.centre;
    return in.color * shadow_alpha(p, in.sigma, in.radius, in.half_size);
}
