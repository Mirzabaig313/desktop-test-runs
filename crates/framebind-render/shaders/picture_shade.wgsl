// The fragment maths every picture shader shares, after the clip test: build.rs prepends this
// file, after rounded_rect.wgsl and in form U after picture_decode.wgsl, to picture.wgsl,
// picture_position.wgsl and picture_clamped.wgsl (compose.rs, `picture_source`). Form S is the
// same text with `picture_decode(sample)` taken out, so its fragments take the sample as the
// `_SRGB` texture hands it over. It is a file of its own because naga writes an unused function
// into the words of every shader that includes it, and only pictures call these.
// The CPU replica in `src/testing/reference/shaders.rs` copies `inset_texel`, `picture_sample`
// (as `sample_texture`) and `picture_shade` (with `rounded_coverage`), line for line; the snapshot
// test in `src/shaders/pictures/tests.rs` fails when they change.

// The picture's slot texture, in the glyph atlases' descriptor set layout: `R8G8B8A8_UNORM` in
// form U, `R8G8B8A8_SRGB` in form S. Both samplers clamp to the edge.
@group(0) @binding(0) var picture_texture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;
// The linear sampler of a picture drawn scaled.
@group(0) @binding(2) var picture_sampler_linear: sampler;

// What the vertex stage hands every fragment of a picture, flat: half its size, its corner
// radii, its source rectangle and the slot texture's size (both in texels), its fade and darken,
// and 1 when it is drawn scaled.
struct PictureFlat {
    half_size: vec2<f32>,
    radii: vec4<f32>,
    uv: vec4<f32>,
    size: vec2<f32>,
    opacity: f32,
    color_factor: f32,
    scaled: u32,
}

// `texel` held inside the source rectangle `uv` inset by half a texel on each side. For a side of
// at least one texel, a bilinear sample then reads no texel past the rectangle with a weight
// above zero. A side under one texel is inset by half its length, to its middle, so a scaled
// sample there still reads the next texel with a weight above zero. `min(max())`, not `clamp`:
// rounding can put the low bound above the high one, where `clamp` is undefined.
fn inset_texel(texel: vec2<f32>, uv: vec4<f32>) -> vec2<f32> {
    let inset = min(uv.zw * 0.5, vec2<f32>(0.5));
    return min(max(texel, uv.xy + inset), uv.xy + uv.zw - inset);
}

// The slot texture at the normalised coordinates `at`: the nearest texel when the picture is
// drawn 1:1, the bilinear blend when it is drawn scaled. One branch per sampler: WGSL cannot
// select between sampler handles. Explicit-LOD sampling needs no derivatives, so it may follow a
// discard.
fn picture_sample(at: vec2<f32>, scaled: u32) -> vec4<f32> {
    if scaled != 0u {
        return textureSampleLevel(picture_texture, picture_sampler_linear, at, 0.0);
    }
    return textureSampleLevel(picture_texture, picture_sampler, at, 0.0);
}

// The premultiplied linear colour of a picture at `local` (from its centre, in pixels) and
// `texel` (in the slot texture's texels): the rounded coverage of a quad's fill, the sample, the
// colour form, then the darken on red, green and blue and the fade and coverage on all four.
fn picture_shade(local: vec2<f32>, texel: vec2<f32>, flat: PictureFlat) -> vec4<f32> {
    let d = rounded_rect_distance(local, flat.half_size, corner_radius(local, flat.radii));
    let coverage = clamp(0.5 - d, 0.0, 1.0);
    let at = inset_texel(texel, flat.uv);
    let sample = picture_sample(at / flat.size, flat.scaled);
    let c = picture_decode(sample);
    return vec4<f32>(c.rgb * flat.color_factor, c.a) * flat.opacity * coverage;
}
