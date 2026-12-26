// Pass B's clip-tested line (stage 2): `line.wgsl` with the depth of the instance's paint-order
// number, composed by build.rs as `quad_depth.wgsl` describes. A line that crosses its clip keeps
// the base's fragment stage, which tests the clip and `discard`s; a discarded fragment writes no
// depth, and pass B writes none anyway.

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
