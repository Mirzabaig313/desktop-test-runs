//! The glass pass's blur on Metal: the down and up pipelines of the dual Kawase blur, the level
//! textures, and the passes of a level plan over a half-size source. Only the tests build it: no
//! frame draws glass, so the source is a texture the caller fills.
//!
//! Every level is a private `RGBA8Unorm_sRGB` texture, the format whose rounding the reference
//! blur models (`testing/reference/glass/mod.rs`). A pass is a render pass of one triangle over
//! its target, which it writes whole, so the target's old pixels are never loaded. The up passes
//! write each level back in place: the level's down content is read before, by the pass down
//! from it, and Metal's hazard tracking keeps the passes of one command buffer in order.
#![cfg(test)]

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::NonNull;

use bytemuck::{Pod, Zeroable, bytes_of};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandEncoder, MTLDevice, MTLFunction, MTLLibrary,
    MTLLoadAction, MTLOrigin, MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder,
    MTLRenderPassDescriptor, MTLRenderPipelineDescriptor, MTLSamplerState, MTLSize, MTLStorageMode,
    MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};

use super::device::Device;
use super::pipelines::slots::{ATLAS_TEXTURE, LINEAR_SAMPLER, PUSH_BUFFER};
use super::pipelines::{PipelineState, compile_library};
use super::{MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED, device_error};
use crate::backend::RenderError;
use crate::geometry::Size;
use crate::testing::reference::glass::plan::{LevelPlan, MAX_BLUR_LEVELS, Pass, level_size};

type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// The MSL of the down pass, which `build.rs` writes on an Apple target.
const BLUR_DOWN_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/blur_down.metal"));

/// The MSL of the up pass.
const BLUR_UP_MSL: &str = include_str!(concat!(env!("OUT_DIR"), "/blur_up.metal"));

/// The pixel format of every level.
const LEVEL_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm_sRGB;

/// The parameters of `blur_common.wgsl`, as naga's MSL declares them: the source level's size,
/// the tap offset and a reserved word, then the region the taps stay in.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurParams {
    source_size: [f32; 2],
    offset: f32,
    reserved: f32,
    region: [f32; 4],
}

const _: () = assert!(size_of::<BlurParams>() == 32);

/// The two pipelines of the blur.
pub(crate) struct Blur {
    down: Retained<PipelineState>,
    up: Retained<PipelineState>,
}

/// The textures of a blur over a half-size source of one size: the source, which the caller
/// fills, the levels below it (`MAX_BLUR_LEVELS - 1`, made whatever the plan), and the output,
/// which holds the blurred source after [`Blur::encode`].
pub(crate) struct BlurTargets {
    half: Size,
    source: Texture,
    lower: Vec<Texture>,
    output: Texture,
}

/// The function `name` of `library`; one it lacks is `Device(METAL_ALLOCATION_FAILED)`.
fn function(
    library: &ProtocolObject<dyn MTLLibrary>,
    name: &str,
) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, RenderError> {
    library
        .newFunctionWithName(&NSString::from_str(name))
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

/// The pipeline of `source`'s `vs_main` and `fs_main`, writing one [`LEVEL_FORMAT`] attachment
/// with blending off: a pass replaces its target's pixels.
fn blur_pipeline(device: &Device, source: &str) -> Result<Retained<PipelineState>, RenderError> {
    let library = compile_library(device, source)?;
    let vertex = function(&library, "vs_main")?;
    let fragment = function(&library, "fs_main")?;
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

/// A private level texture of `size` that a pass draws into and the next one samples.
fn level_texture(device: &Device, size: Size) -> Result<Texture, RenderError> {
    // SAFETY: the descriptor is a plain value object; Metal reads the size when the texture is
    // made and checks it there.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            LEVEL_FORMAT,
            size.w as usize,
            size.h as usize,
            false,
        )
    };
    descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget);
    descriptor.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

