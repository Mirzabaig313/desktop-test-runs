// `glyph_position.wgsl`, but the vertex stage clamps each corner to the clip snapped to whole
// pixels (`snap_clip`, clamp.wgsl), so the fragment stage needs no clip test and has no `discard`.
// The CPU replica in `src/testing/reference/shaders.rs` copies fs_main (as `glyph_position_shade`)
// and `snap_clip`. A snapshot test in `src/testing/reference/tests/clamp.rs` fails when they
// change.

// As in `glyph.wgsl`.
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;
@group(0) @binding(2) var atlas_sampler_linear: sampler;

// Same order and sizes as `GlyphInstance`.
struct GlyphInput {
    @location(0) bounds: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) clip: vec4<f32>,
}

// No clip: the vertex stage has applied it.
struct GlyphVarying {
    @builtin(position) position: vec4<f32>,
    // x, y, w, h in framebuffer pixels.
    @location(0) @interpolate(flat) bounds: vec4<f32>,
    // x, y, w, h in normalized atlas coordinates.
    @location(1) @interpolate(flat) uv_rect: vec4<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    // 1 when drawn scaled.
    @location(3) @interpolate(flat) scaled: u32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: GlyphInput) -> GlyphVarying {
    let corner = unit_corner(vertex_index);
    let snapped = snap_clip(glyph.clip);
    let pixel = glyph.bounds.xy + corner * glyph.bounds.zw;
    var out: GlyphVarying;
    out.position = to_clip(clamp(pixel, snapped.xy, snapped.xy + snapped.zw));
    out.bounds = glyph.bounds;
    out.uv_rect = glyph.uv / vec4<f32>(pc.atlas_size, pc.atlas_size);
    out.color = glyph.color;
    // As in `glyph.wgsl`.
    out.scaled = select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw));
    return out;
}

@fragment
fn fs_main(in: GlyphVarying) -> @location(0) vec4<f32> {
    let uv = in.uv_rect.xy + (in.position.xy - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw;
    var coverage: f32;
    if in.scaled != 0u {
        coverage = textureSampleLevel(atlas, atlas_sampler_linear, uv, 0.0).r;
    } else {
        coverage = textureSampleLevel(atlas, atlas_sampler, uv, 0.0).r;
    }
    return in.color * coverage;
}
