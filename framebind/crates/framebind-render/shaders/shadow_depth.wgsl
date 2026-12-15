// Pass B's shadow (stage 2): `shadow_clamped.wgsl` with the depth of the instance's paint-order
// number, composed by build.rs as `quad_depth.wgsl` describes.

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    shadow: ShadowInput,
    // `ShadowInstance::sequence`, at byte 56.
    @location(5) sequence: u32,
) -> ShadowVarying {
    var out = vs_base(vertex_index, shadow);
    out.position.z = sequence_z(sequence);
    return out;
}
