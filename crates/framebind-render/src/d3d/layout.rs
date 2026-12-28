//! The input elements of each instance layout as plain numbers, which `pipelines.rs` turns into
//! `D3D11_INPUT_ELEMENT_DESC`s. Without Windows types, so the tests run on every system.

use std::ffi::CStr;

use crate::pipelines::{
    COLOR_GLYPH_LAYOUT, GLYPH_LAYOUT, InstanceLayout, LINE_LAYOUT, PICTURE_LAYOUT, QUAD_LAYOUT,
    SHADOW_LAYOUT,
};
use crate::scene::Kind;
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

/// `None` for glass, which is drawn as its fallback quads.
pub(crate) fn layout_of(kind: Kind) -> Option<&'static InstanceLayout> {
    match kind {
        Kind::Shadow => Some(&SHADOW_LAYOUT),
        Kind::Quad => Some(&QUAD_LAYOUT),
        Kind::Picture => Some(&PICTURE_LAYOUT),
        Kind::Line => Some(&LINE_LAYOUT),
        Kind::Glyph => Some(&GLYPH_LAYOUT),
        Kind::ColorGlyph => Some(&COLOR_GLYPH_LAYOUT),
        Kind::Glass => None,
    }
}
