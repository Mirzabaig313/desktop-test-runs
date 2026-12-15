// Pass B's clamped line (stage 2): `line_clamped.wgsl` with the depth of the instance's
// paint-order number, composed by build.rs as `quad_depth.wgsl` describes. Its fragment stage is
// the base's: no clip test, no `discard`.

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    line: LineInput,
    // `LineInstance::sequence`, at byte 52.
    @location(4) sequence: u32,
) -> LineVarying {
    var out = vs_base(vertex_index, line);
    out.position.z = sequence_z(sequence);
    return out;
}
