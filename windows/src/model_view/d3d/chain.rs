//! The swap chain that carries the picture to the window: a composition swap chain (flip model, two
//! buffers) that a DirectComposition visual shows, opaque.

use super::{D3dError, ctx};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::Interface;

pub struct ModelChain {
    chain: IDXGISwapChain1,
    size: (u32, u32),
}

impl ModelChain {
    /// A chain of `width` x `height` pixels for `device`.
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self, D3dError> {
        let (width, height) = (width.max(1), height.max(1));
        // SAFETY: plain COM calls on the device we were given.
        let chain = unsafe {
            let dxgi: IDXGIDevice = ctx("get the DXGI device", device.cast())?;
            let adapter = ctx("get the adapter", dxgi.GetAdapter())?;
            let factory: IDXGIFactory2 = ctx("get the DXGI factory", adapter.GetParent())?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: 0,
            };
            ctx(
                "create the swap chain",
                factory.CreateSwapChainForComposition(device, &desc, None),
            )?
        };
        Ok(Self {
            chain,
            size: (width, height),
        })
    }

    /// What the visual takes as its content.
    pub fn chain(&self) -> &IDXGISwapChain1 {
        &self.chain
    }

    /// The size of the buffers in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Resizes the buffers (nothing holds them between frames).
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), D3dError> {
        let size = (width.max(1), height.max(1));
        if size == self.size {
            return Ok(());
        }
        // SAFETY: no reference to a buffer of the chain is alive here.
        ctx("resize the swap chain", unsafe {
            self.chain
                .ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, Default::default())
        })?;
        self.size = size;
        Ok(())
    }

    /// The buffer to draw into now.
    pub fn back_buffer(&self) -> Result<ID3D11Texture2D, D3dError> {
        // SAFETY: plain COM call.
        ctx("get the back buffer", unsafe { self.chain.GetBuffer(0) })
    }

    /// Shows the buffer that was drawn.
    pub fn present(&self) -> Result<(), D3dError> {
        // SAFETY: plain COM call; interval 0, the window is composed by DWM.
        let hr = unsafe { self.chain.Present(0, DXGI_PRESENT(0)) };
        if hr.is_ok() {
            Ok(())
        } else {
            Err(D3dError::of("present", &windows::core::Error::from(hr)))
        }
    }
}
