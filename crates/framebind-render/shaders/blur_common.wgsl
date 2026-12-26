// Shared by the glass pass's blur shaders: build.rs prepends this file
// textually to blur_shrink.wgsl, blur_down.wgsl and blur_up.wgsl, and to nothing
// else (they do not take common.wgsl). Each pass draws one triangle over its target and
// reads its source level through bilinear taps; the taps and their weights
// are the blur ladder's (src/glass/levels.rs, DOWN_TAPS and UP_TAPS), whole
// source texels from the output pixel's centre, so every bilinear weight is a
// multiple of 1/4.

// The pass's parameters, 32 bytes.
struct BlurParams {
    // The source level's size in texels: a tap's position is divided by it
    // for the sampler's normalised coordinates.
    source_size: vec2<f32>,
    // Where the page's corner lies from twice the target's, in page pixels; only
    // blur_shrink.wgsl reads it.
    page_origin: vec2<f32>,
    // The region of the source the taps stay in, in texels: left, top, right,
    // bottom. A tap is clamped half a texel inside it, so the filter reads only
    // the region's texels, as a clamp-to-edge sampler reads a whole texture.
    region: vec4<f32>,
}

var<immediate> params: BlurParams;

// The source level, sampled with the linear, clamp-to-edge sampler. Bindings
// 0 and 2 are the ones the Metal slot table maps (shaders/slots.rs).
@group(0) @binding(0) var source_level: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

struct BlurOut {
    @builtin(position) position: vec4<f32>,
}

// One triangle that covers the whole target: (-1, -1), (3, -1), (-1, 3) in
// clip space. The fragment stage reads only its own position, the same in
// Vulkan and Metal, so the two APIs' clip y need no flip here.
@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> BlurOut {
    let corner = vec2<f32>(f32((vertex_index << 1u) & 2u), f32(vertex_index & 2u));
    return BlurOut(vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0));
}

// The bilinear read at `at`, in source texels, clamped half a texel inside
// the region.
fn tap(at: vec2<f32>) -> vec4<f32> {
    let clamped = clamp(at, params.region.xy + 0.5, params.region.zw - 0.5);
    return textureSampleLevel(source_level, linear_sampler, clamped / params.source_size, 0.0);
}
