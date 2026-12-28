//! Turns the steps of the draw plan, which all backends share, into Direct3D 11 calls. The twin of
//! `metal/encode.rs`.

use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_VIEWPORT, ID3D11Buffer, ID3D11DepthStencilView, ID3D11RenderTargetView,
    ID3D11ShaderResourceView,
};

use super::atlas;
use super::device::Gpu;
use super::pictures::Pictures;
use super::pipelines::Pipelines;
use super::push::PushBlock;
use super::shaders::DrawState;
use crate::backend::{Atlas, RenderError, TextureSlot};
use crate::color::{Rgba, to_linear_premul};
use crate::draw_plan::{
    DrawPlan, FrameLayout, GlassForm, PictureTextures, PipelineRef, PlannedFrame, Step, plan_draws,
};
use crate::frame::AtlasUse;
use crate::geometry::Size;
use crate::lines::LineRoutes;
use crate::pack::ARRAYS;
use crate::pack::opaque::Run;
use crate::pipelines::PipelineSet;
use crate::scene::{Batch, Clipped, Picture};

pub(crate) struct EncodeFrame<'a> {
    pub(crate) gpu: &'a Gpu,
    pub(crate) pipelines: &'a Pipelines,
    pub(crate) ring: &'a ID3D11Buffer,
    /// Where each ring array starts and how many instances it kept.
    pub(crate) arrays: [(u64, u32); ARRAYS],
    /// How the packer laid the frame out, and its runs when it split it.
    pub(crate) layout: (FrameLayout, &'a [Run]),
    /// The set of the colour-only pass, and the routes of its lines when it is the clamped one.
    pub(crate) set: (PipelineSet, &'a LineRoutes),
    pub(crate) batches: &'a [Batch],
    pub(crate) viewport: Size,
    /// Grey, then colour, each with its side.
    pub(crate) atlases: [Option<(&'a ID3D11ShaderResourceView, u32)>; 2],
    /// The scene's pictures, whose slots the plan reads.
    pub(crate) pictures: &'a [Clipped<Picture>],
    pub(crate) picture_slots: &'a Pictures,
}

/// Remembers the push block and the state of the last bind, so that equal ones are not set again.
struct Encoder<'a, 'f> {
    frame: &'a EncodeFrame<'f>,
    pushed: Option<PushBlock>,
    state: Option<DrawState>,
}

/// Clears `target` and sets the states every draw of the frame shares. A frame drawn with depth
/// binds `depth`, which the caller cleared.
pub(crate) fn begin_pass(
    (gpu, pipelines): (&Gpu, &Pipelines),
    target: &ID3D11RenderTargetView,
    depth: Option<&ID3D11DepthStencilView>,
    size: Size,
    clear: Rgba,
) {
    let viewport = D3D11_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: size.w as f32,
        Height: size.h as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    };
    // SAFETY: the objects are live, and the slices outlive their calls. Only the renderer uses the
    // context, which keeps references to what it binds.
    unsafe {
        let context = &gpu.context;
        context.OMSetRenderTargets(Some(&[Some(target.clone())]), depth);
        context.ClearRenderTargetView(target, &to_linear_premul(clear));
        context.RSSetViewports(Some(&[viewport]));
        context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        context.RSSetState(&pipelines.raster);
        context.VSSetConstantBuffers(0, Some(&[Some(pipelines.push.clone())]));
    }
}

/// Encodes every draw of the frame. Returns what the plan found of the pictures: the slots it drew
/// nothing for.
pub(crate) fn encode_draws(frame: &EncodeFrame<'_>) -> Result<PlannedFrame, RenderError> {
    let ((layout, runs), (set, routes)) = (frame.layout, frame.set);
    let plan = DrawPlan {
        layout,
        set,
        atlases: AtlasUse {
            grey: frame.atlases[atlas::index(Atlas::Grey)].is_some(),
            color: frame.atlases[atlas::index(Atlas::Color)].is_some(),
        },
        glass: GlassForm::Fallback,
        counts: frame.arrays.map(|(_, count)| count),
        runs,
        routes,
        textures: PictureTextures {
            pictures: frame.pictures,
            held: frame.picture_slots.held(),
        },
    };
    let mut encoder = Encoder {
        frame,
        pushed: None,
        state: None,
    };
    let mut result = Ok(());
    let planned = plan_draws(&plan, frame.batches, &mut |step| {
        if result.is_ok() {
            result = encoder.carry_out(step);
        }
    });
    result.map(|()| planned)
}

/// A plan without the glass pass has no such step, and the backend plans only with pipelines it
/// made.
fn refuse_step() -> Result<(), RenderError> {
    debug_assert!(false, "the plan has no such step for this backend");
    Err(RenderError::Unsupported("d3d step"))
}

impl Encoder<'_, '_> {
    fn carry_out(&mut self, step: Step) -> Result<(), RenderError> {
        match step {
            Step::Bind { pipeline, array } => self.bind(pipeline, array),
            Step::Draw { first, count } => {
                // SAFETY: `plan_draws` gives the `Bind` for the pipeline and the instances before
                // the draw, and `first + count` is at most the number of instances the ring kept.
                // The vertex stage makes the strip's 4 vertices from `SV_VertexID`.
                unsafe { self.frame.gpu.context.DrawInstanced(4, count, 0, first) };
                Ok(())
            }
            Step::GlyphBase(base) => self.push(&PushBlock {
                sequence_base: base,
                ..self
                    .pushed
                    .unwrap_or_else(|| PushBlock::of_bind(self.frame.viewport, None))
            }),
            Step::GlassBase(_) => refuse_step(),
            Step::Texture(slot) => self.bind_picture(slot),
        }
    }

    /// Binds what a kind draws with. A picture's texture and its push block come with the
    /// [`Step::Texture`] that follows.
    fn bind(&mut self, pipeline: PipelineRef, array: usize) -> Result<(), RenderError> {
        let frame = self.frame;
        let (Some((state, draw_state)), Some(&(offset, _))) =
            (frame.pipelines.pipeline(pipeline), frame.arrays.get(array))
        else {
            return refuse_step();
        };
        let Ok(offset) = u32::try_from(offset) else {
            return refuse_step();
        };
        let binding = pipeline.binding();
        let side = frame.atlases[atlas::index(binding.push)].map(|(_, side)| side);
        // SAFETY: `offset` is where the packer put the array inside the ring, and the stride is the
        // instance size the layout reads. The slices outlive the calls, and only the renderer uses
        // the context.
        unsafe {
            let context = &frame.gpu.context;
            context.VSSetShader(&state.vertex, None);
            context.PSSetShader(&state.pixel, None);
            context.IASetInputLayout(&state.layout);
            let buffers = [Some(frame.ring.clone())];
            context.IASetVertexBuffers(
                0,
                1,
                Some(buffers.as_ptr()),
                Some(std::ptr::from_ref(&state.stride)),
                Some(std::ptr::from_ref(&offset)),
            );
        }
        self.set_state(draw_state);
        self.push(&PushBlock::of_bind(frame.viewport, side))?;
        match binding.set {
            Some(sampled) => {
                let (view, _) = frame.atlases[atlas::index(sampled)]
                    .ok_or(RenderError::Unsupported("d3d atlas"))?;
                self.set_texture(view);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Binds the texture of `slot` and pushes its size, for the picture pipeline bound before it.
    fn bind_picture(&mut self, slot: TextureSlot) -> Result<(), RenderError> {
        // The plan gives the step only for a slot that has a texture.
        let Some((view, [width, height])) = self.frame.picture_slots.view(slot) else {
            return refuse_step();
        };
        self.push(&PushBlock::new(
            self.frame.viewport,
            [width as f32, height as f32],
        ))?;
        self.set_texture(view);
        Ok(())
    }

    fn push(&mut self, block: &PushBlock) -> Result<(), RenderError> {
        if self.pushed.as_ref() == Some(block) {
            return Ok(());
        }
        self.frame.pipelines.write_push(self.frame.gpu, block)?;
        self.pushed = Some(*block);
        Ok(())
    }

    /// Sets the blending and the depth test of `state`.
    fn set_state(&mut self, state: DrawState) {
        if self.state == Some(state) {
            return;
        }
        self.state = Some(state);
        let pipelines = self.frame.pipelines;
        // SAFETY: the states are live, and the context keeps its own references. Only the renderer
        // uses the context.
        unsafe {
            let context = &self.frame.gpu.context;
            context.OMSetBlendState(pipelines.blend_of(state), None, u32::MAX);
            context.OMSetDepthStencilState(pipelines.depth_of(state), 0);
        }
    }

    fn set_texture(&self, view: &ID3D11ShaderResourceView) {
        // SAFETY: the view is live, and the context keeps its own reference. Only the renderer uses
        // the context.
        unsafe {
            self.frame
                .gpu
                .context
                .PSSetShaderResources(0, Some(&[Some(view.clone())]));
        }
    }
}
