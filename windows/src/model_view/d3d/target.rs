//! The multisampled colour and depth targets of a frame, and the resolve into the destination.

use super::{D3dError, ctx};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_DEPTH_STENCIL, D3D11_BIND_RENDER_TARGET, D3D11_DEPTH_STENCIL_VIEW_DESC,
    D3D11_DSV_DIMENSION_TEXTURE2D, D3D11_DSV_DIMENSION_TEXTURE2DMS, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext,
    ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_D32_FLOAT, DXGI_SAMPLE_DESC,
};

/// Samples tried in order: 4x, then 2x, then none.
const SAMPLE_COUNTS: [u32; 3] = [4, 2, 1];

pub(super) struct Targets {
    pub width: u32,
    pub height: u32,
    format: DXGI_FORMAT,
    /// The multisampled colour, `None` with one sample (the destination is drawn on directly).
    color: Option<(ID3D11Texture2D, ID3D11RenderTargetView)>,
    depth_view: ID3D11DepthStencilView,
}

impl Targets {
    pub fn new(
        device: &ID3D11Device,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
    ) -> Result<Self, D3dError> {
        let samples = SAMPLE_COUNTS
            .into_iter()
            .find(|&n| {
                n == 1
                    // SAFETY: plain queries.
                    || unsafe {
                        device.CheckMultisampleQualityLevels(format, n).unwrap_or(0) > 0
                            && device
                                .CheckMultisampleQualityLevels(DXGI_FORMAT_D32_FLOAT, n)
                                .unwrap_or(0)
                                > 0
                    }
            })
            .unwrap_or(1);
        let make = |format: DXGI_FORMAT, bind: u32| -> Result<ID3D11Texture2D, D3dError> {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: samples,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: bind,
                ..Default::default()
            };
            let mut texture = None;
            // SAFETY: descriptor and out pointer live through the call.
            ctx("create a render target", unsafe {
                device.CreateTexture2D(&desc, None, Some(&mut texture))
            })?;
            texture.ok_or_else(|| D3dError::Failed("create a render target: no texture".into()))
        };
        let color = if samples > 1 {
            let texture = make(format, D3D11_BIND_RENDER_TARGET.0 as u32)?;
            let mut view = None;
            // SAFETY: the texture is ours; the out pointer lives through the call.
            ctx("create the colour view", unsafe {
                device.CreateRenderTargetView(&texture, None, Some(&mut view))
            })?;
            let view = view.ok_or_else(|| D3dError::Failed("no colour view".into()))?;
            Some((texture, view))
        } else {
            None
        };
        let depth = make(DXGI_FORMAT_D32_FLOAT, D3D11_BIND_DEPTH_STENCIL.0 as u32)?;
        let desc = D3D11_DEPTH_STENCIL_VIEW_DESC {
            Format: DXGI_FORMAT_D32_FLOAT,
            ViewDimension: if samples > 1 {
                D3D11_DSV_DIMENSION_TEXTURE2DMS
            } else {
                D3D11_DSV_DIMENSION_TEXTURE2D
            },
            ..Default::default()
        };
        let mut view = None;
        // SAFETY: the texture is ours; descriptor and out pointer live through the call.
        ctx("create the depth view", unsafe {
            device.CreateDepthStencilView(&depth, Some(&desc), Some(&mut view))
        })?;
        let depth_view = view.ok_or_else(|| D3dError::Failed("no depth view".into()))?;
        Ok(Self {
            width,
            height,
            format,
            color,
            depth_view,
        })
    }

    pub fn matches(&self, width: u32, height: u32, format: DXGI_FORMAT) -> bool {
        (self.width, self.height, self.format) == (width, height, format)
    }

    /// The views to draw into: the multisampled colour (or a view of the destination with one
    /// sample) and the depth.
    pub fn views(
        &self,
        device: &ID3D11Device,
        destination: &ID3D11Texture2D,
    ) -> Result<(ID3D11RenderTargetView, ID3D11DepthStencilView), D3dError> {
        let color = match &self.color {
            Some((_, view)) => view.clone(),
            None => {
                let mut view = None;
                // SAFETY: the destination belongs to this device.
                ctx("create the destination view", unsafe {
                    device.CreateRenderTargetView(destination, None, Some(&mut view))
                })?;
                view.ok_or_else(|| D3dError::Failed("no destination view".into()))?
            }
        };
        Ok((color, self.depth_view.clone()))
    }

    /// Resolves the multisampled colour into the destination.
    pub fn resolve(&self, context: &ID3D11DeviceContext, destination: &ID3D11Texture2D) {
        if let Some((texture, _)) = &self.color {
            // SAFETY: both textures belong to the device of `context`, same size and format.
            unsafe { context.ResolveSubresource(destination, 0, texture, 0, self.format) };
        }
    }
}
