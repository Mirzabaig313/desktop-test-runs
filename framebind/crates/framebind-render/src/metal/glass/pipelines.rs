//! The glass pass's MSL and the pipelines made from it: the glass surface, each kind's backdrop
//! variant, the shrink and the blur's two passes.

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

/// The MSL of the pass that shrinks a page to half size, which `build.rs` writes on an Apple target.
const BLUR_SHRINK_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/blur_shrink.metal"));

/// The MSL of the blur's down pass.
const BLUR_DOWN_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/blur_down.metal"));

/// The MSL of the up pass.
const BLUR_UP_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/blur_up.metal"));

/// The MSL of the glass surface (`glass.wgsl`), drawn in the main pass from `GLASS_LAYOUT`'s
/// instances: texture slot `ATLAS_TEXTURE` is its backdrop target, `LIGHT_BLUR_TEXTURE` and
/// `WIDE_BLURS_TEXTURE` its blurs, sampler slot `LINEAR_SAMPLER` the pass's own sampler.
pub(crate) const GLASS_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/glass.metal"));

/// The MSL of each kind's backdrop variant (`shaders/backdrop.rs`), in the ring's kind order, the picture's
/// in form U. Each takes its main-pass shader's instances and slots, and its fragment stage reads the push
/// block too, at `PUSH_BUFFER`.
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

/// The pipelines of the pass.
pub(crate) struct GlassPipelines {
    surface: Retained<PipelineState>,
    /// In [`BACKDROP_MSL`]'s order.
    backdrop: Vec<Retained<PipelineState>>,
    shrink: Retained<PipelineState>,
    down: Retained<PipelineState>,
    sampler: Retained<ProtocolObject<dyn MTLSamplerState>>,
    up: Retained<PipelineState>,
}

/// The pipeline of `source`'s `vs_main` and `fs_main`, writing one [`LEVEL_FORMAT`] attachment
/// with blending off: a blur pass replaces its target's pixels.
fn blur_pipeline(device: &Device, source: &str) -> Result<Retained<PipelineState>, RenderError> {
    let library = compile_library(device, source)?;
    let vertex = entry_point(&library, "vs_main")?;
    let fragment = entry_point(&library, "fs_main")?;
    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setVertexFunction(Some(&*vertex));
    descriptor.setFragmentFunction(Some(&*fragment));
    // SAFETY: attachment 0 is below Metal's 8 colour attachments, and the array belongs to the
    // descriptor just made.
    let attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setPixelFormat(LEVEL_FORMAT);
    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .map_err(|error| device_error(&error))
}

/// The pipeline of `source`, which draws `kind`'s instances blended into a target of `format`.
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
    /// Compiles the ten libraries and makes a pipeline of each, the surface's for a main pass of
    /// `format`. A compile error is `Device` with its code.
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

    /// The pipeline of a glass surface in the main pass.
    pub(super) fn surface(&self) -> &PipelineState {
        &self.surface
    }

    /// The sampler a glass surface reads its rungs with: linear within a mip level and between two.
    pub(super) fn sampler(&self) -> &ProtocolObject<dyn MTLSamplerState> {
        &self.sampler
    }

    /// The pipeline that draws `kind` into a backdrop: glass as its fallback quad. Every kind has one.
    pub(super) fn backdrop(&self, kind: Kind) -> Option<&PipelineState> {
        let kind = match kind {
            Kind::Glass => Kind::Quad,
            kind => kind,
        };
        let at = BACKDROP_MSL.iter().position(|&(k, _)| k == kind)?;
        self.backdrop.get(at).map(|state| &**state)
    }

    /// The pipeline of the pass that shrinks a page.
    pub(super) fn shrink(&self) -> &PipelineState {
        &self.shrink
    }

    /// The pipeline of a blur pass.
    pub(super) fn blur(&self, pass: Pass) -> &PipelineState {
        match pass {
            Pass::Down => &self.down,
            Pass::Up => &self.up,
        }
    }
}
