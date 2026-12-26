//! The MSL text of the pipelines, and the pipelines and samplers built from it.

use objc2::available;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlendFactor, MTLBlendOperation, MTLCompileOptions, MTLDevice, MTLFunction,
    MTLLanguageVersion, MTLLibrary, MTLMathMode, MTLPixelFormat, MTLRenderPipelineDescriptor,
    MTLRenderPipelineState, MTLSamplerAddressMode, MTLSamplerDescriptor, MTLSamplerMinMagFilter,
    MTLSamplerMipFilter, MTLSamplerState, MTLVertexDescriptor,
};

use super::device::Device;
use super::layout::vertex_descriptor;
use super::{METAL_ALLOCATION_FAILED, device_error};
use crate::backend::RenderError;
use crate::pipelines::{
    COLOR_GLYPH_LAYOUT, GLASS_LAYOUT, GLYPH_LAYOUT, InstanceLayout, LINE_LAYOUT, PICTURE_LAYOUT,
    QUAD_LAYOUT, SHADOW_LAYOUT,
};
use crate::scene::Kind;

#[path = "../../shaders/slots.rs"]
pub(super) mod slots;

/// The MSL of each kind's position shader, as `(kind, shader name, text)` in the ring's kind
/// order. `build.rs` writes each text on an Apple target.
pub(crate) const MSL_SOURCES: [(Kind, &str, &str); 5] = [
    (
        Kind::Shadow,
        "shadow_position",
        include_str!(concat!(env!("OUT_DIR"), "/shadow_position.metal")),
    ),
    (
        Kind::Quad,
        "quad_position",
        include_str!(concat!(env!("OUT_DIR"), "/quad_position.metal")),
    ),
    (
        Kind::Line,
        "line",
        include_str!(concat!(env!("OUT_DIR"), "/line.metal")),
    ),
    (
        Kind::Glyph,
        "glyph_position",
        include_str!(concat!(env!("OUT_DIR"), "/glyph_position.metal")),
    ),
    (
        Kind::ColorGlyph,
        "color_glyph_position",
        include_str!(concat!(env!("OUT_DIR"), "/color_glyph_position.metal")),
    ),
];

/// The MSL of the picture shader: the position variant in colour form U, for a slot's `RGBA8Unorm`
/// texture. `build.rs` composes it from several files, so it is not one of [`MSL_SOURCES`].
pub(crate) const PICTURE_MSL: &str =
    include_str!(concat!(env!("OUT_DIR"), "/picture_position.metal"));

/// A render pipeline.
pub(crate) type PipelineState = ProtocolObject<dyn MTLRenderPipelineState>;

/// How `kind`'s instance struct feeds its pipeline: the table the Vulkan backend reads.
pub(crate) fn layout_of(kind: Kind) -> &'static InstanceLayout {
    match kind {
        Kind::Shadow => &SHADOW_LAYOUT,
        Kind::Glass => &GLASS_LAYOUT,
        Kind::Quad => &QUAD_LAYOUT,
        Kind::Picture => &PICTURE_LAYOUT,
        Kind::Line => &LINE_LAYOUT,
        Kind::Glyph => &GLYPH_LAYOUT,
        Kind::ColorGlyph => &COLOR_GLYPH_LAYOUT,
    }
}

/// Turns fast-math reordering off, so the shaders compute what the WGSL says. `mathMode` exists
/// from macOS 15 and iOS 18; below that the selector is missing, and sending it raises an
/// Objective-C exception that aborts the process, so the older `fastMathEnabled` is used there
/// (the iOS host's minimum is iOS 16).
pub(super) fn use_strict_math(options: &MTLCompileOptions) {
    if available!(
        ios = 18.0,
        macos = 15.0,
        tvos = 18.0,
        visionos = 2.0,
        watchos = 11.0,
        ..
    ) {
        options.setMathMode(MTLMathMode::Safe);
    } else {
        #[expect(
            deprecated,
            reason = "the only switch before macOS 15 and iOS 18, where mathMode does not exist"
        )]
        options.setFastMathEnabled(false);
    }
}

/// Compiles `source` (MSL 2.4, strict floating point: no fast-math reordering, so the
/// shaders compute what the WGSL says) into a library. A compile error is `Device` with the
/// error's code; its text can quote the source and is never kept.
pub(crate) fn compile_library(
    device: &Device,
    source: &str,
) -> Result<Retained<ProtocolObject<dyn MTLLibrary>>, RenderError> {
    let options = MTLCompileOptions::new();
    options.setLanguageVersion(MTLLanguageVersion::Version2_4);
    use_strict_math(&options);
    device
        .newLibraryWithSource_options_error(&NSString::from_str(source), Some(&options))
        .map_err(|error| device_error(&error))
}

