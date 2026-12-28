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

/// Each kind's position shader as `(kind, shader name, text)`, written by `build.rs`.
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

/// The picture shader, which `build.rs` composes from several files. It decodes the sRGB bytes
/// itself.
pub(crate) const PICTURE_MSL: &str =
    include_str!(concat!(env!("OUT_DIR"), "/picture_position.metal"));

pub(crate) type PipelineState = ProtocolObject<dyn MTLRenderPipelineState>;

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

/// The shaders must compute what the WGSL says. `mathMode` exists from macOS 15 and iOS 18, and
/// sending it to an older system raises an Objective-C exception that aborts the process.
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

/// A compile error is `Device` with its code. Its text can quote the source, so it is dropped.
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

/// A pipeline that draws instances into one `format` attachment with premultiplied "over" blending.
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
    // SAFETY: index 0 is one of the 8 colour attachments Metal has.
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

pub(super) fn entry_point(
    library: &ProtocolObject<dyn MTLLibrary>,
    name: &str,
) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, RenderError> {
    library
        .newFunctionWithName(&NSString::from_str(name))
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

/// A pipeline for every kind but glass, and the two samplers.
pub(crate) struct Pipelines {
    /// The pixel format of the target.
    format: MTLPixelFormat,
    states: Vec<Retained<PipelineState>>,
    picture: Retained<PipelineState>,
    nearest: Retained<ProtocolObject<dyn MTLSamplerState>>,
    linear: Retained<ProtocolObject<dyn MTLSamplerState>>,
}

impl Pipelines {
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

    pub(crate) fn format(&self) -> MTLPixelFormat {
        self.format
    }

    /// `None` for glass, whose pipeline belongs to the glass pass.
    pub(crate) fn state(&self, kind: Kind) -> Option<&PipelineState> {
        if kind == Kind::Picture {
            return Some(&self.picture);
        }
        let at = MSL_SOURCES.iter().position(|&(k, ..)| k == kind)?;
        self.states.get(at).map(|state| &**state)
    }

    /// For the atlases and for a picture at its own size.
    pub(crate) fn nearest(&self) -> &ProtocolObject<dyn MTLSamplerState> {
        &self.nearest
    }

    /// For glyphs and pictures drawn scaled.
    pub(crate) fn linear(&self) -> &ProtocolObject<dyn MTLSamplerState> {
        &self.linear
    }
}

/// A sampler clamped to the edge that reads mip levels 0 to `last_mip` and mixes two of them
/// linearly. With 0 it reads no mipmap.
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
