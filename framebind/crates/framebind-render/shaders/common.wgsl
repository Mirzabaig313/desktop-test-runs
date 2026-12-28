// Prepended by build.rs to every shader but the blur ones. WGSL has no includes.

// Push constants, 48 bytes, one layout for every pipeline. Sizes are in physical pixels.
// `atlas_size` is the size of the texture the pipeline samples: an atlas, a picture's slot, or a
// glass surface's backdrop target.
// `sequence_base` is the paint-order number of a glyph batch, which has none per instance. For
// glass, the slot is added to it. Of the shaders, only `glyph_depth` and `glass_depth` read it.
// `surface_origin` is where a backdrop target's corner lies on the surface. Only the backdrop
// variants read it (backdrop.rs). The reserved words are unused.
struct PushConstants {
    viewport: vec2<f32>,
    atlas_size: vec2<f32>,
    sequence_base: u32,
    reserved_0: u32,
    reserved_1: u32,
    reserved_2: u32,
    surface_origin: vec2<f32>,
    reserved_3: f32,
    reserved_4: u32,
}

// naga 30 spells WGSL push constants `var<immediate>`. The SPIR-V backend puts them in the
// PushConstant storage class.
var<immediate> pc: PushConstants;

// Corner of the unit square for triangle-strip vertex 0..3: (0, 0), (1, 0), (0, 1), (1, 1).
fn unit_corner(vertex_index: u32) -> vec2<f32> {
    return vec2<f32>(f32(vertex_index & 1u), f32((vertex_index >> 1u) & 1u));
}

// Pixel position (origin top-left, y down) to Vulkan clip space, which is y-down too. build.rs
// turns off naga's y flip to match.
fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(pixel / pc.viewport * 2.0 - 1.0, 0.0, 1.0);
}

// The surface position, in physical pixels, of a fragment at `position` (@builtin(position)). The
// shaders with a backdrop variant, and glass, read the position only through this. In the main pass
// it returns `position` bit for bit. The backdrop variants replace it, and `to_clip`, because their
// target holds only a part of the surface (backdrop.rs).
fn surface_px(position: vec2<f32>) -> vec2<f32> {
    return position;
}

// True when a fragment lies outside an instance's clip rectangle (x, y, w, h in pixels). `position`
// is the pixel centre on the surface, so a clip edge on a whole pixel keeps or drops whole pixels.
// Hard, axis-aligned edges only: rounded clips are not supported.
fn outside_clip(position: vec2<f32>, clip: vec4<f32>) -> bool {
    return any(position < clip.xy) || any(position >= clip.xy + clip.zw);
}
