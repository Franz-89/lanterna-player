//! The Direct3D 11 device of the renderer: the GPU at feature level 11_0 or better, else WARP.

use super::{D3dError, ctx};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext,
};

/// Which device to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adapter {
    /// The GPU, and WARP when it cannot be had.
    Default,
    /// WARP only: the software rasterizer, the same on every machine (the tests use it).
    #[cfg_attr(not(test), allow(dead_code, reason = "only the tests ask for WARP"))]
    Warp,
}

fn create_with(
    driver: D3D_DRIVER_TYPE,
) -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    // The shader is shader model 5.0: feature level 11_0 is the least that runs it.
    let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    // SAFETY: standard device creation; the out parameters point to live locals.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(windows::Win32::Foundation::E_FAIL.into()),
    }
}

/// `(device, immediate context, software)`.
pub(super) fn create(
    adapter: Adapter,
) -> Result<(ID3D11Device, ID3D11DeviceContext, bool), D3dError> {
    if adapter == Adapter::Default {
        match create_with(D3D_DRIVER_TYPE_HARDWARE) {
            Ok((d, c)) => return Ok((d, c, false)),
            Err(e) => {
                log::warn!(target: "lanterna::model", "no hardware D3D11 device ({e}), using WARP")
            }
        }
    }
    let (d, c) = ctx(
        "create the Direct3D 11 device",
        create_with(D3D_DRIVER_TYPE_WARP),
    )?;
    Ok((d, c, true))
}
