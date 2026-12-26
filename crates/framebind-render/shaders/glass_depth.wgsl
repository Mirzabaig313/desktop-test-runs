// Pass B's glass surface (stage 2): `glass.wgsl` with the depth of the instance's paint-order number,
// composed by build.rs as `quad_depth.wgsl` describes. The instance feeds 16 attributes already, as many
// as every Vulkan device takes, so its number (`GlassInstance::sequence`, at byte 200) is no attribute:
// the numbers of a run of surfaces rise by one as their slots do, and `sequence_base` of the push
// constants is what a slot adds to, wrapping, for its number.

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
