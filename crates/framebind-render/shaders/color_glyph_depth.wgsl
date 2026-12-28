// `color_glyph_clamped.wgsl` with the depth of the instance's paint-order number, composed as
// `quad_depth.wgsl` describes.

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    glyph: ColorGlyphInput,
    // `ColorGlyphInstance::sequence`, at byte 52. The base's last input is at location 4.
    @location(5) sequence: u32,
) -> ColorGlyphVarying {
    var out = vs_base(vertex_index, glyph);
    out.position.z = sequence_z(sequence);
    return out;
}
