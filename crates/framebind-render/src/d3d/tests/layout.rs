//! The input layouts against the shared instance layouts and against the HLSL's vertex inputs: each
//! element reads the attribute at its location, in its format, from its offset, and the shader declares
//! that location with the matching type.

use super::super::layout::{
    FORMAT_F32, FORMAT_F32X4, FORMAT_U16X4, FORMAT_U32, InputElement, SEMANTIC, input_elements,
    layout_of,
};
use super::super::shaders::KIND_SHADERS;
use super::checked_in_hlsl;
use crate::scene::Kind;
use crate::vertex_format::VertexFormat;

/// The DXGI format and the HLSL type of each attribute format: written out here, so a change to the
/// mapping fails.
fn expected(format: VertexFormat) -> (u32, &'static str) {
    match format {
        VertexFormat::F32x4 => (FORMAT_F32X4, "float4"),
        VertexFormat::F32 => (FORMAT_F32, "float"),
        VertexFormat::U16x4 => (FORMAT_U16X4, "uint4"),
        VertexFormat::U32 => (FORMAT_U32, "uint"),
    }
}

/// The `(type, location)` of each member of the HLSL struct `name` that has a `LOC` semantic, in
/// declaration order.
fn located_members(hlsl: &str, name: &str) -> Vec<(String, u32)> {
    let start = hlsl
        .find(&format!("struct {name} {{"))
        .unwrap_or_else(|| panic!("the HLSL declares no struct {name}"));
    let body = &hlsl[start..];
    let body = &body[..body.find("};").expect("the struct ends")];
    let semantic = SEMANTIC.to_str().expect("an ASCII semantic");
    body.lines()
        .filter_map(|line| {
            let (declaration, location) = line.trim().trim_end_matches(';').split_once(" : ")?;
            let location = location.strip_prefix(semantic)?.parse().ok()?;
            let words: Vec<&str> = declaration.split_whitespace().collect();
            let ty = words.get(words.len().checked_sub(2)?)?;
            Some(((*ty).to_owned(), location))
        })
        .collect()
}

/// The name of the struct `vs_main` takes its instance in: the type of its one parameter with no
/// system-value semantic (the vertex index is `uint vertex_index : SV_VertexID`).
fn vertex_input(hlsl: &str) -> String {
    let start = hlsl.find(" vs_main(").expect("the HLSL has vs_main") + " vs_main(".len();
    let end = start + hlsl[start..].find(')').expect("the parameters end");
    let mut instances = hlsl[start..end]
        .split(',')
        .filter(|parameter| !parameter.contains(" : SV_"));
    let instance = instances.next().expect("vs_main takes an instance");
    assert!(instances.next().is_none(), "vs_main takes one instance");
    let ty = instance
        .split_whitespace()
        .next()
        .expect("a parameter has a type");
    ty.to_owned()
}

#[test]
fn the_instance_layouts_match_the_input_layouts() {
    for (kind, name) in KIND_SHADERS {
        let layout = layout_of(kind).expect("a kind with a shader has a layout");
        let elements = input_elements(layout).expect("within the element bound");
        let hlsl = checked_in_hlsl(name);
        let members = located_members(&hlsl, &vertex_input(&hlsl));
        assert_eq!(members.len(), layout.attrs.len(), "{name}: the inputs");
        for (i, (format, offset)) in layout.attrs.iter().enumerate() {
            let (dxgi, ty) = expected(*format);
            let wanted = InputElement {
                index: i as u32,
                format: dxgi,
                offset: *offset as u32,
            };
            assert_eq!(elements[i], Some(wanted), "{name}: element {i}");
            assert_eq!(members[i], (ty.to_owned(), i as u32), "{name}: input {i}");
        }
        assert!(elements[layout.attrs.len()..].iter().all(Option::is_none));
    }
}

#[test]
fn every_kind_but_glass_has_a_shader() {
    let mut kinds: Vec<usize> = KIND_SHADERS.iter().map(|(kind, _)| kind.index()).collect();
    kinds.sort_unstable();
    kinds.dedup();
    assert_eq!(kinds.len(), KIND_SHADERS.len(), "one shader a kind");
    assert!(KIND_SHADERS.iter().all(|(kind, _)| *kind != Kind::Glass));
    assert_eq!(kinds.len(), crate::scene::INSTANCE_KINDS - 1);
    assert!(layout_of(Kind::Glass).is_none());
}
