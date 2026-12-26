// Pass B's grey glyph (stage 2): `glyph_clamped.wgsl` with the depth of its batch's paint-order
// number, composed by build.rs as `quad_depth.wgsl` describes. A glyph instance has no spare
// bytes, so the number is `sequence_base` of the push constants, one for the whole batch.

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: GlyphInput) -> GlyphVarying {
    var out = vs_base(vertex_index, glyph);
    out.position.z = sequence_z(pc.sequence_base);
    return out;
}
