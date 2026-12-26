// Shared by the six depth-writing vertex variants of pass B only (stage 2): build.rs prepends this
// file, after common.wgsl (and clamp.wgsl, for the variants of a clamped shader), to the variant's
// base shader and its own `*_depth.wgsl` wrapper. It is a file of its own, not part of
// common.wgsl, because naga writes an unused function into the SPIR-V words of every shader that
// includes it, which would change every other shader's words.

// The clip-space depth of paint-order number `sequence`: `sequence_depth` in src/pack/opaque.rs,
// the same operations in the same order, so a later number is nearer. The depth test is LESS
// against a buffer cleared to 1.0, and the interiors of pass A wrote their numbers' depths with
// the same formula (`opaque.wgsl`), so a primitive passes only where its number is later than the
// interior's. The CPU replica in `src/testing/reference/shaders.rs` copies it (`sequence_z`); a
// snapshot test in `src/testing/reference/tests/depth_shader.rs` fails when it changes.
fn sequence_z(sequence: u32) -> f32 {
    return 1.0 - 2.0 * f32(sequence) / 65535.0;
}
