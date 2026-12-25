// Form U's decode: build.rs prepends this file before picture_shade.wgsl to the form U picture
// shaders only (compose.rs, `picture_source`). Their slot texture is `R8G8B8A8_UNORM` and holds
// premultiplied sRGB-encoded bytes, which the sampler filters as they are, so a transparent texel
// does not darken its neighbour; the fragment then divides by the alpha, decodes and multiplies
// again. Form S's `_SRGB` texture decodes before the filter, and its shaders have no such file.
// The CPU replica copies `srgb_decode` (as `color::srgb_to_linear`, the formula the decode table
// of `blend.rs` is made with) and `picture_decode` (as `unpremultiplied_decode` in
// `src/testing/reference/shaders.rs`); the snapshot test in `src/shaders/pictures/tests.rs`
// fails when they change.

// One sRGB-encoded channel to linear.
fn srgb_decode(c: f32) -> f32 {
    if c <= 0.04045 {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

// A filtered sample `s` of premultiplied encoded channels as premultiplied linear: the straight
// encoded colour (held to 1 at most, so a channel above its alpha reads as full), decoded and
// multiplied by the alpha again. Alpha 0 is transparent black.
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
