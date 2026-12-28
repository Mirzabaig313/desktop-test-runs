// `picture_clamped.wgsl` with the depth of the instance's paint-order number, in either colour
// form, composed as `quad_depth.wgsl` describes (compose.rs, `picture_source`).

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    picture: PictureInput,
    // `PictureInstance::sequence`, at byte 68. The base's last input is at location 5.
    @location(6) sequence: u32,
) -> PictureVarying {
    var out = vs_base(vertex_index, picture);
    out.position.z = sequence_z(sequence);
    return out;
}
