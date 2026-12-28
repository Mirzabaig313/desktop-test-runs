// Text: coverage from the R8 glyph atlas times the premultiplied color.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main and fs_main. Snapshot tests
// in `src/testing/reference/tests/` fail when they change.

// WGSL has no combined image sampler, so the atlas and both samplers are separate bindings.
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
// For a glyph drawn scaled.
@group(0) @binding(2) var atlas_sampler_linear: sampler;

// Same order and sizes as `GlyphInstance`.
struct GlyphInput {
    @location(0) bounds: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) clip: vec4<f32>,
}

struct GlyphVarying {
    @builtin(position) position: vec4<f32>,
    // Normalized atlas coordinates.
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
    @location(2) @interpolate(flat) clip: vec4<f32>,
    // 1 when the glyph is drawn scaled, which samples linearly.
    @location(3) @interpolate(flat) scaled: u32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: GlyphInput) -> GlyphVarying {
    let corner = unit_corner(vertex_index);
    var out: GlyphVarying;
    out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
    out.uv = (glyph.uv.xy + corner * glyph.uv.zw) / pc.atlas_size;
    out.color = glyph.color;
    out.clip = glyph.clip;
    // Scaled means the quad's size differs from the source rectangle's (both in pixels). It is
    // derived here because the instance has no spare bit. A glyph drawn 1:1 keeps the nearest-texel
    // sampler.
    out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
    return out;
}

@fragment
fn fs_main(in: GlyphVarying) -> @location(0) vec4<f32> {
    // Explicit-LOD sampling needs no derivatives, so discarding first is safe.
    if outside_clip(in.position.xy, in.clip) {
        discard;
    }
    // One branch per sampler: WGSL cannot select between sampler handles.
    var coverage: f32;
    if in.scaled != 0u {
        coverage = textureSampleLevel(atlas, atlas_sampler_linear, in.uv, 0.0).r;
    } else {
        coverage = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0).r;
    }
    return in.color * coverage;
}
