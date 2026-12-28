//! The shaders and input layout of each kind, and the states and the push buffer all of them share.

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE,
    D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CPU_ACCESS_WRITE,
    D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_INPUT_ELEMENT_DESC, D3D11_INPUT_PER_INSTANCE_DATA,
    D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_BLEND_DESC, D3D11_USAGE_DYNAMIC, ID3D11BlendState, ID3D11Buffer,
    ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::{BOOL, PCSTR};

use super::device::Gpu;
use super::layout::{InputElement, MAX_INPUT_ELEMENTS, SEMANTIC, input_elements, layout_of};
use super::push::PushBlock;
use super::shaders::{KIND_SHADERS, bytecode};
use super::{NO_BYTECODE, call_error, made};
use crate::backend::RenderError;
use crate::scene::{INSTANCE_KINDS, Kind};

pub(crate) struct KindPipeline {
    pub(crate) vertex: ID3D11VertexShader,
    pub(crate) pixel: ID3D11PixelShader,
    pub(crate) layout: ID3D11InputLayout,
    /// The size of the instance struct.
    pub(crate) stride: u32,
}

pub(crate) struct Pipelines {
    /// Indexed by `Kind::index`. Glass has none.
    kinds: [Option<KindPipeline>; INSTANCE_KINDS],
    pub(crate) blend: ID3D11BlendState,
    pub(crate) raster: ID3D11RasterizerState,
    /// The constant buffer at `b0`.
    pub(crate) push: ID3D11Buffer,
}

impl Pipelines {
    pub(crate) fn new(gpu: &Gpu) -> Result<Pipelines, RenderError> {
        let mut kinds: [Option<KindPipeline>; INSTANCE_KINDS] = Default::default();
        for (kind, name) in KIND_SHADERS {
            kinds[kind.index()] = Some(kind_pipeline(gpu, kind, name)?);
        }
        Ok(Pipelines {
            kinds,
            blend: premultiplied_over(gpu)?,
            raster: rasterizer(gpu)?,
            push: push_buffer(gpu)?,
        })
    }

    pub(crate) fn kind(&self, kind: Kind) -> Option<&KindPipeline> {
        self.kinds[kind.index()].as_ref()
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

fn kind_pipeline(gpu: &Gpu, kind: Kind, name: &str) -> Result<KindPipeline, RenderError> {
    let code = bytecode(name).ok_or(RenderError::Unsupported(NO_BYTECODE))?;
    let layout = layout_of(kind).ok_or(RenderError::Unsupported("d3d kind"))?;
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
