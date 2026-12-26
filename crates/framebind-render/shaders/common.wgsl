// Shared by every shader: build.rs (and the layout test) prepend this file
// textually to shadow.wgsl, quad.wgsl, line.wgsl, glyph.wgsl, color_glyph.wgsl
// and the picture shaders (picture.wgsl and its variants, composed in
// compose.rs). For a picture shader `atlas_size` is its slot texture's width
// and height in texels, and it reads no other word but `viewport`.

// Push constant block, 48 bytes, the same layout for every pipeline.
// Both sizes are in physical pixels; `atlas_size` is the side of the atlas
// the pipeline samples (grey or color), and for the glass surface the size of
// its backdrop target. `sequence_base` is the paint-order number of a glyph
// batch, which has no per-instance number, or what a glass surface's slot adds
// to for its own; of this file's shaders only those two's depth variants read it. `surface_origin` is where a backdrop target's corner
// lies on the surface: only the backdrop variants read it (backdrop.rs). The
// other words are reserved.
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

// The surface position, in physical pixels, of a fragment whose
// @builtin(position) is `position`: the shaders that compute from the position
// read it through this function only. In the main pass the target is the
// surface, so it is the position itself, bit for bit, and reads no push
// constant. The backdrop variants replace it, as they replace `to_clip`
// (backdrop.rs): their target holds a part of the surface.
fn surface_px(position: vec2<f32>) -> vec2<f32> {
    return position;
}

// True when a fragment lies outside an instance's clip rectangle (x, y, w, h
// in pixels). `position` is the fragment's position on the surface, the pixel
// centre in physical pixels (in the main pass its @builtin(position)), so a
// clip edge on a whole pixel keeps or drops whole pixels. Hard edges,
// axis-aligned only: rounded clips are not supported.
fn outside_clip(position: vec2<f32>, clip: vec4<f32>) -> bool {
    return any(position < clip.xy) || any(position >= clip.xy + clip.zw);
}
