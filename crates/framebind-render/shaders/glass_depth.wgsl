// `glass.wgsl` with the depth of the instance's paint-order number, composed as `quad_depth.wgsl`
// describes. The instance already feeds 16 attributes, as many as every Vulkan device takes, so
// `GlassInstance::sequence` (byte 188) is no attribute. The numbers of a run of surfaces rise by
// one as their slots do, and `sequence_base` of the push constants is what a slot adds to,
// wrapping, for its number.

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) slot: u32,
    glass: GlassInput,
) -> GlassVarying {
    var out = vs_base(vertex_index, glass);
    out.position.z = sequence_z(pc.sequence_base + slot);
    return out;
}
