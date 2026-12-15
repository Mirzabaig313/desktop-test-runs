//! The vertex attribute formats the instance layouts use, named by what they hold and with no
//! graphics API in the name. Vulkan turns them into `vk::Format`s (`vk_format`, in
//! `vulkan/pipelines/mod.rs`) and Metal into `MTLVertexFormat`s (`metal::layout::vertex_format`).

/// The format of one instance attribute: how its bytes in the instance buffer reach the shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VertexFormat {
    /// Four `f32`.
    F32x4,
    /// One `f32`.
    F32,
    /// Four `u16`, read by the shader as `vec4<u32>`.
    U16x4,
    /// One `u32`.
    U32,
}
