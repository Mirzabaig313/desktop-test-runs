//! The input elements of each instance layout as plain numbers, which `pipelines.rs` turns into
//! `D3D11_INPUT_ELEMENT_DESC`s. Without Windows types, so the tests run on every system.

use std::ffi::CStr;

use crate::pipelines::{
    COLOR_GLYPH_DEPTH_LAYOUT, COLOR_GLYPH_LAYOUT, GLYPH_LAYOUT, InstanceLayout, LINE_DEPTH_LAYOUT,
    LINE_LAYOUT, OPAQUE_LAYOUT, PICTURE_DEPTH_LAYOUT, PICTURE_LAYOUT, QUAD_DEPTH_LAYOUT,
    QUAD_LAYOUT, SHADOW_DEPTH_LAYOUT, SHADOW_LAYOUT,
};
use crate::vertex_format::VertexFormat;

/// The semantic naga gives a vertex input at `@location(n)` is `LOC` with index `n`.
pub(crate) const SEMANTIC: &CStr = c"LOC";

/// The vertex inputs of feature level 10_0 (`D3D10_IA_VERTEX_INPUT_STRUCTURE_ELEMENT_COUNT`).
pub(crate) const MAX_INPUT_ELEMENTS: usize = 16;

/// `DXGI_FORMAT_R32G32B32A32_FLOAT`.
pub(crate) const FORMAT_F32X4: u32 = 2;
/// `DXGI_FORMAT_R32_FLOAT`.
pub(crate) const FORMAT_F32: u32 = 41;
/// `DXGI_FORMAT_R16G16B16A16_UINT`.
pub(crate) const FORMAT_U16X4: u32 = 12;
/// `DXGI_FORMAT_R32_UINT`.
pub(crate) const FORMAT_U32: u32 = 42;

/// One input element, read from byte `offset` of an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InputElement {
    pub(crate) index: u32,
    pub(crate) format: u32,
    pub(crate) offset: u32,
}

pub(crate) fn dxgi_format(format: VertexFormat) -> u32 {
    match format {
        VertexFormat::F32x4 => FORMAT_F32X4,
        VertexFormat::F32 => FORMAT_F32,
        VertexFormat::U16x4 => FORMAT_U16X4,
        VertexFormat::U32 => FORMAT_U32,
    }
}

/// Element `i` is attribute `i` at `@location(i)`. `None` for a layout with more than
/// [`MAX_INPUT_ELEMENTS`] attributes.
pub(crate) fn input_elements(
    layout: &InstanceLayout,
) -> Option<[Option<InputElement>; MAX_INPUT_ELEMENTS]> {
    if layout.attrs.len() > MAX_INPUT_ELEMENTS {
        return None;
    }
    let mut elements = [None; MAX_INPUT_ELEMENTS];
    for (i, (format, offset)) in layout.attrs.iter().enumerate() {
        elements[i] = Some(InputElement {
            index: u32::try_from(i).ok()?,
            format: dxgi_format(*format),
            offset: u32::try_from(*offset).ok()?,
        });
    }
    Some(elements)
}

/// The instance layout of shader `name`, `None` for a name not in the HLSL list. The Vulkan
/// backend's twins of the clamped set, the flat pipeline and pass B take the same.
pub(crate) fn layout_of(name: &str) -> Option<&'static InstanceLayout> {
    Some(match name {
        "shadow_position" | "shadow_clamped" => &SHADOW_LAYOUT,
        "quad_position" | "quad_clamped" => &QUAD_LAYOUT,
        "picture_position" | "picture_clamped" => &PICTURE_LAYOUT,
        "line" | "line_clamped" => &LINE_LAYOUT,
        // A grey glyph has no spare bytes: its depth variant reads the number from the push block.
        "glyph_position" | "glyph_clamped" | "glyph_depth" => &GLYPH_LAYOUT,
        "color_glyph_position" | "color_glyph_clamped" => &COLOR_GLYPH_LAYOUT,
        "opaque" => &OPAQUE_LAYOUT,
        "shadow_depth" => &SHADOW_DEPTH_LAYOUT,
        "quad_depth" => &QUAD_DEPTH_LAYOUT,
        "picture_depth" => &PICTURE_DEPTH_LAYOUT,
        "line_depth" | "line_clamped_depth" => &LINE_DEPTH_LAYOUT,
        "color_glyph_depth" => &COLOR_GLYPH_DEPTH_LAYOUT,
        _ => return None,
    })
}
