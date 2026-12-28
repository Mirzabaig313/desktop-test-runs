//! The vertex descriptor of an instance struct.

use objc2::rc::Retained;
use objc2_metal::{MTLVertexDescriptor, MTLVertexFormat, MTLVertexStepFunction};

use super::pipelines::slots::INSTANCE_BUFFER;
use crate::backend::RenderError;
use crate::pipelines::InstanceLayout;
use crate::vertex_format::VertexFormat;

/// Metal's limit.
const MAX_VERTEX_ATTRIBUTES: usize = 31;

pub(crate) fn vertex_format(format: VertexFormat) -> MTLVertexFormat {
    match format {
        VertexFormat::F32x4 => MTLVertexFormat::Float4,
        VertexFormat::F32 => MTLVertexFormat::Float,
        VertexFormat::U16x4 => MTLVertexFormat::UShort4,
        VertexFormat::U32 => MTLVertexFormat::UInt,
    }
}

/// One step per instance, all attributes from the instance buffer.
pub(crate) fn vertex_descriptor(
    layout: &InstanceLayout,
) -> Result<Retained<MTLVertexDescriptor>, RenderError> {
    if layout.attrs.len() > MAX_VERTEX_ATTRIBUTES {
        return Err(RenderError::Unsupported("metal vertex attributes"));
    }
    let descriptor = MTLVertexDescriptor::vertexDescriptor();
    // SAFETY: `INSTANCE_BUFFER` is below Metal's 31 buffer layouts.
    let buffer = unsafe {
        descriptor
            .layouts()
            .objectAtIndexedSubscript(usize::from(INSTANCE_BUFFER))
    };
    // SAFETY: the stride is the size of a small instance struct, from the static layout tables.
    unsafe {
        buffer.setStride(layout.stride);
        buffer.setStepRate(1);
    }
    buffer.setStepFunction(MTLVertexStepFunction::PerInstance);
    for (index, (format, offset)) in layout.attrs.iter().enumerate() {
        let format = vertex_format(*format);
        // SAFETY: `index` is below 31, checked above.
        let attribute = unsafe { descriptor.attributes().objectAtIndexedSubscript(index) };
        attribute.setFormat(format);
        // SAFETY: the offset is a field's `offset_of!`, so below the stride, and `INSTANCE_BUFFER`
        // is below Metal's 31 buffer slots.
        unsafe {
            attribute.setOffset(*offset);
            attribute.setBufferIndex(usize::from(INSTANCE_BUFFER));
        }
    }
    Ok(descriptor)
}
