//! The Direct3D 11 renderer of 3D models. It draws what core gives it: a [`ModelFrame`] (camera,
//! light, wireframe, layers), the [`Scene`] buffers, and the uniform blocks of `lanterna_core::model3d::shader`,
//! with the bytecode that `build.rs` compiled from the one WGSL shader.
//!
//! The renderer owns its own device, separate from the one of the interface (Direct2D and
//! DirectComposition): a heavy model or a slow GPU never holds the interface's immediate context,
//! and a lost device here does not take the controls with it. It draws into a texture the caller
//! gives (the back buffer of a composition swap chain, or an offscreen texture in the tests), in
//! 4x MSAA (2x, then 1x as a fallback) with a depth buffer, resolved at the end.
//!
//! Everything runs on the thread that owns the renderer (the UI thread); creating the buffers of a
//! model needs only the device (`upload_scene`) and can run elsewhere.

mod chain;
mod cloud;
mod device;
mod gpu_scene;
mod pipeline;
mod target;
#[cfg(test)]
mod tests;
mod textures;

use lanterna_core::model3d::shader::FrameUniforms;
use lanterna_core::model3d::{BACKGROUND, DecodedTexture, ModelFrame, Scene};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_CLEAR_DEPTH, D3D11_CPU_ACCESS_WRITE,
    D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DYNAMIC,
    D3D11_VIEWPORT, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT;

pub use chain::ModelChain;
pub use device::Adapter;
pub use gpu_scene::{GpuScene, upload_scene};

use gpu_scene::VERTEX_BYTES;
use pipeline::Pipeline;
use target::Targets;

/// Largest side of a texture on Direct3D 11 feature level 11_0 (`D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION`).
pub const MAX_TEXTURE_SIDE: u32 = 16384;

/// Why a call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum D3dError {
    /// The device was removed or reset (a driver update, a GPU reset, a resume): the renderer and
    /// everything it created are to be dropped and made again.
    Lost(String),
    /// Anything else: the text says what and where.
    Failed(String),
}

impl std::fmt::Display for D3dError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            D3dError::Lost(m) | D3dError::Failed(m) => f.write_str(m),
        }
    }
}

impl D3dError {
    /// The error of a failed call: a lost device is told apart by its code.
    pub(crate) fn of(what: &str, e: &windows::core::Error) -> Self {
        use windows::Win32::Graphics::Dxgi::{
            DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
            DXGI_ERROR_DRIVER_INTERNAL_ERROR,
        };
        let message = format!("{what}: {e}");
        if [
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_DEVICE_RESET,
            DXGI_ERROR_DEVICE_HUNG,
            DXGI_ERROR_DRIVER_INTERNAL_ERROR,
        ]
        .contains(&e.code())
        {
            D3dError::Lost(message)
        } else {
            D3dError::Failed(message)
        }
    }
}

/// Wraps a COM call error with what was being done.
pub(crate) fn ctx<T>(what: &str, r: windows::core::Result<T>) -> Result<T, D3dError> {
    r.map_err(|e| D3dError::of(what, &e))
}

pub struct D3dRenderer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    software: bool,
    pipeline: Pipeline,
    frame_buffer: ID3D11Buffer,
    /// The block of the points (`b2`).
    cloud_block: ID3D11Buffer,
    scene: Option<GpuScene>,
    targets: Option<Targets>,
}

