//! Where each resource sits in the Metal pipelines, and the WGSL bindings they come from.
//! Included by `build.rs` (`#[path]`, which tells naga where to put each binding) and by the
//! Metal backend, so the generated MSL and the code that binds resources read one table.

/// The buffer slot of the instance data. It is the vertex stage's `[[stage_in]]`, filled from
/// the vertex buffer at this slot, so no MSL argument carries it.
pub const INSTANCE_BUFFER: u8 = 0;

/// The buffer slot of the push block (WGSL's `var<immediate> pc`), a vertex-stage argument.
pub const PUSH_BUFFER: u8 = 1;

/// The texture slot of the glyph atlas, in the fragment stage.
pub const ATLAS_TEXTURE: u8 = 0;

/// The sampler slot of the nearest-filter sampler, in the fragment stage.
pub const NEAREST_SAMPLER: u8 = 0;

/// The sampler slot of the linear-filter sampler, in the fragment stage.
pub const LINEAR_SAMPLER: u8 = 1;

/// The `@group(0)` binding of the atlas texture in the glyph shaders.
pub const ATLAS_BINDING: u32 = 0;

/// The `@group(0)` binding of the nearest sampler in the glyph shaders.
pub const NEAREST_BINDING: u32 = 1;

/// The `@group(0)` binding of the linear sampler in the glyph shaders.
pub const LINEAR_BINDING: u32 = 2;

/// The texture slot of the glass surface's light blur, in the fragment stage.
pub const LIGHT_BLUR_TEXTURE: u8 = 1;

/// The texture slot of the glass surface's wide blurs, in the fragment stage.
pub const WIDE_BLURS_TEXTURE: u8 = 2;

/// The `@group(0)` binding of the light blur in `glass.wgsl`.
pub const LIGHT_BLUR_BINDING: u32 = 3;

/// The `@group(0)` binding of the wide blurs in `glass.wgsl`.
pub const WIDE_BLURS_BINDING: u32 = 4;
