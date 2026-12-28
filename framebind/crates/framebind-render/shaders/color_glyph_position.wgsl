// `color_glyph.wgsl`, but the atlas coordinates are computed in the fragment stage from
// `@builtin(position)`. The vertex stage divides the source rectangle by the atlas side, a push
// constant the fragment stage cannot read.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main and fs_main. A snapshot test
// in `src/testing/reference/tests/position.rs` fails when they change.

// As in `color_glyph.wgsl`.
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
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
    // x, y, w, h in framebuffer pixels.
    @location(0) @interpolate(flat) bounds: vec4<f32>,
    // x, y, w, h in normalized atlas coordinates.
    @location(1) @interpolate(flat) uv_rect: vec4<f32>,
    @location(2) @interpolate(flat) clip: vec4<f32>,
    @location(3) @interpolate(flat) opacity: f32,
    // 1 when drawn scaled.
    @location(4) @interpolate(flat) scaled: u32,
    @location(5) @interpolate(flat) color_factor: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: ColorGlyphInput) -> ColorGlyphVarying {
    let corner = unit_corner(vertex_index);
    var out: ColorGlyphVarying;
    out.position = to_clip(glyph.bounds.xy + corner * glyph.bounds.zw);
    out.bounds = glyph.bounds;
    out.uv_rect = glyph.uv / vec4<f32>(pc.atlas_size, pc.atlas_size);
    out.clip = glyph.clip;
    out.opacity = glyph.opacity;
    out.color_factor = glyph.color_factor;
    out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
    return out;
}

@fragment
fn fs_main(in: ColorGlyphVarying) -> @location(0) vec4<f32> {
    let position = surface_px(in.position.xy);
    if outside_clip(position, in.clip) {
        discard;
    }
    let uv = in.uv_rect.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw;
    var texel: vec4<f32>;
    if in.scaled != 0u {
        texel = textureSampleLevel(atlas, atlas_sampler_linear, uv, 0.0);
    } else {
        texel = textureSampleLevel(atlas, atlas_sampler, uv, 0.0);
    }
    return vec4<f32>(texel.rgb * texel.a * in.color_factor, texel.a) * in.opacity;
}
