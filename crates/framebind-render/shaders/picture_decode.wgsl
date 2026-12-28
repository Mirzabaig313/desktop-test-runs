// Form U's decode, put before picture_shade.wgsl (compose.rs, `picture_source`). The slot texture
// holds premultiplied sRGB-encoded bytes, which the sampler filters as they are, so a transparent
// texel does not darken its neighbour. The fragment then divides by alpha, decodes and multiplies
// again.
// The CPU replica copies `srgb_decode` (as `color::srgb_to_linear`, which builds the decode table
// of the reference blend) and `picture_decode` (as `unpremultiplied_decode` in
// `src/testing/reference/shaders.rs`). A snapshot test in `src/shaders/pictures/tests.rs` fails
// when they change.

// One sRGB-encoded channel to linear.
fn srgb_decode(c: f32) -> f32 {
    if c <= 0.04045 {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

// A filtered premultiplied encoded sample as premultiplied linear. A channel above its alpha is
// held to 1. Alpha 0 is transparent black.
fn picture_decode(s: vec4<f32>) -> vec4<f32> {
    if s.a <= 0.0 {
        return vec4<f32>(0.0);
    }
    let straight = min(s.rgb / s.a, vec3<f32>(1.0));
    return vec4<f32>(
        srgb_decode(straight.r) * s.a,
        srgb_decode(straight.g) * s.a,
        srgb_decode(straight.b) * s.a,
        s.a,
    );
}
