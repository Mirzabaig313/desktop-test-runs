// Pictures: a slot texture drawn across a rounded rectangle, cropped to its source rectangle,
// faded and darkened by the instance. Output is premultiplied linear.
// The interpolating variant: `local` and the texel position are interpolated from the vertices,
// both in pixels and texels, not normalised, as quad.wgsl interpolates `local`. build.rs composes
// it as picture_position.wgsl (compose.rs, `picture_source`).
// The CPU replica in `src/testing/reference/shaders.rs` copies vs_main (`picture_vs_main`,
// `corner_local`, `corner_texel`) and fs_main (`picture_fs_main_at`); the snapshot test in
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
    // Pixel position relative to the rectangle's centre.
    @location(0) local: vec2<f32>,
    // The texel position in the slot texture, in texels.
    @location(1) texel: vec2<f32>,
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
    out.local = (corner - 0.5) * picture.bounds.zw;
    out.texel = picture.uv.xy + corner * picture.uv.zw;
    out.half_size = picture.bounds.zw * 0.5;
    out.radii = picture.radii;
    out.uv = picture.uv;
    // `atlas_size` is the slot texture's width and height for this pipeline.
    out.size = pc.atlas_size;
    out.clip = picture.clip;
    out.opacity = picture.opacity;
    out.color_factor = picture.color_factor;
    // Drawn scaled when the rectangle's size differs from the source rectangle's, as a glyph is.
    out.scaled = select(0u, 1u, any(picture.bounds.zw != picture.uv.zw));
    return out;
}

@fragment
fn fs_main(in: PictureVarying) -> @location(0) vec4<f32> {
    if outside_clip(in.position.xy, in.clip) {
        discard;
    }
    let flat = PictureFlat(in.half_size, in.radii, in.uv, in.size, in.opacity, in.color_factor, in.scaled);
    return picture_shade(in.local, in.texel, flat);
}
