// Color glyphs (emoji): straight sRGB RGBA from the color atlas, premultiplied here and
// scaled by the instance's opacity; the red, green and blue are also scaled by its darken
// factor, which leaves the alpha as it is. The text color does not tint them.
// The position variant of `color_glyph.wgsl` (stage 0b): the atlas coordinates are computed in
// the fragment stage from `@builtin(position)`, the glyph's flat bounds and its flat source
// rectangle, where `color_glyph.wgsl` interpolates them from the vertices. The vertex stage
// divides the source rectangle by the atlas side (a push constant the fragment stage cannot
// read). It is built beside `color_glyph.wgsl` so the device can compare the two.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main and fs_main; a snapshot test in
// `src/testing/reference/tests/position.rs` fails when these change.

// The R8G8B8A8_SRGB color atlas: sampling decodes sRGB to linear. Texels are straight (not
// premultiplied). The nearest-texel sampler never blends neighbours, so premultiplying after
// sampling is exact; the linear sampler of a scaled glyph blends straight texels, so a scaled
// glyph's edge, where a transparent texel is one of the four, is a little darker than a
// premultiplied blend would be.
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
// The linear sampler of a glyph drawn scaled (see `scaled` below).
@group(0) @binding(2) var atlas_sampler_linear: sampler;

// Per-instance attributes; same order and sizes as `ColorGlyphInstance`.
struct ColorGlyphInput {
    @location(0) bounds: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) clip: vec4<f32>,
    @location(3) opacity: f32,
    // `ColorGlyphInstance::color_factor`, at byte 56: `1 - darken`, 1 when nothing is darkened.
    @location(4) color_factor: f32,
}

struct ColorGlyphVarying {
    @builtin(position) position: vec4<f32>,
    // The glyph's rectangle in framebuffer pixels (x, y, w, h).
    @location(0) @interpolate(flat) bounds: vec4<f32>,
    // The source rectangle in normalized atlas coordinates (x, y, w, h).
    @location(1) @interpolate(flat) uv_rect: vec4<f32>,
    @location(2) @interpolate(flat) clip: vec4<f32>,
    @location(3) @interpolate(flat) opacity: f32,
    // 1 when the glyph is drawn scaled: the fragment stage samples it linearly.
    @location(4) @interpolate(flat) scaled: u32,
    // The darken factor the fragment stage multiplies the colour by.
    @location(5) @interpolate(flat) color_factor: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: ColorGlyphInput) -> ColorGlyphVarying {
    let corner = unit_corner(vertex_index);
    var out: ColorGlyphVarying;
    out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
    out.bounds = glyph.bounds;
    // `atlas_size` is the color atlas's side for this pipeline.
    out.uv_rect = glyph.uv / vec4<f32>(pc.atlas_size, pc.atlas_size);
    out.clip = glyph.clip;
    out.opacity = glyph.opacity;
    out.color_factor = glyph.color_factor;
    // A glyph is drawn scaled when its quad's size differs from its source rectangle's (both in
    // pixels), which is derived from the raw instance: the instance has no spare bit, and a
    // glyph drawn 1:1 has equal sizes and keeps the nearest-texel sampler.
    out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
    return out;
}

@fragment
fn fs_main(in: ColorGlyphVarying) -> @location(0) vec4<f32> {
    let position = surface_px(in.position.xy);
    // Explicit-LOD sampling needs no derivatives, so discarding first is safe.
    if outside_clip(position, in.clip) {
        discard;
    }
    let uv = in.uv_rect.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw;
    // One branch per sampler: WGSL cannot select between sampler handles.
    var texel: vec4<f32>;
    if in.scaled != 0u {
        texel = textureSampleLevel(atlas, atlas_sampler_linear, uv, 0.0);
    } else {
        texel = textureSampleLevel(atlas, atlas_sampler, uv, 0.0);
    }
    return vec4<f32>(texel.rgb * texel.a * in.color_factor, texel.a) * in.opacity;
}
