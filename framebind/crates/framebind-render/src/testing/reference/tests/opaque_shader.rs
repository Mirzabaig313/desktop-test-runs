//! The opaque shader's replica: the rectangle's corners, the sequence number's depth and the
//! flat fill, and its source snapshot.

use crate::instances::OpaqueInstance;
use crate::pack::opaque::{MAX_DEPTH_SEQUENCE, sequence_depth};
use crate::test_support::{COMMON_WGSL, normalise, wgsl_function};
use crate::testing::reference::shaders::{opaque_fs_main, opaque_vs_main};

const OPAQUE_WGSL: &str = include_str!("../../../../shaders/opaque.wgsl");

/// The shader functions the opaque replica copies, as they were when it was last brought in line
/// with them: `(file, function, text)`.
const OPAQUE_REPLICATED_WGSL: [(&str, &str, &str); 3] = [
    (
        "common.wgsl",
        "to_clip",
        "fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
            return vec4<f32>(pixel / pc.viewport * 2.0 - 1.0, 0.0, 1.0);
        }",
    ),
    (
        "opaque.wgsl",
        "vs_main",
        "@vertex
        fn vs_main(@builtin(vertex_index) vertex_index: u32, opaque: OpaqueInput) -> OpaqueVarying {
            let corner = unit_corner(vertex_index);
            let origin = vec2<f32>(opaque.rect.xy);
            let size = vec2<f32>(opaque.rect.zw);
            var out: OpaqueVarying;
            out.position = to_clip(origin + corner * size);
            out.position.z = 1.0 - 2.0 * f32(opaque.sequence) / 65535.0;
            out.fill = opaque.fill;
            return out;
        }",
    ),
    (
        "opaque.wgsl",
        "fs_main",
        "@fragment
        fn fs_main(in: OpaqueVarying) -> @location(0) vec4<f32> {
            return in.fill;
        }",
    ),
];

#[test]
fn the_opaque_replica_matches_its_source() {
    for (file, name, snapshot) in OPAQUE_REPLICATED_WGSL {
        let source = if file == "common.wgsl" {
            COMMON_WGSL
        } else {
            OPAQUE_WGSL
        };
        assert_eq!(
            wgsl_function(source, name),
            normalise(snapshot),
            "the shader changed: update the opaque replica in src/testing/reference/shaders.rs \
             and this snapshot (fn {name} in shaders/{file})"
        );
    }
}

const VIEWPORT: [f32; 2] = [100.0, 50.0];

fn instance(rect: [u16; 4], sequence: u32) -> OpaqueInstance {
    OpaqueInstance::new(rect, [0.2, 0.4, 0.6, 1.0], sequence)
}

#[test]
fn the_opaque_vertex_places_the_rectangle_in_pixels() {
    // Triangle-strip vertices 0 to 3 are the corners (0, 0), (1, 0), (0, 1), (1, 1) of the
    // rectangle, in pixels with y down, and clip space is pixel / viewport * 2 - 1.
    let quad = instance([10, 20, 30, 5], 7);
    let pixel_corners: [[f32; 2]; 4] = [[10.0, 20.0], [40.0, 20.0], [10.0, 25.0], [40.0, 25.0]];
    for (vertex_index, pixel) in (0u32..).zip(pixel_corners) {
        let v = opaque_vs_main(&quad, vertex_index, VIEWPORT);
        for axis in 0..2 {
            let want = f64::from(pixel[axis]) / f64::from(VIEWPORT[axis]) * 2.0 - 1.0;
            assert!(
                (f64::from(v.position[axis]) - want).abs() < 1e-6,
                "vertex {vertex_index}, axis {axis}: {} against {want}",
                v.position[axis]
            );
        }
        assert_eq!(v.position[3], 1.0, "w");
    }
    // A rectangle of the whole surface fills clip space.
    let whole = instance([0, 0, 100, 50], 1);
    let first = opaque_vs_main(&whole, 0, VIEWPORT).position;
    let last = opaque_vs_main(&whole, 3, VIEWPORT).position;
    assert_eq!(
        [first[0], first[1], last[0], last[1]],
        [-1.0, -1.0, 1.0, 1.0]
    );
}

#[test]
fn the_opaque_vertex_depth_is_the_packers() {
    // The replica's depth is `sequence_depth`'s, bit for bit, for every number the packer may
    // give: 0 (the clear value) and 1 to `MAX_DEPTH_SEQUENCE`. A device's division need not be
    // exact (Vulkan does not require an exact `OpFDiv`); the order holds with two D16 steps of
    // margin between numbers.
    let mut previous = f32::INFINITY;
    for sequence in 0..=MAX_DEPTH_SEQUENCE {
        let z = opaque_vs_main(&instance([0, 0, 1, 1], sequence), 0, VIEWPORT).position[2];
        assert_eq!(
            z.to_bits(),
            sequence_depth(sequence).to_bits(),
            "sequence {sequence}"
        );
        assert!(z < previous, "a later number is nearer: {sequence}");
        assert!(
            (0.0..=1.0).contains(&z),
            "inside the clip volume: {sequence}"
        );
        previous = z;
    }
    // Every corner of one rectangle has the one depth.
    let quad = instance([3, 4, 5, 6], 12);
    let depths = [0, 1, 2, 3].map(|i| opaque_vs_main(&quad, i, VIEWPORT).position[2]);
    assert!(depths.iter().all(|d| *d == depths[0]), "{depths:?}");
}

#[test]
fn the_opaque_fragment_returns_the_fill_unchanged() {
    for fill in [
        [0.2, 0.4, 0.6, 1.0],
        [0.0, 0.0, 0.0, 1.0],
        [1.0, 1.0, 1.0, 1.0],
        [0.001, 0.5, 0.999, 1.0],
    ] {
        let quad = OpaqueInstance::new([1, 2, 3, 4], fill, 9);
        let v = opaque_vs_main(&quad, 2, VIEWPORT);
        assert_eq!(v.fill, fill, "the vertex stage passes the fill on");
        assert_eq!(
            opaque_fs_main(&v),
            fill,
            "the fragment stage blends nothing"
        );
    }
}
