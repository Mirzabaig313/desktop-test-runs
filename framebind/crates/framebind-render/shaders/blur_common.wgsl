// Prepended by build.rs to blur_shrink.wgsl, blur_down.wgsl and blur_up.wgsl, which do not take
// common.wgsl. Each pass draws one triangle over its target and reads its source level with
// bilinear taps. The taps and weights are the blur ladder's (src/glass/levels.rs, DOWN_TAPS and
// UP_TAPS): whole source texels from the output pixel's centre, so every bilinear weight is a
// multiple of 1/4.

// The pass's parameters, 32 bytes.
struct BlurParams {
    // The source level's size in texels. A tap's position is divided by it for normalised
    // coordinates.
    source_size: vec2<f32>,
    // A target position times two, plus this, is the page position in pixels. Only blur_shrink.wgsl
    // reads it.
    page_origin: vec2<f32>,
    // Where the taps stay in the source, in texels: left, top, right, bottom. A tap is clamped half
    // a texel inside, so the filter reads only texels of the region.
    region: vec4<f32>,
}

var<immediate> params: BlurParams;

// Sampled with the linear, clamp-to-edge sampler. Bindings 0 and 2 are the ones the Metal slot
// table maps (shaders/slots.rs).
@group(0) @binding(0) var source_level: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

struct BlurOut {
    @builtin(position) position: vec4<f32>,
}

// One triangle that covers the whole target. The fragment stage reads only its own position, which
// is the same in Vulkan and Metal, so clip y needs no flip.
@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> BlurOut {
    let corner = vec2<f32>(f32((vertex_index << 1u) & 2u), f32(vertex_index & 2u));
    return BlurOut(vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0));
}

// The bilinear read at `at`, in source texels, clamped half a texel inside the region.
fn tap(at: vec2<f32>) -> vec4<f32> {
    let clamped = clamp(at, params.region.xy + 0.5, params.region.zw - 0.5);
    return textureSampleLevel(source_level, linear_sampler, clamped / params.source_size, 0.0);
}
