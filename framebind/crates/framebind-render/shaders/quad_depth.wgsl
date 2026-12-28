// `quad_clamped.wgsl` with the depth of the instance's paint-order number. WGSL cannot call an
// entry point, so build.rs composes: common.wgsl, clamp.wgsl, rounded_rect.wgsl, depth.wgsl, the
// base with its `vs_main` renamed `vs_base`, then this entry point, which replaces the base's depth
// (0). The other depth variants are composed the same way.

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
