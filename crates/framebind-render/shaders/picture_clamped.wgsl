// `picture_position.wgsl`, but the vertex stage clamps each corner to the clip snapped to whole
// pixels (`snap_clip`, clamp.wgsl), so the fragment stage needs no clip test and has no `discard`.
// picture_depth.wgsl runs this vertex stage.
// The CPU replica in `src/testing/reference/shaders.rs` copies fs_main (`picture_shade`, with
// `position_local` and `position_texel`) and `snap_clip`. A snapshot test in
// `src/shaders/pictures/tests.rs` fails when they change.

// As in `picture.wgsl`.
struct PictureInput {
    @location(0) bounds: vec4<f32>,
    // Source rectangle in texels (x, y, w, h).
    @location(1) uv: vec4<f32>,
    @location(2) radii: vec4<f32>,
    @location(3) clip: vec4<f32>,
    @location(4) opacity: f32,
    // `PictureInstance::color_factor`, at byte 72: `1 - darken`.
    @location(5) color_factor: f32,
}

// No clip: the vertex stage has applied it.
struct PictureVarying {
    @builtin(position) position: vec4<f32>,
    // x, y, w, h in framebuffer pixels.
    @location(0) @interpolate(flat) bounds: vec4<f32>,
    // The rectangle's centre.
    @location(1) @interpolate(flat) centre: vec2<f32>,
    @location(2) @interpolate(flat) half_size: vec2<f32>,
    @location(3) @interpolate(flat) radii: vec4<f32>,
    @location(4) @interpolate(flat) uv: vec4<f32>,
    // Slot texture size in texels, passed on from the vertex stage.
    @location(5) @interpolate(flat) size: vec2<f32>,
    @location(6) @interpolate(flat) opacity: f32,
    @location(7) @interpolate(flat) color_factor: f32,
    // 1 when drawn scaled.
    @location(8) @interpolate(flat) scaled: u32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, picture: PictureInput) -> PictureVarying {
    let corner = unit_corner(vertex_index);
    let snapped = snap_clip(picture.clip);
    let pixel = picture.bounds.xy + corner * picture.bounds.zw;
    var out: PictureVarying;
    out.position = to_clip(clamp(pixel, snapped.xy, snapped.xy + snapped.zw));
    out.bounds = picture.bounds;
    out.half_size = picture.bounds.zw * 0.5;
    out.centre = picture.bounds.xy + out.half_size;
    out.radii = picture.radii;
    out.uv = picture.uv;
    // `atlas_size` is the slot texture's size for this pipeline.
    out.size = pc.atlas_size;
    out.opacity = picture.opacity;
    out.color_factor = picture.color_factor;
    // Scaled as in `picture.wgsl`.
    out.scaled = select(0u, 1u, any(picture.bounds.zw != picture.uv.zw));
    return out;
}

@fragment
fn fs_main(in: PictureVarying) -> @location(0) vec4<f32> {
    let position = in.position.xy;
    let local = position - in.centre;
    let texel = in.uv.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv.zw;
    let flat = PictureFlat(in.half_size, in.radii, in.uv, in.size, in.opacity, in.color_factor, in.scaled);
    return picture_shade(local, texel, flat);
}
