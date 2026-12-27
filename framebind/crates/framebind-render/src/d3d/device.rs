//! The Direct3D 11 device and its immediate context, on the adapter [`D3dDevice`] names, at feature
//! level 11_1 down to 10_0 ([`D3D11CreateDevice`], learn.microsoft.com: "D3D11CreateDevice function";
//! "Direct3D feature levels").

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
use super::{call_error, device_error, max_texture_side_px};
use crate::backend::RenderError;

/// The feature levels a device may have, best first: 11_1, 11_0, 10_1 and 10_0. The shaders are
/// Shader Model 4.0, which each of them runs.
const FEATURE_LEVELS: [D3D_FEATURE_LEVEL; 4] = [
    D3D_FEATURE_LEVEL_11_1,
    D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_10_0,
];

/// A device, its immediate context and what the backend reads of them.
pub(crate) struct Gpu {
    pub(crate) device: ID3D11Device,
    pub(crate) context: ID3D11DeviceContext,
    /// The feature level the device was made at, as `D3D_FEATURE_LEVEL`'s number.
    pub(crate) level: i32,
    /// The device draws on the CPU: WARP, or the Basic Render Driver of a machine with no GPU driver.
    pub(crate) software: bool,
}

impl Gpu {
    /// The device of `kind`: for `Hardware` the adapter DXGI ranks first for minimum power, which on
    /// a machine with no GPU driver is the Basic Render Driver; for `Warp`, WARP. It never makes the
    /// other kind when this one fails.
    ///
    /// # Errors
    /// `Device` with the `HRESULT` of the call that failed: no adapter, no device at any of the
    /// feature levels, or no BGRA support.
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

/// The adapter DXGI ranks first for minimum power (`IDXGIFactory6::EnumAdapterByGpuPreference`,
/// Windows 10 1803 and later), else the first adapter `IDXGIFactory1::EnumAdapters1` lists.
fn first_adapter() -> Result<IDXGIAdapter, RenderError> {
    // SAFETY: a plain call with no pointer argument; the factory is a new COM object we own.
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }.map_err(call_error)?;
    let adapter: IDXGIAdapter1 = match factory.cast::<IDXGIFactory6>() {
        // SAFETY: index 0 and a preference DXGI defines, on the factory just made.
        Ok(newer) => unsafe {
            newer.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)
        },
        // SAFETY: index 0 on the factory just made.
        Err(_) => unsafe { factory.EnumAdapters1(0) },
    }
    .map_err(call_error)?;
    adapter.cast::<IDXGIAdapter>().map_err(call_error)
}

/// A device on `adapter` (`None` for the driver type alone, as WARP is) at the best of
/// [`FEATURE_LEVELS`], with BGRA support, which the swap chain's format needs.
fn create_device(
    adapter: Option<&IDXGIAdapter>,
    driver: D3D_DRIVER_TYPE,
) -> Result<(ID3D11Device, ID3D11DeviceContext, D3D_FEATURE_LEVEL), RenderError> {
    let mut device = None;
    let mut context = None;
    let mut level = D3D_FEATURE_LEVEL::default();
    // SAFETY: the out pointers are to locals that outlive the call; the feature level slice is a
    // static array; the adapter is a live COM object, with the driver type `UNKNOWN` that an explicit
    // adapter requires, and no adapter goes with WARP's driver type; no software module is passed.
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
    match (device, context) {
        (Some(device), Some(context)) => Ok((device, context, level)),
        // A success that made no device: the code of "not implemented", never a made-up one.
        _ => Err(device_error(windows::Win32::Foundation::E_NOTIMPL.0)),
    }
}

/// Whether the adapter `device` runs on draws on the CPU (`DXGI_ADAPTER_FLAG_SOFTWARE`).
fn adapter_is_software(device: &ID3D11Device) -> Result<bool, RenderError> {
    let dxgi: IDXGIDevice = device.cast().map_err(call_error)?;
    // SAFETY: a getter on a live COM object; it returns a new reference we own.
    let adapter: IDXGIAdapter1 = unsafe { dxgi.GetAdapter() }
        .and_then(|adapter| adapter.cast())
        .map_err(call_error)?;
    // SAFETY: a getter on the live adapter, which writes the description it returns.
    let desc = unsafe { adapter.GetDesc1() }.map_err(call_error)?;
    Ok(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0)
}
