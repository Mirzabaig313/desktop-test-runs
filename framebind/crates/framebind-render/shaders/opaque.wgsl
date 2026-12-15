// The flat opaque rectangle (stage 2): the interior of an opaque quad, whole pixels, one colour.
// build.rs prepends common.wgsl only. The fragment stage returns the fill as it is: no clip test
// (the packer cut the rectangle to the snapped clip), no coverage, no `discard`, no depth write,
// so the pipeline keeps the early depth test and the blend can be off.
// The vertex stage writes the depth of the rectangle's paint-order number, `sequence_depth` in
// src/pack/opaque.rs, so later primitives test against it. Without a depth attachment the
// depth is not used.
// The CPU replica in `src/testing/reference/shaders.rs` copies both stages (`opaque_vs_main`,
// `opaque_fs_main`); a snapshot test in `src/testing/reference/tests/opaque_shader.rs` fails
// when they change.

// Per-instance attributes; same order and sizes as `OpaqueInstance` (32 bytes: the rectangle as
// four u16, the fill as four f32, the number as one u32, 4 bytes of padding not read).
struct OpaqueInput {
    @location(0) rect: vec4<u32>,
    @location(1) fill: vec4<f32>,
    @location(2) sequence: u32,
}

struct OpaqueVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) fill: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, opaque: OpaqueInput) -> OpaqueVarying {
    let corner = unit_corner(vertex_index);
    let origin = vec2<f32>(opaque.rect.xy);
    let size = vec2<f32>(opaque.rect.zw);
    var out: OpaqueVarying;
    out.position = to_clip(origin + corner * size);
    out.position.z = 1.0 - 2.0 * f32(opaque.sequence) / 65535.0;
    out.fill = opaque.fill;
    return out;
}

@fragment
fn fs_main(in: OpaqueVarying) -> @location(0) vec4<f32> {
    return in.fill;
}
