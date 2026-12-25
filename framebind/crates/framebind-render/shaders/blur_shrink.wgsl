// The first pass of the glass pass's blur (after blur_common.wgsl): the page, a
// surface's backdrop drawn at the surface's own size, to the surface's place in
// the half-size level 0. An output pixel is the mean of the two by two page
// pixels it covers: one bilinear read at the corner between them. The read is
// held to the part of the page the surface's reach covers, so nothing beyond it
// is in the mean.

@fragment
fn fs_main(in: BlurOut) -> @location(0) vec4<f32> {
    return tap(in.position.xy * 2.0 + params.page_origin);
}
