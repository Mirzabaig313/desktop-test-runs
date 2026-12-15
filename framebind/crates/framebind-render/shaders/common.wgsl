// Shared by every shader: build.rs (and the layout test) prepend this file
// textually to shadow.wgsl, quad.wgsl, line.wgsl, glyph.wgsl and
// color_glyph.wgsl.

// Push constant block, 32 bytes, the same layout for all five pipelines.
// Both sizes are in physical pixels; `atlas_size` is the side of the atlas
// the pipeline samples (grey or color). `sequence_base` is the paint-order
// number of a glyph batch, which has no per-instance number; no shader reads
// it. The last three words are reserved.
struct PushConstants {
    viewport: vec2<f32>,
    atlas_size: vec2<f32>,
    sequence_base: u32,
    reserved_0: u32,
    reserved_1: u32,
    reserved_2: u32,
}

// naga 30 spells WGSL push constants `var<immediate>`; the SPIR-V backend
// emits them in the PushConstant storage class.
var<immediate> pc: PushConstants;

// Corner of the unit square for triangle-strip vertex 0..3:
// (0, 0), (1, 0), (0, 1), (1, 1).
fn unit_corner(vertex_index: u32) -> vec2<f32> {
    return vec2<f32>(f32(vertex_index & 1u), f32((vertex_index >> 1u) & 1u));
}

// Pixel position (origin top-left, y down) to Vulkan clip space. Vulkan clip
// space is y-down too, so no flip; build.rs turns off naga's y flip to match.
fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(pixel / pc.viewport * 2.0 - 1.0, 0.0, 1.0);
}

// True when a fragment lies outside an instance's clip rectangle (x, y, w, h
// in pixels). `position` is the fragment's @builtin(position), the pixel
// centre in framebuffer pixels, so a clip edge on a whole pixel keeps or
// drops whole pixels. Hard edges, axis-aligned only: rounded clips are not
// supported.
fn outside_clip(position: vec2<f32>, clip: vec4<f32>) -> bool {
    return any(position < clip.xy) || any(position >= clip.xy + clip.zw);
}
