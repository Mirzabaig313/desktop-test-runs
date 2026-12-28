//! The Direct3D 11 device and its immediate context.

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL,
    D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS,
    DXGI_GPU_PREFERENCE_MINIMUM_POWER, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1,
    IDXGIFactory6,
};
use windows::core::Interface;

use super::backend::D3dDevice;
use super::{call_error, made, max_texture_side_px};
use crate::backend::RenderError;

/// Best first. The shaders are Shader Model 4.0, which each of them runs.
const FEATURE_LEVELS: [D3D_FEATURE_LEVEL; 4] = [
    D3D_FEATURE_LEVEL_11_1,
    D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_10_0,
];

pub(crate) struct Gpu {
    pub(crate) device: ID3D11Device,
    pub(crate) context: ID3D11DeviceContext,
    /// The number of its `D3D_FEATURE_LEVEL`.
    pub(crate) level: i32,
    /// The device draws on the CPU.
    pub(crate) software: bool,
}

impl Gpu {
    pub(crate) fn open(kind: D3dDevice) -> Result<Gpu, RenderError> {
        let (adapter, driver) = match kind {
            D3dDevice::Hardware => (Some(first_adapter()?), D3D_DRIVER_TYPE_UNKNOWN),
            D3dDevice::Warp => (None, D3D_DRIVER_TYPE_WARP),
        };
        let (device, context, level) = create_device(adapter.as_ref(), driver)?;
        let software = match kind {
            D3dDevice::Warp => true,
            D3dDevice::Hardware => adapter_is_software(&device)?,
        };
        Ok(Gpu {
            device,
            context,
            level: level.0,
            software,
        })
    }

    /// The largest side of a texture or a surface this device makes.
    pub(crate) fn max_side(&self) -> u32 {
        max_texture_side_px(self.level)
    }
}

/// The adapter DXGI ranks first for minimum power. `IDXGIFactory6` exists from Windows 10 1803.
/// Before that, the first adapter listed.
fn first_adapter() -> Result<IDXGIAdapter, RenderError> {
    // SAFETY: takes no pointer.
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }.map_err(call_error)?;
    let adapter: IDXGIAdapter1 = match factory.cast::<IDXGIFactory6>() {
        // SAFETY: takes an index and a preference that DXGI defines.
        Ok(newer) => unsafe {
            newer.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)
        },
        // SAFETY: takes an index.
        Err(_) => unsafe { factory.EnumAdapters1(0) },
    }
    .map_err(call_error)?;
    adapter.cast::<IDXGIAdapter>().map_err(call_error)
}

/// A device at the best of [`FEATURE_LEVELS`], with the BGRA support that the swap chain's format
/// needs.
fn create_device(
    adapter: Option<&IDXGIAdapter>,
    driver: D3D_DRIVER_TYPE,
) -> Result<(ID3D11Device, ID3D11DeviceContext, D3D_FEATURE_LEVEL), RenderError> {
    let mut device = None;
    let mut context = None;
    let mut level = D3D_FEATURE_LEVEL::default();
    // SAFETY: the out pointers and the slice outlive the call. An adapter comes with the driver
    // type `UNKNOWN`, which Direct3D requires, and WARP with none.
    unsafe {
        D3D11CreateDevice(
            adapter,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&FEATURE_LEVELS),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut level),
            Some(&mut context),
        )
    }
    .map_err(call_error)?;
    Ok((made(device)?, made(context)?, level))
}

fn adapter_is_software(device: &ID3D11Device) -> Result<bool, RenderError> {
    let dxgi: IDXGIDevice = device.cast().map_err(call_error)?;
    // SAFETY: a getter on a live COM object.
    let adapter: IDXGIAdapter1 = unsafe { dxgi.GetAdapter() }
        .and_then(|adapter| adapter.cast())
        .map_err(call_error)?;
    // SAFETY: as above.
    let desc = unsafe { adapter.GetDesc1() }.map_err(call_error)?;
    Ok(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0)
}
