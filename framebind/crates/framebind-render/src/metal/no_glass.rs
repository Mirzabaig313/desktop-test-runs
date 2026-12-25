//! The glass pass of a build without the `glass` feature: it holds nothing and does nothing, so every
//! surface is drawn as its fallback quad. The methods are the ones of the real pass (`glass/mod.rs`)
//! that the renderer calls.

use std::time::Instant;

use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLPixelFormat, MTLSamplerState, MTLTexture};

use super::device::Device;
use super::encode::EncodeFrame;
use super::pipelines::PipelineState;
use crate::backend::RenderError;
use crate::color::Rgba;
use crate::damage::FrameFacts;
use crate::draw_plan::GlassForm;
use crate::geometry::Size;
use crate::glass::GlassTime;
use crate::scene::Scene;
use crate::warnings::WarningLog;

/// What the main pass draws one layer's surfaces with: nothing makes one in this build.
pub(crate) struct SurfaceDraw<'a> {
    pub(crate) pipeline: &'a PipelineState,
    pub(crate) backdrop: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) size: Size,
    pub(crate) light_blur: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) wide_blurs: &'a ProtocolObject<dyn MTLTexture>,
    pub(crate) sampler: &'a ProtocolObject<dyn MTLSamplerState>,
}

/// No glass pass.
pub(crate) struct GlassPass;

type Encoded = Result<(), RenderError>;

impl GlassPass {
    pub(crate) fn new(_format: MTLPixelFormat) -> GlassPass {
        GlassPass
    }

    pub(crate) fn limit_on(&mut self, _device: &Device, _warnings: &mut WarningLog) {}

    pub(crate) fn is_timed(&self) -> bool {
        false
    }

    pub(crate) fn note_times(
        &mut self,
        _times: [Option<GlassTime>; 2],
        _warnings: &mut WarningLog,
    ) {
    }

    pub(crate) fn begin(
        &mut self,
        _device: &Device,
        _scene: &Scene,
        _facts: FrameFacts,
        _now: Instant,
        _warnings: &mut WarningLog,
    ) -> Encoded {
        Ok(())
    }

    pub(crate) fn form(&self) -> GlassForm<'_> {
        GlassForm::Fallback
    }

    pub(crate) fn has_backdrops(&self) -> bool {
        false
    }

    pub(crate) fn encode_backdrops(
        &self,
        _command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        _frame: &EncodeFrame<'_>,
        _clear: Rgba,
    ) -> Encoded {
        Ok(())
    }

    pub(crate) fn encode_retired(
        &self,
        _command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Encoded {
        Ok(())
    }

    pub(crate) fn frame_committed(&mut self) {}

    pub(crate) fn forget_backdrops(&mut self) {}

    pub(crate) fn frame_failed(&mut self) {}

    pub(crate) fn surface_draw(&self, _layer: usize) -> Option<SurfaceDraw<'_>> {
        None
    }

    pub(crate) fn has_targets(&self) -> bool {
        false
    }

    pub(crate) fn retire_all(&mut self) {}

    pub(crate) fn drop_retired(&mut self) {}

    pub(crate) fn encode_release(
        &self,
        _command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Encoded {
        Ok(())
    }

    pub(crate) fn leak_textures(&self) {}
}
