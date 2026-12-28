//! The glass pass's MSL, written by `build.rs`, and the pipelines made from it.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLRenderPipelineDescriptor, MTLSamplerMinMagFilter, MTLSamplerState,
};

use super::super::device::Device;
use super::super::device_error;
use super::super::layout::vertex_descriptor;
use super::super::pipelines::{
    PipelineState, compile_library, entry_point, layout_of, make_pipeline, make_sampler,
};
use super::targets::{DRAWN_FORMAT, LEVEL_FORMAT};
use crate::backend::RenderError;
use crate::glass::{DEEPEST_LEVEL, Pass};
use crate::scene::Kind;

const BLUR_SHRINK_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/blur_shrink.metal"));

const BLUR_DOWN_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/blur_down.metal"));

const BLUR_UP_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/blur_up.metal"));

/// The glass surface, drawn in the main pass.
pub(crate) const GLASS_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/glass.metal"));

/// Each kind's backdrop variant, with the instances and slots of its main-pass shader. The fragment
/// stage reads the push block too.
pub(crate) const BACKDROP_MSL: [(Kind, &str); 6] = [
    (
        Kind::Shadow,
        include_str!(concat!(env!("OUT_DIR"), "/shadow_backdrop.metal")),
    ),
    (
        Kind::Quad,
        include_str!(concat!(env!("OUT_DIR"), "/quad_backdrop.metal")),
    ),
    (
        Kind::Picture,
        include_str!(concat!(env!("OUT_DIR"), "/picture_backdrop.metal")),
    ),
    (
        Kind::Line,
        include_str!(concat!(env!("OUT_DIR"), "/line_backdrop.metal")),
    ),
    (
        Kind::Glyph,
        include_str!(concat!(env!("OUT_DIR"), "/glyph_backdrop.metal")),
    ),
    (
        Kind::ColorGlyph,
        include_str!(concat!(env!("OUT_DIR"), "/color_glyph_backdrop.metal")),
    ),
];

pub(crate) struct GlassPipelines {
    surface: Retained<PipelineState>,
    /// In [`BACKDROP_MSL`]'s order.
    backdrop: Vec<Retained<PipelineState>>,
    shrink: Retained<PipelineState>,
    down: Retained<PipelineState>,
    sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    up: Retained<PipelineState>,
}

/// A pipeline with blending off: a blur pass replaces its target's pixels.
fn blur_pipeline(device: &Device, source: &str) -> Result<Retained<PipelineState>, RenderError> {
    let library = compile_library(device, source)?;
    let vertex = entry_point(&library, "vs_main")?;
    let fragment = entry_point(&library, "fs_main")?;
    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setVertexFunction(Some(&*vertex));
    descriptor.setFragmentFunction(Some(&*fragment));
    // SAFETY: index 0 is one of the 8 colour attachments Metal has.
    let attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setPixelFormat(LEVEL_FORMAT);
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .map_err(|error| device_error(&error))
}

fn instance_pipeline(
    device: &Device,
    (kind, source): (Kind, &str),
    format: MTLPixelFormat,
) -> Result<Retained<PipelineState>, RenderError> {
    let library = compile_library(device, source)?;
    let descriptor = vertex_descriptor(layout_of(kind))?;
    make_pipeline(device, &library, &descriptor, format)
}

impl GlassPipelines {
    /// `format` is the main pass's.
    pub(crate) fn new(
        device: &Device,
        format: MTLPixelFormat,
    ) -> Result<GlassPipelines, RenderError> {
        let backdrop = BACKDROP_MSL
            .iter()
            .map(|&variant| instance_pipeline(device, variant, DRAWN_FORMAT))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(GlassPipelines {
            surface: instance_pipeline(device, (Kind::Glass, GLASS_MSL), format)?,
            backdrop,
            shrink: blur_pipeline(device, BLUR_SHRINK_MSL)?,
            down: blur_pipeline(device, BLUR_DOWN_MSL)?,
            up: blur_pipeline(device, BLUR_UP_MSL)?,
            sampler: make_sampler(device, MTLSamplerMinMagFilter::Linear, DEEPEST_LEVEL - 1)?,
        })
    }

    pub(super) fn surface(&self) -> &PipelineState {
        &self.surface
    }

    /// Linear within a mip level and between two.
    pub(super) fn sampler(&self) -> &ProtocolObject<dyn MTLSamplerState> {
        &self.sampler
    }

    /// The pipeline that draws `kind` into a backdrop. Glass is drawn as its fallback quad.
    pub(super) fn backdrop(&self, kind: Kind) -> Option<&PipelineState> {
        let kind = match kind {
            Kind::Glass => Kind::Quad,
            kind => kind,
        };
        let at = BACKDROP_MSL.iter().position(|&(k, _)| k == kind)?;
        self.backdrop.get(at).map(|state| &**state)
    }

    pub(super) fn shrink(&self) -> &PipelineState {
        &self.shrink
    }

    pub(super) fn blur(&self, pass: Pass) -> &PipelineState {
        match pass {
            Pass::Down => &self.down,
            Pass::Up => &self.up,
        }
    }
}
