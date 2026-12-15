// Gaussian-blurred rounded rectangle, after Evan Wallace's "Fast Rounded
// Rectangle Shadows" (https://madebyevan.com/shaders/fast-rounded-rectangle-shadows/):
// exact blur along x through erf, four samples along y in the corner zones, and along the straight
// edges the product of two exact blurs. `blur` is the Gaussian sigma in pixels. Output is
// premultiplied.
// The clamped variant of `shadow_position.wgsl` (stage 1): the same maths and the same flat
// outputs, but the vertex stage clamps each corner of the blurred quad to the clip snapped to
// whole pixels, so the fragment stage needs no clip test and has no `discard`. It exists beside
// `shadow_position.wgsl` so the device can compare the two; the helper functions are copies of
// `shadow_position.wgsl`'s, and a test fails when they differ. `snap_clip` comes from
// `clamp.wgsl`, which build.rs prepends to the clamped shaders only.
// The CPU replica in `src/testing/reference/shaders.rs` copies fs_main (as `shadow_shade`, with the helpers) and
// `snap_clip`; a snapshot test in `src/testing/reference/tests/clamp.rs` fails when these change.

// Per-instance attributes; same order and sizes as `ShadowInstance` (the
// trailing `_pad` is not read).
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
    // The unblurred rect's centre in framebuffer pixels; the fragment stage subtracts it from
    // its position.
    @location(0) @interpolate(flat) centre: vec2<f32>,
    @location(1) @interpolate(flat) half_size: vec2<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) radius: f32,
    @location(4) @interpolate(flat) sigma: f32,
}

const PI: f32 = 3.141592653589793;

// Keeps the maths finite for blur = 0, which then draws a hard-edged rect.
const MIN_SIGMA: f32 = 0.001;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, shadow: ShadowInput) -> ShadowVarying {
    let corner = unit_corner(vertex_index);
    // Past 3 sigma the Gaussian is below 0.3%, so the drawn quad stops there. A negative
    // blur draws a hard edge (`MIN_SIGMA`) and grows the quad by nothing, as `shadow_spread`
    // in scene.rs; the scene drops a NaN blur, so none reaches here.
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

// Abramowitz and Stegun approximation of erf, two values at once.
fn erf2(v: vec2<f32>) -> vec2<f32> {
    let s = sign(v);
    let a = abs(v);
    var x = 1.0 + (0.278393 + (0.230389 + 0.000972 * a + 0.078108 * a * a) * a) * a;
    x = x * x;
    return s - s / (x * x);
}

// Blurred coverage along x of the row at height y.
fn shadow_x(x: f32, y: f32, sigma: f32, radius: f32, half_size: vec2<f32>) -> f32 {
    let delta = min(half_size.y - radius - abs(y), 0.0);
    let curved = half_size.x - radius + sqrt(max(0.0, radius * radius - delta * delta));
    let integral = 0.5 + 0.5 * erf2((x + vec2<f32>(-curved, curved)) * (sqrt(0.5) / sigma));
    return integral.y - integral.x;
}

// Blurred coverage of the plain rectangle: the exact blur along each axis, multiplied.
fn blurred_rect(p: vec2<f32>, sigma: f32, half_size: vec2<f32>) -> f32 {
    let scale = sqrt(0.5) / sigma;
    let across = erf2((p.x + vec2<f32>(-half_size.x, half_size.x)) * scale);
    let down = erf2((p.y + vec2<f32>(-half_size.y, half_size.y)) * scale);
    return 0.25 * (across.y - across.x) * (down.y - down.x);
}

// Whether `p` is farther than `radius + 3 sigma` from the rounded corners along an edge, in
// either direction: there the blurred rounded rectangle equals the blurred plain one, up to
// the Gaussian's 0.3% beyond 3 sigma. A negative radius (a rectangle of negative size) takes no
// fast path.
fn on_straight_edge(p: vec2<f32>, sigma: f32, radius: f32, half_size: vec2<f32>) -> bool {
    let reach = half_size - vec2<f32>(radius + 3.0 * sigma);
    return radius >= 0.0 && (abs(p.x) <= reach.x || abs(p.y) <= reach.y);
}

// Blurred coverage at `p` of the rounded rectangle, with the Gaussian sampled down the column at
// four points.
fn four_samples(p: vec2<f32>, sigma: f32, radius: f32, half_size: vec2<f32>) -> f32 {
    // The Gaussian is only significant within 3 sigma, so sample only there.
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

// Blurred coverage at `p`: the closed form along a straight edge, which costs two `erf2` and no
// `exp` or `sqrt`, and the four samples in a corner zone. The branch adds no `discard`.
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
