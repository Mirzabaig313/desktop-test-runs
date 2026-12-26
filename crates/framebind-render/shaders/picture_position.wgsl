// Pictures: a slot texture drawn across a rounded rectangle, cropped to its source rectangle,
// faded and darkened by the instance. Output is premultiplied linear.
// The position variant: `local` and the texel position are computed in the fragment stage from
// `@builtin(position)` and the picture's flat rectangle, as quad_position.wgsl computes `local`.
// It is the variant build.rs also translates to MSL, which Metal draws with in form U; the tests alone
// compile form S's. build.rs composes it (compose.rs, `picture_source`): common.wgsl, rounded_rect.wgsl, in form U
// picture_decode.wgsl, picture_shade.wgsl, then this file.
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main (`picture_vs_main`) and
// fs_main (`picture_fs_main`, `position_local`, `position_texel`); the snapshot test in
// `src/shaders/pictures/tests.rs` fails when these change.

// Per-instance attributes; same order and sizes as `PictureInstance`. The paint-order number at
// byte 68 and the generation at byte 76 are no attribute.
struct PictureInput {
    @location(0) bounds: vec4<f32>,
    // The source rectangle in the slot texture's texels (x, y, w, h).
    @location(1) uv: vec4<f32>,
    @location(2) radii: vec4<f32>,
    @location(3) clip: vec4<f32>,
    @location(4) opacity: f32,
    // `PictureInstance::color_factor`, at byte 72: `1 - darken`, 1 when nothing is darkened.
    @location(5) color_factor: f32,
}

struct PictureVarying {
    @builtin(position) position: vec4<f32>,
    // The picture's rectangle in framebuffer pixels (x, y, w, h).
    @location(0) @interpolate(flat) bounds: vec4<f32>,
    // The rectangle's centre; the fragment stage subtracts it from its position.
    @location(1) @interpolate(flat) centre: vec2<f32>,
    @location(2) @interpolate(flat) half_size: vec2<f32>,
    @location(3) @interpolate(flat) radii: vec4<f32>,
    @location(4) @interpolate(flat) uv: vec4<f32>,
    // The slot texture's width and height in texels: the push constant, which the main pass
    // pushes to the vertex stage alone.
    @location(5) @interpolate(flat) size: vec2<f32>,
    @location(6) @interpolate(flat) clip: vec4<f32>,
    @location(7) @interpolate(flat) opacity: f32,
    @location(8) @interpolate(flat) color_factor: f32,
    // 1 when the picture is drawn scaled: the fragment stage samples it linearly.
    @location(9) @interpolate(flat) scaled: u32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, picture: PictureInput) -> PictureVarying {
    let corner = unit_corner(vertex_index);
    var out: PictureVarying;
    out.position = to_clip(picture.bounds.xy + corner * picture.bounds.zw);
    out.bounds = picture.bounds;
    out.half_size = picture.bounds.zw * 0.5;
    out.centre = picture.bounds.xy + out.half_size;
    out.radii = picture.radii;
    out.uv = picture.uv;
    // `atlas_size` is the slot texture's width and height for this pipeline.
    out.size = pc.atlas_size;
    out.clip = picture.clip;
    out.opacity = picture.opacity;
    out.color_factor = picture.color_factor;
    // Drawn scaled when the rectangle's size differs from the source rectangle's, as a glyph is:
    // a picture drawn 1:1 keeps the nearest-texel sampler.
    out.scaled = select(0u, 1u, any(picture.bounds.zw != picture.uv.zw));
    return out;
}

@fragment
fn fs_main(in: PictureVarying) -> @location(0) vec4<f32> {
    let position = surface_px(in.position.xy);
    if outside_clip(position, in.clip) {
        discard;
    }
    let local = position - in.centre;
    // The position's share of the rectangle, carried into the source rectangle, in texels.
    let texel = in.uv.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv.zw;
    let flat = PictureFlat(in.half_size, in.radii, in.uv, in.size, in.opacity, in.color_factor, in.scaled);
    return picture_shade(local, texel, flat);
}
