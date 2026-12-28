//! The depth that each depth variant writes, against its source and the packer's `sequence_depth`.

use bytemuck::Zeroable;

use crate::instances::{ColorGlyphInstance, LineInstance, QuadInstance, ShadowInstance};
use crate::pack::opaque::{MAX_DEPTH_SEQUENCE, sequence_depth};
use crate::test_support::{normalise, wgsl_function};
use crate::testing::reference::shaders::{
    color_glyph_depth_z, glyph_depth_z, line_depth_z, quad_depth_z, sequence_z, shadow_depth_z,
};

const DEPTH_WGSL: &str = include_str!("../../../../shaders/depth.wgsl");
const QUAD_DEPTH_WGSL: &str = include_str!("../../../../shaders/quad_depth.wgsl");
const SHADOW_DEPTH_WGSL: &str = include_str!("../../../../shaders/shadow_depth.wgsl");
const GLYPH_DEPTH_WGSL: &str = include_str!("../../../../shaders/glyph_depth.wgsl");
const COLOR_GLYPH_DEPTH_WGSL: &str = include_str!("../../../../shaders/color_glyph_depth.wgsl");
const LINE_CLAMPED_DEPTH_WGSL: &str = include_str!("../../../../shaders/line_clamped_depth.wgsl");
const LINE_DEPTH_WGSL: &str = include_str!("../../../../shaders/line_depth.wgsl");

/// The functions that the depth replicas copy: `(file, source, function, text)`. Each wrapper runs
/// the base's vertex stage and writes the depth of one number.
const DEPTH_REPLICATED_WGSL: [(&str, &str, &str, &str); 7] = [
    (
        "depth.wgsl",
        DEPTH_WGSL,
        "sequence_z",
        "fn sequence_z(sequence: u32) -> f32 {
            return 1.0 - 2.0 * f32(sequence) / 65535.0;
        }",
    ),
    (
        "quad_depth.wgsl",
        QUAD_DEPTH_WGSL,
        "vs_main",
        "@vertex
        fn vs_main(
            @builtin(vertex_index) vertex_index: u32,
            quad: QuadInput,
            @location(6) sequence: u32,
        ) -> QuadVarying {
            var out = vs_base(vertex_index, quad);
            out.position.z = sequence_z(sequence);
            return out;
        }",
    ),
    (
        "shadow_depth.wgsl",
        SHADOW_DEPTH_WGSL,
        "vs_main",
        "@vertex
        fn vs_main(
            @builtin(vertex_index) vertex_index: u32,
            shadow: ShadowInput,
            @location(5) sequence: u32,
        ) -> ShadowVarying {
            var out = vs_base(vertex_index, shadow);
            out.position.z = sequence_z(sequence);
            return out;
        }",
    ),
    (
        "glyph_depth.wgsl",
        GLYPH_DEPTH_WGSL,
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, glyph: GlyphInput) -> GlyphVarying {
            var out = vs_base(vertex_index, glyph);
            out.position.z = sequence_z(pc.sequence_base);
            return out;
        }",
    ),
    (
        "color_glyph_depth.wgsl",
        COLOR_GLYPH_DEPTH_WGSL,
        "vs_main",
        "@vertex
        fn vs_main(
            @builtin(vertex_index) vertex_index: u32,
            glyph: ColorGlyphInput,
            @location(5) sequence: u32,
        ) -> ColorGlyphVarying {
            var out = vs_base(vertex_index, glyph);
            out.position.z = sequence_z(sequence);
            return out;
        }",
    ),
    (
        "line_clamped_depth.wgsl",
        LINE_CLAMPED_DEPTH_WGSL,
        "vs_main",
        "@vertex
        fn vs_main(
            @builtin(vertex_index) vertex_index: u32,
            line: LineInput,
            @location(4) sequence: u32,
        ) -> LineVarying {
            var out = vs_base(vertex_index, line);
            out.position.z = sequence_z(sequence);
            return out;
        }",
    ),
    (
        "line_depth.wgsl",
        LINE_DEPTH_WGSL,
        "vs_main",
        "@vertex
        fn vs_main(
            @builtin(vertex_index) vertex_index: u32,
            line: LineInput,
            @location(4) sequence: u32,
        ) -> LineVarying {
            var out = vs_base(vertex_index, line);
            out.position.z = sequence_z(sequence);
            return out;
        }",
    ),
];

#[test]
fn the_depth_replica_matches_its_source() {
    for (file, source, name, snapshot) in DEPTH_REPLICATED_WGSL {
        assert_eq!(
            wgsl_function(source, name),
            normalise(snapshot),
            "the shader changed: update the depth replicas in src/testing/reference/shaders.rs \
             and this snapshot (fn {name} in shaders/{file})"
        );
    }
}

/// From 0, the clear value.
fn numbers() -> impl Iterator<Item = u32> {
    0..=MAX_DEPTH_SEQUENCE
}

#[test]
fn each_variants_depth_equals_the_packers() {
    let mut quad = QuadInstance::zeroed();
    let mut shadow = ShadowInstance::zeroed();
    let mut line = LineInstance::zeroed();
    let mut colour = ColorGlyphInstance::zeroed();
    for n in numbers() {
        let want = sequence_depth(n).to_bits();
        quad.sequence = n;
        shadow.sequence = n;
        line.sequence = n;
        colour.sequence = n;
        let got = [
            ("sequence_z", sequence_z(n)),
            ("quad", quad_depth_z(&quad)),
            ("shadow", shadow_depth_z(&shadow)),
            ("clamped line and clip-tested line", line_depth_z(&line)),
            ("colour glyph", color_glyph_depth_z(&colour)),
            ("grey glyph", glyph_depth_z(n)),
        ];
        for (variant, z) in got {
            assert_eq!(z.to_bits(), want, "{variant}, number {n}");
        }
    }
}

#[test]
fn a_later_number_is_nearer_in_every_variant() {
    // The test is LESS, so every number must be strictly nearer than the one before.
    let mut quad = QuadInstance::zeroed();
    let mut shadow = ShadowInstance::zeroed();
    let mut line = LineInstance::zeroed();
    let mut colour = ColorGlyphInstance::zeroed();
    let mut depths = |n: u32| {
        quad.sequence = n;
        shadow.sequence = n;
        line.sequence = n;
        colour.sequence = n;
        [
            quad_depth_z(&quad),
            shadow_depth_z(&shadow),
            line_depth_z(&line),
            color_glyph_depth_z(&colour),
            glyph_depth_z(n),
        ]
    };
    assert_eq!(depths(0), [1.0; 5], "number 0 is the clear value");
    let mut previous = depths(0);
    for n in numbers().skip(1) {
        let now = depths(n);
        for (variant, (z, before)) in now.iter().zip(&previous).enumerate() {
            assert!(z < before, "variant {variant}, number {n}");
            assert!(
                (0.0..1.0).contains(z),
                "variant {variant}, number {n} is inside the clip volume"
            );
        }
        previous = now;
    }
}
