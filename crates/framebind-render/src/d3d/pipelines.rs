//! The shaders and input layout of each pipeline of the draw plan, and the states and the push
//! buffer they share.

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE,
    D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_ALWAYS,
    D3D11_COMPARISON_LESS, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE, D3D11_DEPTH_STENCIL_DESC,
    D3D11_DEPTH_STENCILOP_DESC, D3D11_DEPTH_WRITE_MASK, D3D11_DEPTH_WRITE_MASK_ALL,
    D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_FILL_SOLID, D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_INSTANCE_DATA, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_STENCIL_OP_KEEP,
    D3D11_USAGE_DYNAMIC, ID3D11BlendState, ID3D11Buffer, ID3D11DepthStencilState,
    ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::{BOOL, PCSTR};

use super::device::Gpu;
use super::layout::{InputElement, MAX_INPUT_ELEMENTS, SEMANTIC, input_elements, layout_of};
use super::push::PushBlock;
use super::shaders::hlsl::HLSL_SHADERS;
use super::shaders::{
    DrawState, SHADER_COUNT, ShaderGroup, bytecode, group_of, shader_of, slot_of,
};
use super::{NO_BYTECODE, call_error, made};
use crate::backend::RenderError;
use crate::draw_plan::PipelineRef;

pub(crate) struct KindPipeline {
    pub(crate) vertex: ID3D11VertexShader,
    pub(crate) pixel: ID3D11PixelShader,
    pub(crate) layout: ID3D11InputLayout,
    /// The size of the instance struct.
    pub(crate) stride: u32,
}

pub(crate) struct Pipelines {
    /// Indexed as [`HLSL_SHADERS`]. `None` for a shader of a stage that is off or failed.
    shaders: [Option<KindPipeline>; SHADER_COUNT],
    pub(crate) blend: ID3D11BlendState,
    pub(crate) raster: ID3D11RasterizerState,
    /// The constant buffer at `b0`.
    pub(crate) push: ID3D11Buffer,
    /// Without depth, then pass A's and pass B's.
    depth: [ID3D11DepthStencilState; 3],
}

impl Pipelines {
    /// Makes the position set. Refuses a build without the bytecode of any shader, so that a
    /// missing file shows on every device and not only where a stage is on.
    pub(crate) fn new(gpu: &Gpu) -> Result<Pipelines, RenderError> {
        if HLSL_SHADERS.iter().any(|name| bytecode(name).is_none()) {
            return Err(RenderError::Unsupported(NO_BYTECODE));
        }
        let mut pipelines = Pipelines {
            shaders: Default::default(),
            blend: premultiplied_over(gpu)?,
            raster: rasterizer(gpu)?,
            push: push_buffer(gpu)?,
            depth: [
                depth_state(gpu, None)?,
                depth_state(gpu, Some(D3D11_DEPTH_WRITE_MASK_ALL))?,
                depth_state(gpu, Some(D3D11_DEPTH_WRITE_MASK_ZERO))?,
            ],
        };
        pipelines.add_group(gpu, ShaderGroup::Position)?;
        Ok(pipelines)
    }

    /// Makes the shaders of `group`. After an error none of them is kept.
    pub(crate) fn add_group(&mut self, gpu: &Gpu, group: ShaderGroup) -> Result<(), RenderError> {
        let mut shaders: [Option<KindPipeline>; SHADER_COUNT] = Default::default();
        for (slot, name) in HLSL_SHADERS.iter().enumerate() {
            if group_of(slot) == group {
                shaders[slot] = Some(kind_pipeline(gpu, name)?);
            }
        }
        for (slot, pipeline) in shaders.into_iter().enumerate() {
            if pipeline.is_some() {
                self.shaders[slot] = pipeline;
            }
        }
        Ok(())
    }

    /// The shaders of `pipeline` and its state, `None` when they were not made.
    pub(crate) fn pipeline(&self, pipeline: PipelineRef) -> Option<(&KindPipeline, DrawState)> {
        let (name, state) = shader_of(pipeline)?;
        let made = self.shaders[slot_of(name)?].as_ref()?;
        Some((made, state))
    }

    /// `None` is Direct3D's default: blending off.
    pub(crate) fn blend_of(&self, state: DrawState) -> Option<&ID3D11BlendState> {
        match state {
            DrawState::Blended | DrawState::BlendedDepthTest => Some(&self.blend),
            DrawState::Flat | DrawState::FlatDepthWrite => None,
        }
    }

    pub(crate) fn depth_of(&self, state: DrawState) -> &ID3D11DepthStencilState {
        match state {
            DrawState::Blended | DrawState::Flat => &self.depth[0],
            DrawState::FlatDepthWrite => &self.depth[1],
            DrawState::BlendedDepthTest => &self.depth[2],
        }
    }

    /// With `WRITE_DISCARD` the buffer gets new memory, so a draw queued before keeps its block.
    pub(crate) fn write_push(&self, gpu: &Gpu, block: &PushBlock) -> Result<(), RenderError> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a dynamic buffer with CPU write access. The out pointer outlives the call.
        unsafe {
            gpu.context
                .Map(&self.push, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
        }
        .map_err(call_error)?;
        let bytes = bytemuck::bytes_of(block);
        // SAFETY: the buffer has the size of a `PushBlock` and stays mapped until the unmap below.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.pData.cast::<u8>(), bytes.len());
            gpu.context.Unmap(&self.push, 0);
        }
        Ok(())
    }
}