/// The pipeline of `library`'s `vs_main` and `fs_main`, reading instances as `descriptor` says,
/// drawing into one `format` attachment with premultiplied "over" blending (the twin of
/// `vulkan/pipelines/mod.rs`'s `premultiplied_over`).
pub(crate) fn make_pipeline(
    device: &Device,
    library: &ProtocolObject<dyn MTLLibrary>,
    descriptor: &MTLVertexDescriptor,
    format: MTLPixelFormat,
) -> Result<Retained<PipelineState>, RenderError> {
    let vertex = entry_point(library, "vs_main")?;
    let fragment = entry_point(library, "fs_main")?;
    let pipeline = MTLRenderPipelineDescriptor::new();
    pipeline.setVertexFunction(Some(&*vertex));
    pipeline.setFragmentFunction(Some(&*fragment));
    pipeline.setVertexDescriptor(Some(descriptor));
    // SAFETY: attachment 0 is below Metal's 8 colour attachments, and the array belongs to the
    // descriptor just made.
    let attachment = unsafe { pipeline.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setPixelFormat(format);
    attachment.setBlendingEnabled(true);
    attachment.setSourceRGBBlendFactor(MTLBlendFactor::One);
    attachment.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    attachment.setRgbBlendOperation(MTLBlendOperation::Add);
    attachment.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    attachment.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    attachment.setAlphaBlendOperation(MTLBlendOperation::Add);
    device
        .newRenderPipelineStateWithDescriptor_error(&pipeline)
        .map_err(|error| device_error(&error))
}

/// The function `name` of `library`; one it lacks is `Device(METAL_ALLOCATION_FAILED)`.
pub(super) fn entry_point(
    library: &ProtocolObject<dyn MTLLibrary>,
    name: &str,
) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, RenderError> {
    library
        .newFunctionWithName(&NSString::from_str(name))
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

/// The five pipelines of [`MSL_SOURCES`], in the ring's kind order, the picture pipeline, and the two
/// samplers.
pub(crate) struct Pipelines {
    /// The target's pixel format.
    format: MTLPixelFormat,
    states: Vec<Retained<PipelineState>>,
    picture: Retained<PipelineState>,
    nearest: Retained<ProtocolObject<dyn MTLSamplerState>>,
    linear: Retained<ProtocolObject<dyn MTLSamplerState>>,
}

impl Pipelines {
    /// Compiles the six libraries and makes a pipeline of each for a target of pixel format
    /// `format` (the off-screen target's `RGBA8Unorm_sRGB`, a layer's `BGRA8Unorm_sRGB`), and the
    /// two samplers.
    pub(crate) fn new(device: &Device, format: MTLPixelFormat) -> Result<Pipelines, RenderError> {
        let build = |kind, source| {
            let library = compile_library(device, source)?;
            let descriptor = vertex_descriptor(layout_of(kind))?;
            make_pipeline(device, &library, &descriptor, format)
        };
        let mut states = Vec::with_capacity(MSL_SOURCES.len());
        for (kind, _, source) in MSL_SOURCES {
            states.push(build(kind, source)?);
        }
        let picture = build(Kind::Picture, PICTURE_MSL)?;
        let nearest = make_sampler(device, MTLSamplerMinMagFilter::Nearest, 0)?;
        let linear = make_sampler(device, MTLSamplerMinMagFilter::Linear, 0)?;
        Ok(Pipelines {
            format,
            states,
            picture,
            nearest,
            linear,
        })
    }

    /// The pixel format of the target the pipelines draw to.
    pub(crate) fn format(&self) -> MTLPixelFormat {
        self.format
    }

    /// The pipeline of `kind`, or `None` for glass, whose pipeline the glass pass makes when a frame
    /// needs it.
    pub(crate) fn state(&self, kind: Kind) -> Option<&PipelineState> {
        if kind == Kind::Picture {
            return Some(&self.picture);
        }
        let at = MSL_SOURCES.iter().position(|&(k, ..)| k == kind)?;
        self.states.get(at).map(|state| &**state)
    }

    /// The sampler the atlases and a picture at its own size are read with: the twin of `vulkan/pipelines/mod.rs`'s
    /// `atlas_sampler_info`.
    pub(crate) fn nearest(&self) -> &ProtocolObject<dyn MTLSamplerState> {
        &self.nearest
    }

    /// The sampler of glyphs and pictures drawn scaled: the twin of `vulkan/pipelines/mod.rs`'s
    /// `linear_atlas_sampler_info`.
    pub(crate) fn linear(&self) -> &ProtocolObject<dyn MTLSamplerState> {
        &self.linear
    }
}

/// A sampler with `filter` for both magnifying and minifying, clamped to the edge on all three axes,
/// with normalised coordinates, that reads mip levels 0 to `last_mip`, mixing two of them linearly; 0
/// reads no mipmap.
pub(super) fn make_sampler(
    device: &Device,
    filter: MTLSamplerMinMagFilter,
    last_mip: u8,
) -> Result<Retained<ProtocolObject<dyn MTLSamplerState>>, RenderError> {
    let descriptor = MTLSamplerDescriptor::new();
    descriptor.setMinFilter(filter);
    descriptor.setMagFilter(filter);
    descriptor.setMipFilter(if last_mip > 0 {
        MTLSamplerMipFilter::Linear
    } else {
        MTLSamplerMipFilter::NotMipmapped
    });
    descriptor.setSAddressMode(MTLSamplerAddressMode::ClampToEdge);
    descriptor.setTAddressMode(MTLSamplerAddressMode::ClampToEdge);
    descriptor.setRAddressMode(MTLSamplerAddressMode::ClampToEdge);
    descriptor.setNormalizedCoordinates(true);
    descriptor.setLodMinClamp(0.0);
    descriptor.setLodMaxClamp(f32::from(last_mip));
    device
        .newSamplerStateWithDescriptor(&descriptor)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}
