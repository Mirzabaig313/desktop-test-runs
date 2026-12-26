// Pass B's quad (stage 2): `quad_clamped.wgsl` with the depth of the instance's paint-order
// number. build.rs composes it: common.wgsl, clamp.wgsl, depth.wgsl, `quad_clamped.wgsl` with its
// `vs_main` renamed `vs_base`, then this wrapper, so no maths is copied. The wrapper is the entry
// point; it runs the base's vertex stage and replaces the depth it wrote (0).

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    quad: QuadInput,
    // `QuadInstance::sequence`, at byte 84.
    @location(6) sequence: u32,
) -> QuadVarying {
    var out = vs_base(vertex_index, quad);
    out.position.z = sequence_z(sequence);
    return out;
}
