// The Direct3D 11 shaders' reads of a texture, with no sampler: the HLSL composition (`hlsl.rs`)
// appends this file to the shaders that sample and puts these functions in place of their
// explicit-level sampler reads. naga writes every WGSL sampler as a read from Direct3D 12's sampler
// heap, which Shader Model 4 does not have, while `textureLoad` needs no sampler.
// Each follows the sampler the Vulkan and Metal backends bind, clamped to the edge, as the CPU
// reference models it (`texel_at` and `sample_atlas` in `src/testing/reference/shaders.rs`): the
// texel `floor(uv * size)` for the nearest one, and for the linear one the blend of the four
// texels around `uv * size - 0.5` with weights in f32. A texture whose format decodes sRGB
// decodes on a load as on a sample.

// The texel of `t` the nearest-texel sampler reads at the normalised coordinates `uv`.
fn fetch_nearest(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(t));
    let texel = min(max(floor(uv * size), vec2<f32>(0.0)), size - 1.0);
    return textureLoad(t, vec2<i32>(texel), 0);
}

// Texel `base + offset` of `t`, held to the texture: the edge clamp of the linear sampler.
fn fetch_clamped(t: texture_2d<f32>, base: vec2<f32>, offset: vec2<f32>, last: vec2<f32>) -> vec4<f32> {
    let texel = min(max(base + offset, vec2<f32>(0.0)), last);
    return textureLoad(t, vec2<i32>(texel), 0);
}

// The bilinear blend of `t` the linear sampler reads at the normalised coordinates `uv`.
fn fetch_linear(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(t));
    let last = size - 1.0;
    let at = uv * size - 0.5;
    let base = floor(at);
    let weight = at - base;
    let a = fetch_clamped(t, base, vec2<f32>(0.0, 0.0), last);
    let b = fetch_clamped(t, base, vec2<f32>(1.0, 0.0), last);
    let c = fetch_clamped(t, base, vec2<f32>(0.0, 1.0), last);
    let d = fetch_clamped(t, base, vec2<f32>(1.0, 1.0), last);
    let top = a * (1.0 - weight.x) + b * weight.x;
    let bottom = c * (1.0 - weight.x) + d * weight.x;
    return top * (1.0 - weight.y) + bottom * weight.y;
}