impl D3dRenderer {
    /// Creates the device (the GPU, or WARP when `adapter` says so or there is no GPU with feature
    /// level 11_0), the shaders and the fixed state.
    pub fn new(adapter: Adapter) -> Result<Self, D3dError> {
        let (device, context, software) = device::create(adapter)?;
        let pipeline = Pipeline::new(&device)?;
        let frame_buffer = ctx("frame constants", {
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: FrameUniforms::SIZE as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                ..Default::default()
            };
            let mut buffer = None;
            // SAFETY: `desc` and the out pointer live through the call.
            unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }
                .map(|()| buffer.expect("a created buffer"))
        })?;
        let cloud_block = cloud::create_block(&device)?;
        Ok(Self {
            device,
            context,
            software,
            pipeline,
            frame_buffer,
            cloud_block,
            scene: None,
            targets: None,
        })
    }

    /// The device, for creating the swap chain and the offscreen textures of the caller.
    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    /// True when the device is the software rasterizer (WARP).
    pub fn is_software(&self) -> bool {
        self.software
    }

    /// Uploads the buffers of `scene` and frees those of the model before. The textures come later,
    /// one at a time, with [`set_texture`](Self::set_texture): the mesh shows with white meanwhile.
    pub fn set_scene(&mut self, scene: &Scene) -> Result<(), D3dError> {
        self.scene = None;
        self.scene = Some(upload_scene(&self.device, scene)?);
        Ok(())
    }

    /// Frees the buffers and textures of the model; the renderer stays.
    pub fn clear_scene(&mut self) {
        self.scene = None;
    }

    #[cfg(test)]
    pub fn has_scene(&self) -> bool {
        self.scene.is_some()
    }

    /// Uploads one decoded texture with mipmaps, sRGB or not as its role says. A texture that was set
    /// before is replaced.
    pub fn set_texture(&mut self, index: usize, texture: &DecodedTexture) -> Result<(), D3dError> {
        let Some(scene) = self.scene.as_mut() else {
            return Err(D3dError::Failed("set_texture needs a scene".into()));
        };
        scene.set_texture(&self.device, &self.context, index, texture)
    }

    /// Draws `frame` into `destination`, a render-target texture of the device (BGRA or RGBA, 8 bits
    /// per channel, single sample), clearing it to the background first.
    pub fn draw(
        &mut self,
        frame: &ModelFrame,
        destination: &ID3D11Texture2D,
    ) -> Result<(), D3dError> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: plain query into a live struct.
        unsafe { destination.GetDesc(&mut desc) };
        let (width, height) = (desc.Width, desc.Height);
        if width == 0 || height == 0 {
            return Ok(());
        }
        let targets = match self.targets.take() {
            Some(t) if t.matches(width, height, desc.Format) => t,
            _ => Targets::new(&self.device, width, height, desc.Format)?,
        };
        let result = self.draw_into(frame, destination, &targets);
        self.targets = Some(targets);
        result
    }

    fn draw_into(
        &mut self,
        frame: &ModelFrame,
        destination: &ID3D11Texture2D,
        targets: &Targets,
    ) -> Result<(), D3dError> {
        let context = &self.context;
        let (rtv, dsv) = targets.views(&self.device, destination)?;
        let uniforms = FrameUniforms::new(frame, false);
        // SAFETY: the context belongs to this thread's renderer; every object bound is alive for
        // the call; the mapped block is `FrameUniforms::SIZE` bytes.
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx(
                "map the frame constants",
                context.Map(
                    &self.frame_buffer,
                    0,
                    D3D11_MAP_WRITE_DISCARD,
                    0,
                    Some(&mut mapped),
                ),
            )?;
            std::ptr::copy_nonoverlapping(
                uniforms.as_bytes().as_ptr(),
                mapped.pData.cast::<u8>(),
                FrameUniforms::SIZE,
            );
            context.Unmap(&self.frame_buffer, 0);

            context.OMSetRenderTargets(Some(&[Some(rtv.clone())]), &dsv);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: targets.width as f32,
                Height: targets.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            let [r, g, b] = BACKGROUND;
            context.ClearRenderTargetView(&rtv, &[r, g, b, 1.0]);
            context.ClearDepthStencilView(&dsv, D3D11_CLEAR_DEPTH.0, 1.0, 0);
        }
        if let Some(scene) = self.scene.as_mut() {
            let p = &self.pipeline;
            // The frame block is `b0` for both stages, whatever is drawn.
            // SAFETY: the buffer belongs to this device.
            unsafe {
                context.VSSetConstantBuffers(0, Some(&[Some(self.frame_buffer.clone())]));
                context.PSSetConstantBuffers(0, Some(&[Some(self.frame_buffer.clone())]));
            }
            bind_triangles(context, p, scene);
            scene.draw_opaque(context, p, frame)?;
            if let Some(cloud) = &scene.cloud {
                cloud.draw(
                    context,
                    p,
                    &self.cloud_block,
                    frame,
                    (targets.width, targets.height),
                )?;
                bind_triangles(context, p, scene);
            }
            scene.draw_blended(context, p, frame)?;
        }
        targets.resolve(context, destination);
        // SAFETY: plain state reset so the views are not kept bound.
        unsafe {
            context.OMSetRenderTargets(
                None,
                None::<&windows::Win32::Graphics::Direct3D11::ID3D11DepthStencilView>,
            )
        };
        Ok(())
    }

    /// Unbinds everything, sends the queued commands and lets the device release what was unbound, so the buffers of a
    /// swap chain can be resized.
    pub fn flush(&self) {
        // SAFETY: plain call on the renderer's own context.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }

    /// The immediate context, for the tests that read a texture back.
    #[cfg(test)]
    pub(crate) fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }
}

/// Sets the input assembler and the shaders to draw the triangles of `scene` (nothing for a scene
/// that is only points).
fn bind_triangles(context: &ID3D11DeviceContext, p: &Pipeline, scene: &GpuScene) {
    let (Some(vertices), Some(indices)) = (&scene.vertex_buffer, &scene.index_buffer) else {
        return;
    };
    // SAFETY: the scene's buffers and the pipeline belong to the device of `context`.
    unsafe {
        context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context.IASetInputLayout(&p.layout);
        let stride = VERTEX_BYTES as u32;
        let offset = 0u32;
        context.IASetVertexBuffers(
            0,
            1,
            Some(&Some(vertices.clone())),
            Some(&stride),
            Some(&offset),
        );
        context.IASetIndexBuffer(indices, DXGI_FORMAT_R32_UINT, 0);
        context.VSSetShader(&p.vertex_shader, None);
        context.PSSetShader(&p.pixel_shader, None);
    }
}
