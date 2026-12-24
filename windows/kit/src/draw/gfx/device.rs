//! The graphics device: D3D, Direct2D and DirectComposition set-up.

use super::Result;
use super::d2d_color;
use super::fonts::Fonts;
use crate::draw::icons::Icon;
use crate::theme::{self, Color};
use std::cell::RefCell;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateDevice, ID2D1Bitmap, ID2D1DeviceContext, ID2D1LinearGradientBrush, ID2D1PathGeometry,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows_core::Interface;

pub(crate) type Gradients = RefCell<Vec<([Color; 4], ID2D1LinearGradientBrush)>>;

/// Device objects shared by every panel.
pub struct Gfx {
    _d3d: ID3D11Device,
    pub dc: ID2D1DeviceContext,
    pub dcomp: IDCompositionDevice,
    pub root: IDCompositionVisual,
    _target: IDCompositionTarget,
    pub(crate) brush: ID2D1SolidColorBrush,
    pub(crate) gradients: Gradients,
    pub(crate) icons: RefCell<[Option<ID2D1PathGeometry>; Icon::COUNT]>,
    pub fonts: Fonts,
}

impl Gfx {
    pub fn new(hwnd: HWND) -> Result<Gfx> {
        // SAFETY: standard device creation; every out parameter points to a live local.
        unsafe {
            let mut dev: Option<ID3D11Device> = None;
            let create = |driver, dev: &mut Option<ID3D11Device>| {
                D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(dev),
                    None,
                    None,
                )
            };
            if create(D3D_DRIVER_TYPE_HARDWARE, &mut dev).is_err() {
                log::warn!(target: "lanterna::ui::gfx", "hardware D3D11 device unavailable, using WARP");
                create(D3D_DRIVER_TYPE_WARP, &mut dev)?;
            }
            let d3d =
                dev.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let d2d_dev = D2D1CreateDevice(&dxgi, None)?;
            let dc = d2d_dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let target = dcomp.CreateTargetForHwnd(hwnd, true)?;
            let root = dcomp.CreateVisual()?;
            target.SetRoot(&root)?;
            let brush = dc.CreateSolidColorBrush(&d2d_color(theme::TEXT), None)?;
            let fonts = Fonts::new()?;
            Ok(Gfx {
                _d3d: d3d,
                dc,
                dcomp,
                root,
                _target: target,
                brush,
                gradients: Gradients::default(),
                icons: RefCell::new([const { None }; Icon::COUNT]),
                fonts,
            })
        }
    }

    pub fn commit(&self) -> Result<()> {
        // SAFETY: plain COM call.
        unsafe { self.dcomp.Commit() }
    }

    /// Creates a D2D bitmap from premultiplied BGRA pixels (`pitch` bytes per row).
    pub fn bitmap_from_bgra(
        &self,
        w: u32,
        h: u32,
        pixels: &[u8],
        pitch: u32,
    ) -> Result<ID2D1Bitmap> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: `pixels` holds at least `pitch * h` bytes (checked by the caller) and is only read.
        unsafe {
            self.dc
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: w,
                        height: h,
                    },
                    Some(pixels.as_ptr().cast()),
                    pitch,
                    &props,
                )?
                .cast::<ID2D1Bitmap>()
        }
    }
}
