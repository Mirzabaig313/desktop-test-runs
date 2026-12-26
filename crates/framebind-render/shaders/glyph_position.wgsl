// Text: coverage from the R8 glyph atlas times the premultiplied color.
// The position variant of `glyph.wgsl` (stage 0b): the atlas coordinates are computed in the
// fragment stage from `@builtin(position)`, the glyph's flat bounds and its flat source
// rectangle, where `glyph.wgsl` interpolates them from the vertices. The vertex stage divides
// the source rectangle by the atlas side (a push constant the fragment stage cannot read), so
// the fragment stage's `uv` is equal to `glyph.wgsl`'s in exact arithmetic; the division is exact
// in f32 when the atlas side is a power of two, which the default sides are. It is built beside
// `glyph.wgsl` so the device can compare the two.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main and fs_main; a snapshot test in
// `src/testing/reference/tests/position.rs` fails when these change.

// WGSL has no combined image sampler, so the atlas and each of the two samplers are bindings.
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
// The linear sampler of a glyph drawn scaled (see `scaled` below).
@group(0) @binding(2) var atlas_sampler_linear: sampler;

// Per-instance attributes; same order and sizes as `GlyphInstance`.
struct GlyphInput {
    @location(0) bounds: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) clip: vec4<f32>,
}

struct GlyphVarying {
    @builtin(position) position: vec4<f32>,
    // The glyph's rectangle in framebuffer pixels (x, y, w, h).
    @location(0) @interpolate(flat) bounds: vec4<f32>,
    // The source rectangle in normalized atlas coordinates (x, y, w, h).
    @location(1) @interpolate(flat) uv_rect: vec4<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) clip: vec4<f32>,
    // 1 when the glyph is drawn scaled: the fragment stage samples it linearly.
    @location(4) @interpolate(flat) scaled: u32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: GlyphInput) -> GlyphVarying {
    let corner = unit_corner(vertex_index);
    var out: GlyphVarying;
    out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
    out.bounds = glyph.bounds;
    out.uv_rect = glyph.uv / vec4<f32>(pc.atlas_size, pc.atlas_size);
    out.color = glyph.color;
    out.clip = glyph.clip;
    // A glyph is drawn scaled when its quad's size differs from its source rectangle's (both in
    // pixels), which is derived from the raw instance: the instance has no spare bit, and a
    // glyph drawn 1:1 has equal sizes and keeps the nearest-texel sampler.
    out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
    return out;
}

@fragment
fn fs_main(in: GlyphVarying) -> @location(0) vec4<f32> {
    let position = surface_px(in.position.xy);
    // Explicit-LOD sampling needs no derivatives, so discarding first is safe.
    if outside_clip(position, in.clip) {
        discard;
    }
    let uv = in.uv_rect.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw;
    // One branch per sampler: WGSL cannot select between sampler handles.
    var coverage: f32;
    if in.scaled != 0u {
        coverage = textureSampleLevel(atlas, atlas_sampler_linear, uv, 0.0).r;
    } else {
        coverage = textureSampleLevel(atlas, atlas_sampler, uv, 0.0).r;
    }
    return in.color * coverage;
}
