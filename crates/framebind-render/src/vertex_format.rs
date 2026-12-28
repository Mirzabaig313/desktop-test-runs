//! The vertex attribute formats of the instance layouts, without a graphics API in the name.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VertexFormat {
    F32x4,
    F32,
    /// Four `u16`, which the shader reads as `vec4<u32>`.
    U16x4,
    U32,
}