impl BlurTargets {
    /// The textures for a half-size source of `half`. A side of 0 or above
    /// `MAX_TEXTURE_SIDE_PX` is `Device(METAL_ALLOCATION_FAILED)` before Metal is asked.
    pub(crate) fn new(device: &Device, half: Size) -> Result<BlurTargets, RenderError> {
        let usable = |side: u32| (1..=MAX_TEXTURE_SIDE_PX).contains(&side);
        if !usable(half.w) || !usable(half.h) {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        let lower = (1..MAX_BLUR_LEVELS)
            .map(|level| level_texture(device, level_size(half, level)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(BlurTargets {
            half,
            source: level_texture(device, half)?,
            lower,
            output: level_texture(device, half)?,
        })
    }

    /// The half-size source the blur reads.
    pub(crate) fn source(&self) -> &Texture {
        &self.source
    }

    /// The texture of `level` as a pass reads it: the source for level 0.
    fn read(&self, level: u8) -> &Texture {
        match level {
            0 => &self.source,
            level => &self.lower[usize::from(level) - 1],
        }
    }

    /// The texture of `level` as a pass writes it, and where the blur leaves that level: the
    /// output for level 0, so the source is kept.
    pub(crate) fn level(&self, level: u8) -> &Texture {
        match level {
            0 => &self.output,
            level => &self.lower[usize::from(level) - 1],
        }
    }
}

impl Blur {
    /// Compiles the two pipelines. A compile error is `Device` with its code.
    pub(crate) fn new(device: &Device) -> Result<Blur, RenderError> {
        Ok(Blur {
            down: blur_pipeline(device, BLUR_DOWN_MSL)?,
            up: blur_pipeline(device, BLUR_UP_MSL)?,
        })
    }

    /// Encodes the passes of `plan` over `targets`' source into `command_buffer`, sampling with
    /// `sampler` (linear, clamped to the edge, normalised coordinates: the renderer's
    /// `Pipelines::linear`). The output holds the result: a copy of the source for a plan of
    /// one level. An encoder Metal does not make is `Device(METAL_ALLOCATION_FAILED)`.
    pub(crate) fn encode(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        sampler: &ProtocolObject<dyn MTLSamplerState>,
        targets: &BlurTargets,
        plan: LevelPlan,
    ) -> Result<(), RenderError> {
        if plan.levels() == 1 {
            return copy_source(command_buffer, targets);
        }
        let offset = plan.offset_texels();
        for (pass, from) in plan.passes() {
            let to = match pass {
                Pass::Down => from + 1,
                Pass::Up => from - 1,
            };
            let pipeline = match pass {
                Pass::Down => &self.down,
                Pass::Up => &self.up,
            };
            let source = (targets.read(from), level_size(targets.half, from));
            encode_pass(
                command_buffer,
                pipeline,
                sampler,
                source,
                targets.level(to),
                offset,
            )?;
        }
        Ok(())
    }
}

/// One pass: `pipeline` reads `source` (a texture and its size) through `sampler`, with taps
/// `offset` texels apart, and writes every pixel of `target`.
fn encode_pass(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    pipeline: &PipelineState,
    sampler: &ProtocolObject<dyn MTLSamplerState>,
    (source, size): (&Texture, Size),
    target: &Texture,
    offset: f32,
) -> Result<(), RenderError> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: attachment 0 is below Metal's 8 colour attachments, and the array belongs to the
    // descriptor just made.
    let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setTexture(Some(target));
    // The triangle covers the target, so its old pixels are never needed.
    attachment.setLoadAction(MTLLoadAction::DontCare);
    attachment.setStoreAction(MTLStoreAction::Store);
    let encoder = command_buffer
        .renderCommandEncoderWithDescriptor(&pass)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
    let (w, h) = (size.w as f32, size.h as f32);
    let params = BlurParams {
        source_size: [w, h],
        offset,
        reserved: 0.0,
        region: [0.0, 0.0, w, h],
    };
    encoder.setRenderPipelineState(pipeline);
    // SAFETY: the texture and the sampler outlive the command buffer, which retains what it
    // uses until it completes; the texture and sampler indices are the slot table's, far below
    // Metal's 31 textures and 16 samplers. The parameters are 32 bytes, far below the 4 KiB
    // `setFragmentBytes` takes, copied by Metal before it returns, at `PUSH_BUFFER`, below 31.
    // The draw's 3 vertices are the count `vs_main` reads by `[[vertex_id]]`, with no buffer.
    unsafe {
        encoder.setFragmentTexture_atIndex(Some(source), usize::from(ATLAS_TEXTURE));
        encoder.setFragmentSamplerState_atIndex(Some(sampler), usize::from(LINEAR_SAMPLER));
        encoder.setFragmentBytes_length_atIndex(
            NonNull::from(bytes_of(&params)).cast::<c_void>(),
            size_of::<BlurParams>(),
            usize::from(PUSH_BUFFER),
        );
        encoder.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
    }
    encoder.endEncoding();
    Ok(())
}

/// Copies the source into the output: the blur of a plan of one level.
fn copy_source(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    targets: &BlurTargets,
) -> Result<(), RenderError> {
    let blit = command_buffer
        .blitCommandEncoder()
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
    let origin = MTLOrigin { x: 0, y: 0, z: 0 };
    let size = MTLSize {
        width: targets.half.w as usize,
        height: targets.half.h as usize,
        depth: 1,
    };
    // SAFETY: both textures were made at `half` (`BlurTargets::new`) in one format, so the region
    // lies inside both; both outlive the command buffer, which retains them.
    unsafe {
        blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
            &targets.source,
            0,
            0,
            origin,
            size,
            &targets.output,
            0,
            0,
            origin,
        );
    }
    blit.endEncoding();
    Ok(())
}