fn kind_pipeline(gpu: &Gpu, name: &str) -> Result<KindPipeline, RenderError> {
    let code = bytecode(name).ok_or(RenderError::Unsupported(NO_BYTECODE))?;
    let layout = layout_of(name).ok_or(RenderError::Unsupported("d3d shader"))?;
    let elements = input_elements(layout).ok_or(RenderError::Unsupported("d3d layout"))?;
    let descs = element_descs(&elements);
    let count = layout.attrs.len();
    let mut vertex = None;
    let mut pixel = None;
    let mut input = None;
    // SAFETY: the bytecode is FXC's for this shader, and the elements match the vertex stage's
    // inputs, which `the_instance_layouts_match_the_input_layouts` checks. The slices, the
    // semantic's C string and the out pointers outlive the calls.
    unsafe {
        gpu.device
            .CreateVertexShader(code.vertex, None, Some(&mut vertex))
            .map_err(call_error)?;
        gpu.device
            .CreatePixelShader(code.pixel, None, Some(&mut pixel))
            .map_err(call_error)?;
        gpu.device
            .CreateInputLayout(&descs[..count], code.vertex, Some(&mut input))
            .map_err(call_error)?;
    }
    Ok(KindPipeline {
        vertex: made(vertex)?,
        pixel: made(pixel)?,
        layout: made(input)?,
        stride: u32::try_from(layout.stride).map_err(|_| RenderError::Unsupported("d3d layout"))?,
    })
}

/// The entries past the layout's own are not read.
fn element_descs(
    elements: &[Option<InputElement>; MAX_INPUT_ELEMENTS],
) -> [D3D11_INPUT_ELEMENT_DESC; MAX_INPUT_ELEMENTS] {
    elements.map(|element| {
        let element = element.unwrap_or(InputElement {
            index: 0,
            format: 0,
            offset: 0,
        });
        D3D11_INPUT_ELEMENT_DESC {
            // Static, so the pointer outlives every layout made with it.
            SemanticName: PCSTR(SEMANTIC.as_ptr().cast()),
            SemanticIndex: element.index,
            Format: DXGI_FORMAT(element.format as i32),
            InputSlot: 0,
            AlignedByteOffset: element.offset,
            InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
            InstanceDataStepRate: 1,
        }
    })
}

/// Premultiplied "over" blending.
fn premultiplied_over(gpu: &Gpu) -> Result<ID3D11BlendState, RenderError> {
    let target = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: BOOL(1),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let desc = D3D11_BLEND_DESC {
        AlphaToCoverageEnable: BOOL(0),
        IndependentBlendEnable: BOOL(0),
        RenderTarget: [target; 8],
    };
    let mut state = None;
    // SAFETY: the description and the out pointer outlive the call.
    unsafe { gpu.device.CreateBlendState(&desc, Some(&mut state)) }.map_err(call_error)?;
    made(state)
}

/// No culling, since the winding of the strips is not fixed.
fn rasterizer(gpu: &Gpu) -> Result<ID3D11RasterizerState, RenderError> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: BOOL(0),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: BOOL(1),
        ScissorEnable: BOOL(0),
        MultisampleEnable: BOOL(0),
        AntialiasedLineEnable: BOOL(0),
    };
    let mut state = None;
    // SAFETY: the description and the out pointer outlive the call.
    unsafe { gpu.device.CreateRasterizerState(&desc, Some(&mut state)) }.map_err(call_error)?;
    made(state)
}

fn push_buffer(gpu: &Gpu) -> Result<ID3D11Buffer, RenderError> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: std::mem::size_of::<PushBlock>() as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    // SAFETY: the description and the out pointer outlive the call.
    unsafe { gpu.device.CreateBuffer(&desc, None, Some(&mut buffer)) }.map_err(call_error)?;
    made(buffer)
}

/// Without depth for `None`, else the test LESS with `write`. A buffer cleared to 1.0 passes a
/// later paint-order number only, as on Vulkan. No stencil.
fn depth_state(
    gpu: &Gpu,
    write: Option<D3D11_DEPTH_WRITE_MASK>,
) -> Result<ID3D11DepthStencilState, RenderError> {
    let keep = D3D11_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D11_STENCIL_OP_KEEP,
        StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
        StencilPassOp: D3D11_STENCIL_OP_KEEP,
        StencilFunc: D3D11_COMPARISON_ALWAYS,
    };
    let desc = D3D11_DEPTH_STENCIL_DESC {
        DepthEnable: BOOL(i32::from(write.is_some())),
        DepthWriteMask: write.unwrap_or(D3D11_DEPTH_WRITE_MASK_ZERO),
        DepthFunc: D3D11_COMPARISON_LESS,
        StencilEnable: BOOL(0),
        StencilReadMask: u8::MAX,
        StencilWriteMask: u8::MAX,
        FrontFace: keep,
        BackFace: keep,
    };
    let mut state = None;
    // SAFETY: the description and the out pointer outlive the call.
    unsafe { gpu.device.CreateDepthStencilState(&desc, Some(&mut state)) }.map_err(call_error)?;
    made(state)
}
