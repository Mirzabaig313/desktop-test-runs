//! The Metal slots of each resource and the WGSL bindings they come from. Included by `build.rs`,
//! which tells naga where to put each binding, and by the Metal backend.

/// The instance data, which the vertex stage reads as `[[stage_in]]`.
pub const INSTANCE_BUFFER: u8 = 0;

/// The push block, for the vertex stage.
pub const PUSH_BUFFER: u8 = 1;

/// The glyph atlas.
pub const ATLAS_TEXTURE: u8 = 0;

/// The nearest sampler.
pub const NEAREST_SAMPLER: u8 = 0;

/// The linear sampler.
pub const LINEAR_SAMPLER: u8 = 1;

/// `@group(0)` binding of the atlas in the glyph shaders.
pub const ATLAS_BINDING: u32 = 0;

/// `@group(0)` binding of the nearest sampler in the glyph shaders.
pub const NEAREST_BINDING: u32 = 1;

/// `@group(0)` binding of the linear sampler in the glyph shaders.
pub const LINEAR_BINDING: u32 = 2;

/// The light blur of a glass surface.
pub const LIGHT_BLUR_TEXTURE: u8 = 1;

/// The wide blurs of a glass surface.
pub const WIDE_BLURS_TEXTURE: u8 = 2;

/// `@group(0)` binding of the light blur in `glass.wgsl`.
pub const LIGHT_BLUR_BINDING: u32 = 3;

/// `@group(0)` binding of the wide blurs in `glass.wgsl`.
pub const WIDE_BLURS_BINDING: u32 = 4;
