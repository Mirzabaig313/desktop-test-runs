// `line.wgsl` with the depth of the instance's paint-order number, composed as `quad_depth.wgsl`
// describes. It keeps the base's clip test and `discard`, for a line that crosses its clip.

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
