// The first pass of the glass blur, after blur_common.wgsl: from the page (a surface's backdrop at
// the surface's own size) to its place in the half-size level 0. One bilinear read at the corner
// between two by two page pixels gives their mean. The read is held to the part of the page the
// surface's reach covers.

@fragment
fn fs_main(in: BlurOut) -> @location(0) vec4<f32> {
    return tap(in.position.xy * 2.0 + params.page_origin);
}
