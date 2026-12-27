//! The push block against the HLSL's constant buffer: the same members in the same order, each at
//! the offset HLSL's packing gives it, which is its offset in [`PushBlock`].

use std::mem::offset_of;

use super::super::push::PushBlock;
use super::super::shaders::hlsl::HLSL_SHADERS;
use super::checked_in_hlsl;
use crate::geometry::Size;

/// The offset HLSL's constant buffer packing gives each of `types` in order: a member starts at the
/// next offset its size allows without crossing a 16-byte row.
fn packed_offsets(types: &[&str]) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut next: usize = 0;
    for ty in types {
        let size = match *ty {
            "float" | "uint" | "int" => 4,
            "float2" | "uint2" | "int2" => 8,
            "float4" | "uint4" | "int4" => 16,
            other => panic!("no size for {other}"),
        };
        if next % 16 + size > 16 {
            next = next.next_multiple_of(16);
        }
        offsets.push(next);
        next += size;
    }
    offsets
}

/// The member types of the HLSL struct `name`, in order.
fn member_types(hlsl: &str, name: &str) -> Vec<String> {
    let start = hlsl
        .find(&format!("struct {name} {{"))
        .unwrap_or_else(|| panic!("the HLSL declares no struct {name}"));
    let body = &hlsl[start..];
    let body = &body[body.find('{').expect("a body") + 1..body.find("};").expect("an end")];
    body.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_push_block_matches_the_constant_buffer() {
    let offsets = [
        offset_of!(PushBlock, viewport),
        offset_of!(PushBlock, atlas_size),
        offset_of!(PushBlock, sequence_base),
        offset_of!(PushBlock, reserved),
        offset_of!(PushBlock, reserved) + 4,
        offset_of!(PushBlock, reserved) + 8,
        offset_of!(PushBlock, surface_origin),
        offset_of!(PushBlock, reserved_end),
        offset_of!(PushBlock, reserved_end) + 4,
    ];
    for name in HLSL_SHADERS {
        let hlsl = checked_in_hlsl(name);
        assert!(
            hlsl.contains("cbuffer pc : register(b0)"),
            "{name}: the push block is the constant buffer at b0"
        );
        let types = member_types(&hlsl, "PushConstants");
        let types: Vec<&str> = types.iter().map(String::as_str).collect();
        assert_eq!(
            types,
            [
                "float2", "float2", "uint", "uint", "uint", "uint", "float2", "float", "uint"
            ],
            "{name}"
        );
        assert_eq!(packed_offsets(&types), offsets, "{name}");
    }
}

#[test]
fn a_bind_pushes_the_atlas_side_or_one() {
    let viewport = Size { w: 640, h: 480 };
    let grey = PushBlock::of_bind(viewport, Some(1024));
    assert_eq!(grey.viewport, [640.0, 480.0]);
    assert_eq!(grey.atlas_size, [1024.0, 1024.0]);
    assert_eq!(PushBlock::of_bind(viewport, None).atlas_size, [1.0, 1.0]);
    let picture = PushBlock::new(viewport, [30.0, 20.0]);
    assert_eq!(picture.atlas_size, [30.0, 20.0]);
    assert_eq!(picture.sequence_base, 0);
    assert_eq!(picture.surface_origin, [0.0; 2]);
}
