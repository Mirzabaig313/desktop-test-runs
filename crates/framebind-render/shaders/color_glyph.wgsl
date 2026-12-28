// Color glyphs (emoji) from the color atlas, premultiplied here and scaled by the instance's
// opacity. The darken factor scales red, green and blue but not alpha. The text color does not tint
// them.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main and fs_main. Snapshot tests
// in `src/testing/reference/tests/` fail when they change.

// R8G8B8A8_SRGB, so sampling decodes to linear. Texels are straight, not premultiplied. The
// nearest-texel sampler blends no neighbours, so premultiplying after it is exact. The linear
// sampler of a scaled glyph blends straight texels, so an edge where one of the four is transparent
// is a little darker than a premultiplied blend would be.
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
// For a glyph drawn scaled.
@group(0) @binding(2) var atlas_sampler_linear: sampler;

// Same order and sizes as `ColorGlyphInstance`.
struct ColorGlyphInput {
    @location(0) bounds: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) clip: vec4<f32>,
    @location(3) opacity: f32,
    // `ColorGlyphInstance::color_factor`, at byte 56: `1 - darken`.
    @location(4) color_factor: f32,
}

struct ColorGlyphVarying {
    @builtin(position) position: vec4<f32>,
    // Normalized atlas coordinates.
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) clip: vec4<f32>,
    @location(2) @interpolate(flat) opacity: f32,
    // 1 when the glyph is drawn scaled, which samples linearly.
    @location(3) @interpolate(flat) scaled: u32,
    @location(4) @interpolate(flat) color_factor: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: ColorGlyphInput) -> ColorGlyphVarying {
    let corner = unit_corner(vertex_index);
    var out: ColorGlyphVarying;
    out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
    // `atlas_size` is the color atlas's side for this pipeline.
    out.uv = (glyph.uv.xy + corner * glyph.uv.zw) / pc.atlas_size;
    out.clip = glyph.clip;
    out.opacity = glyph.opacity;
    out.color_factor = glyph.color_factor;
    // Scaled as in `glyph.wgsl`: the quad's size differs from the source rectangle's.
    out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
    return out;
}

@fragment
fn fs_main(in: ColorGlyphVarying) -> @location(0) vec4<f32> {
    // Explicit-LOD sampling needs no derivatives, so discarding first is safe.
    if outside_clip(in.position.xy, in.clip) {
        discard;
    }
    // One branch per sampler: WGSL cannot select between sampler handles.
    var texel: vec4<f32>;
    if in.scaled != 0u {
        texel = textureSampleLevel(atlas, atlas_sampler_linear, in.uv, 0.0);
    } else {
        texel = textureSampleLevel(atlas, atlas_sampler, in.uv, 0.0);
    }
    return vec4<f32>(texel.rgb * texel.a * in.color_factor, texel.a) * in.opacity;
}
