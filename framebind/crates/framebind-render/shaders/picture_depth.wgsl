// Pass B's picture: `picture_clamped.wgsl` with the depth of the instance's paint-order number,
// in either colour form. build.rs composes it as quad_depth.wgsl describes (compose.rs,
// `picture_source`): its prelude, depth.wgsl, `picture_clamped.wgsl` with its `vs_main` renamed
// `vs_base`, then this wrapper, so no maths is copied.

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    picture: PictureInput,
    // `PictureInstance::sequence`, at byte 68. The base's last input, the darken factor, is at
    // location 5, so this one is at 6.
    @location(6) sequence: u32,
) -> PictureVarying {
    var out = vs_base(vertex_index, picture);
    out.position.z = sequence_z(sequence);
    return out;
}
