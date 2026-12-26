//! How an instance struct feeds a Metal pipeline: the vertex formats and the vertex descriptor.

use objc2::rc::Retained;
use objc2_metal::{MTLVertexDescriptor, MTLVertexFormat, MTLVertexStepFunction};

use super::pipelines::slots::INSTANCE_BUFFER;
use crate::backend::RenderError;
use crate::pipelines::InstanceLayout;
use crate::vertex_format::VertexFormat;

/// The attributes Metal's vertex descriptor holds.
const MAX_VERTEX_ATTRIBUTES: usize = 31;

/// The Metal format of an instance-layout attribute format.
pub(crate) fn vertex_format(format: VertexFormat) -> MTLVertexFormat {
    match format {
        VertexFormat::F32x4 => MTLVertexFormat::Float4,
        VertexFormat::F32 => MTLVertexFormat::Float,
        VertexFormat::U16x4 => MTLVertexFormat::UShort4,
        VertexFormat::U32 => MTLVertexFormat::UInt,
    }
}

/// The vertex descriptor of `layout`: attribute `i` is the layout's `i`th, read from the
/// instance buffer, one step per instance.
pub(crate) fn vertex_descriptor(
    layout: &InstanceLayout,
) -> Result<Retained<MTLVertexDescriptor>, RenderError> {
    if layout.attrs.len() > MAX_VERTEX_ATTRIBUTES {
        return Err(RenderError::Unsupported("metal vertex attributes"));
    }
    let descriptor = MTLVertexDescriptor::vertexDescriptor();
    // SAFETY: `INSTANCE_BUFFER` is below Metal's 31 buffer layouts, and the layout array
    // belongs to the descriptor just made.
    let buffer = unsafe {
        descriptor
            .layouts()
            .objectAtIndexedSubscript(usize::from(INSTANCE_BUFFER))
    };
    // SAFETY: the stride comes from the static layout tables (`pipelines.rs`): the size
    // of one small instance struct, the same stride the Vulkan backend binds; the step rate is 1.
    unsafe {
        buffer.setStride(layout.stride);
        buffer.setStepRate(1);
    }
    buffer.setStepFunction(MTLVertexStepFunction::PerInstance);
    for (index, (format, offset)) in layout.attrs.iter().enumerate() {
        let format = vertex_format(*format);
        // SAFETY: `index` is below `layout.attrs.len()`, which is at most 31 (checked above),
        // Metal's number of attributes, and the attribute array belongs to the descriptor just
        // made.
        let attribute = unsafe { descriptor.attributes().objectAtIndexedSubscript(index) };
        attribute.setFormat(format);
        // SAFETY: the offset comes from the static layout tables (`offset_of!` of a field, so
        // below the stride); the buffer index is `INSTANCE_BUFFER`, below Metal's 31 buffer
        // slots.
        unsafe {
            attribute.setOffset(*offset);
            attribute.setBufferIndex(usize::from(INSTANCE_BUFFER));
        }
    }
    Ok(descriptor)
}
