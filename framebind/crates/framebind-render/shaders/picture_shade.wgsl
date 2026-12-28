// The fragment maths the picture shaders share, after the clip test. compose.rs's `picture_source`
// puts it after rounded_rect.wgsl, and in form U after picture_decode.wgsl. Form U samples an
// `R8G8B8A8_UNORM` texture and decodes sRGB here. Form S samples an `_SRGB` texture, and its source
// is this file with the decode call taken out. Kept in its own file because naga writes unused
// functions into every shader that includes them.
// The CPU replica in `src/testing/reference/shaders.rs` copies `inset_texel`, `picture_sample` (as
// `sample_texture`) and `picture_shade` (with `rounded_coverage`), line for line. A snapshot test
// in `src/shaders/pictures/tests.rs` fails when they change.

// The picture's slot texture, in the descriptor set layout of the glyph atlases. Both samplers
// clamp to the edge.
@group(0) @binding(0) var picture_texture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;
// For a picture drawn scaled.
@group(0) @binding(2) var picture_sampler_linear: sampler;

// The flat outputs of a picture's vertex stage. `uv` (the source rectangle) and `size` (the slot
// texture's) are in texels.
struct PictureFlat {
    half_size: vec2<f32>,
    radii: vec4<f32>,
    uv: vec4<f32>,
    size: vec2<f32>,
    opacity: f32,
    color_factor: f32,
    scaled: u32,
}

// `texel` held inside the source rectangle `uv`, inset half a texel on each side. For a side of at
// least one texel, a bilinear sample then reads no texel past the rectangle with a weight above
// zero. A shorter side is held to its middle, so a scaled sample still reads the next texel.
// `min(max())`, not `clamp`: rounding can put the low bound above the high one, where `clamp` is
// undefined.
fn inset_texel(texel: vec2<f32>, uv: vec4<f32>) -> vec2<f32> {
    let inset = min(uv.zw * 0.5, vec2<f32>(0.5));
    return min(max(texel, uv.xy + inset), uv.xy + uv.zw - inset);
}

// The slot texture at the normalised coordinates `at`: nearest when drawn 1:1, bilinear when
// scaled. One branch per sampler: WGSL cannot select between sampler handles. Explicit-LOD sampling
// needs no derivatives, so it may follow a discard.
fn picture_sample(at: vec2<f32>, scaled: u32) -> vec4<f32> {
    if scaled != 0u {
        return textureSampleLevel(picture_texture, picture_sampler_linear, at, 0.0);
    }
    return textureSampleLevel(picture_texture, picture_sampler, at, 0.0);
}

// The premultiplied linear colour at `local` (pixels from the centre) and `texel` (slot texture
// texels). Coverage is that of a quad's fill. The darken applies to red, green and blue, and the
// fade and coverage to all four.
fn picture_shade(local: vec2<f32>, texel: vec2<f32>, flat: PictureFlat) -> vec4<f32> {
    let d = rounded_rect_distance(local, flat.half_size, corner_radius(local, flat.radii));
    let coverage = clamp(0.5 - d, 0.0, 1.0);
    let at = inset_texel(texel, flat.uv);
    let sample = picture_sample(at / flat.size, flat.scaled);
    let c = picture_decode(sample);
    return vec4<f32>(c.rgb * flat.color_factor, c.a) * flat.opacity * coverage;
}
