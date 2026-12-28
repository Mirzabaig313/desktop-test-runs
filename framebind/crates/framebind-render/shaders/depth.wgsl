// Prepended to the depth variants (`DEPTH_VARIANTS` in compose.rs, and the picture ones), which set
// the depth of each instance so that the depth test can reject it behind an opaque interior that
// comes later in paint order. Kept out of common.wgsl because naga writes unused functions into the
// SPIR-V of every shader that includes them.

// The clip-space depth of paint-order number `sequence`. A later number is nearer. It is
// `sequence_depth` of src/pack/opaque/mod.rs, the same operations in the same order, and
// `opaque.wgsl` writes the same formula. The test is LESS against a buffer cleared to 1.0, so a
// primitive passes only where its number is later than the interior's.
// The CPU replica in `src/testing/reference/shaders.rs` copies it (`sequence_z`). A snapshot test
// in `src/testing/reference/tests/depth_shader.rs` fails when it changes.
fn sequence_z(sequence: u32) -> f32 {
    return 1.0 - 2.0 * f32(sequence) / 65535.0;
}
