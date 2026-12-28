//! The input layouts against the shared instance layouts and the HLSL's vertex inputs.

use super::super::layout::{
    FORMAT_F32, FORMAT_F32X4, FORMAT_U16X4, FORMAT_U32, InputElement, SEMANTIC, input_elements,
    layout_of,
};
use super::super::shaders::hlsl::HLSL_SHADERS;
use super::checked_in_hlsl;
use crate::vertex_format::VertexFormat;

/// Written out here, so a change to the mapping fails.
fn expected(format: VertexFormat) -> (u32, &'static str) {
    match format {
        VertexFormat::F32x4 => (FORMAT_F32X4, "float4"),
        VertexFormat::F32 => (FORMAT_F32, "float"),
        VertexFormat::U16x4 => (FORMAT_U16X4, "uint4"),
        VertexFormat::U32 => (FORMAT_U32, "uint"),
    }
}

/// The `(type, location)` of each member of struct `name` that has a `LOC` semantic.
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

/// The `(type, location)` of each `LOC` input of `vs_main`: the members of its instance struct,
/// then the parameters of their own, as a depth variant's paint-order number.
fn vertex_inputs(hlsl: &str) -> Vec<(String, u32)> {
    let start = hlsl.find(" vs_main(").expect("the HLSL has vs_main") + " vs_main(".len();
    let end = start + hlsl[start..].find(')').expect("the parameters end");
    let semantic = SEMANTIC.to_str().expect("an ASCII semantic");
    let mut parameters = hlsl[start..end]
        .split(',')
        .map(str::trim)
        .filter(|parameter| !parameter.contains(" : SV_"));
    let instance = parameters.next().expect("vs_main takes an instance");
    let ty = instance
        .split_whitespace()
        .next()
        .expect("a parameter has a type");
    let mut inputs = located_members(hlsl, ty);
    for parameter in parameters {
        let (declaration, location) = parameter
            .split_once(" : ")
            .unwrap_or_else(|| panic!("`{parameter}` has no semantic"));
        let location = location
            .strip_prefix(semantic)
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("`{parameter}` is not a located input"));
        let ty = declaration.split_whitespace().next().expect("a type");
        inputs.push((ty.to_owned(), location));
    }
    inputs
}

#[test]
fn the_instance_layouts_match_the_input_layouts() {
    for name in HLSL_SHADERS {
        let layout = layout_of(name).unwrap_or_else(|| panic!("{name}: no layout"));
        let elements = input_elements(layout).expect("within the element bound");
        let members = vertex_inputs(&checked_in_hlsl(name));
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
fn only_the_shaders_in_the_list_have_a_layout() {
    assert!(layout_of("glass").is_none());
    assert!(layout_of("quad").is_none());
    let with_number = HLSL_SHADERS
        .iter()
        .filter(|name| name.ends_with("_depth") && **name != "glyph_depth");
    for name in with_number {
        let layout = layout_of(name).expect("a layout");
        let (format, _) = layout.attrs.last().expect("attributes");
        assert_eq!(*format, VertexFormat::U32, "{name}: the number is last");
    }
}
