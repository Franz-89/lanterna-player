//! The buffers, material blocks and textures of the open model, and how they are drawn.

use super::pipeline::Pipeline;
use super::{D3dError, MAX_TEXTURE_SIDE, ctx};
use lanterna_core::model3d::shader::MaterialUniforms;
use lanterna_core::model3d::{
    DecodedTexture, DrawPlan, Material, ModelFrame, Run, Scene, Wrap, fit_to_limit,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC,
    D3D11_COMPARISON_NEVER, D3D11_FILTER_ANISOTROPIC, D3D11_RESOURCE_MISC_GENERATE_MIPS,
    D3D11_SAMPLER_DESC, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_TEXTURE_ADDRESS_MIRROR, D3D11_TEXTURE_ADDRESS_MODE, D3D11_TEXTURE_ADDRESS_WRAP,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11SamplerState, ID3D11ShaderResourceView,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC};

/// Bytes of a vertex of the scene, and of an index.
pub(super) const VERTEX_BYTES: usize = 36;
pub(super) const INDEX_BYTES: usize = 4;
/// Anisotropic filtering: the GL renderer asks for the same.
const ANISOTROPY: u32 = 8;

/// What the loaded model uses on the GPU.
pub struct GpuScene {
    pub(super) vertex_buffer: ID3D11Buffer,
    pub(super) index_buffer: ID3D11Buffer,
    index_count: u32,
    /// One block per material; the last slot is the default material.
    materials: Vec<ID3D11Buffer>,
    /// Scene texture index of the base colour of each material slot.
    slot_texture: Vec<Option<usize>>,
    /// Sampler (index into `samplers`) of each scene texture.
    texture_sampler: Vec<usize>,
    /// The nine combinations of the wrap modes, by [`sampler_index`].
    samplers: Vec<ID3D11SamplerState>,
    /// By scene texture index; `None` until `set_texture`.
    textures: Vec<Option<ID3D11ShaderResourceView>>,
    white: ID3D11ShaderResourceView,
    plan: DrawPlan,
}

fn buffer(
    device: &ID3D11Device,
    what: &str,
    bind: u32,
    bytes: &[u8],
) -> Result<ID3D11Buffer, D3dError> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: u32::try_from(bytes.len())
            .map_err(|_| D3dError::Failed(format!("{what}: too big for a GPU buffer")))?,
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: bind,
        ..Default::default()
    };
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: bytes.as_ptr().cast(),
        SysMemPitch: 0,
        SysMemSlicePitch: 0,
    };
    let mut out = None;
    // SAFETY: `bytes` lives through the call and holds `ByteWidth` bytes.
    ctx(what, unsafe {
        device.CreateBuffer(&desc, Some(&data), Some(&mut out))
    })?;
    out.ok_or_else(|| D3dError::Failed(format!("{what}: no buffer")))
}

/// The bytes of a slice of plain-old-data values (`Vertex`, `u32`).
fn bytes_of<T: Copy>(slice: &[T]) -> &[u8] {
    // SAFETY: `T` is `Vertex` (`repr(C)`, 36 bytes, no padding) or `u32`; every byte is a valid
    // `u8`, and the length is the slice's own size in bytes.
    unsafe { std::slice::from_raw_parts(slice.as_ptr().cast::<u8>(), size_of_val(slice)) }
}

const WRAPS: [Wrap; 3] = [Wrap::Repeat, Wrap::Clamp, Wrap::Mirror];

fn sampler_index(s: Wrap, t: Wrap) -> usize {
    let at = |w: Wrap| WRAPS.iter().position(|&x| x == w).unwrap_or(0);
    at(s) * 3 + at(t)
}

fn address(w: Wrap) -> D3D11_TEXTURE_ADDRESS_MODE {
    match w {
        Wrap::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
        Wrap::Clamp => D3D11_TEXTURE_ADDRESS_CLAMP,
        Wrap::Mirror => D3D11_TEXTURE_ADDRESS_MIRROR,
    }
}

fn sampler(device: &ID3D11Device, s: Wrap, t: Wrap) -> Result<ID3D11SamplerState, D3dError> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_ANISOTROPIC,
        AddressU: address(s),
        AddressV: address(t),
        AddressW: D3D11_TEXTURE_ADDRESS_WRAP,
        MipLODBias: 0.0,
        MaxAnisotropy: ANISOTROPY,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: f32::MAX,
    };
    let mut out = None;
    // SAFETY: descriptor and out pointer live through the call.
    ctx("create a sampler", unsafe {
        device.CreateSamplerState(&desc, Some(&mut out))
    })?;
    out.ok_or_else(|| D3dError::Failed("create a sampler: no sampler".into()))
}

/// A texture of one white texel, for the parts that have no texture.
fn white_texture(device: &ID3D11Device) -> Result<ID3D11ShaderResourceView, D3dError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: 1,
        Height: 1,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let texel = [255u8; 4];
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: texel.as_ptr().cast(),
        SysMemPitch: 4,
        SysMemSlicePitch: 0,
    };
    let mut texture = None;
    // SAFETY: the texel lives through both calls.
    unsafe {
        ctx(
            "create the white texture",
            device.CreateTexture2D(&desc, Some(&data), Some(&mut texture)),
        )?;
        let texture = texture.ok_or_else(|| D3dError::Failed("no white texture".into()))?;
        let mut view = None;
        ctx(
            "create the white texture view",
            device.CreateShaderResourceView(&texture, None, Some(&mut view)),
        )?;
        view.ok_or_else(|| D3dError::Failed("no white texture view".into()))
    }
}

/// Creates the buffers of `scene` on `device`. It needs only the device, not the immediate
/// context, so it can run on a worker thread while the window keeps answering.
pub fn upload_scene(device: &ID3D11Device, scene: &Scene) -> Result<GpuScene, D3dError> {
    if scene.vertices.is_empty() || scene.indices.len() < 3 {
        return Err(D3dError::Failed("the model has nothing to draw".into()));
    }
    let vertex_bytes = scene.vertices.len() * VERTEX_BYTES;
    let index_bytes = scene.indices.len() * INDEX_BYTES;
    if vertex_bytes > i32::MAX as usize || index_bytes > i32::MAX as usize {
        return Err(D3dError::Failed(format!(
            "the model is too big for the GPU buffers ({} vertices, {} indices)",
            scene.vertices.len(),
            scene.indices.len()
        )));
    }
    let vertex_buffer = buffer(
        device,
        "the vertices",
        D3D11_BIND_VERTEX_BUFFER.0 as u32,
        bytes_of(&scene.vertices),
    )?;
    let index_buffer = buffer(
        device,
        "the indices",
        D3D11_BIND_INDEX_BUFFER.0 as u32,
        bytes_of(&scene.indices),
    )?;
    // One block per material, and the default material after them.
    let default = Material::default();
    let slots = scene.materials.len() + 1;
    let materials = (0..slots)
        .map(|slot| {
            let material = scene.materials.get(slot).unwrap_or(&default);
            buffer(
                device,
                "a material",
                D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                MaterialUniforms::new(material).as_bytes(),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let slot_texture = (0..slots)
        .map(|slot| {
            scene
                .materials
                .get(slot)
                .and_then(|m| m.base_color_texture)
                .map(|t| t.texture as usize)
                .filter(|&t| t < scene.textures.len())
        })
        .collect();
    let texture_sampler = scene
        .textures
        .iter()
        .map(|t| sampler_index(t.wrap_s, t.wrap_t))
        .collect();
    let mut samplers = Vec::with_capacity(9);
    for s in WRAPS {
        for t in WRAPS {
            samplers.push(sampler(device, s, t)?);
        }
    }
    Ok(GpuScene {
        vertex_buffer,
        index_buffer,
        index_count: scene.indices.len() as u32,
        materials,
        slot_texture,
        texture_sampler,
        samplers,
        textures: vec![None; scene.textures.len()],
        white: white_texture(device)?,
        plan: DrawPlan::build(scene),
    })
}

/// What is bound on the pixel stage, so a run of the same material binds nothing.
struct Bound {
    slot: u32,
}

impl GpuScene {
    /// Uploads one decoded texture (`R8G8B8A8_UNORM_SRGB`, with mipmaps). A texture the GPU cannot
    /// take is shrunk, not left out.
    pub(super) fn set_texture(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        index: usize,
        texture: &DecodedTexture,
    ) -> Result<(), D3dError> {
        let (w, h) = (texture.width as usize, texture.height as usize);
        if w == 0
            || h == 0
            || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(texture.rgba.len())
        {
            return Err(D3dError::Failed(format!(
                "texture {index}: the pixels do not match {w} x {h}"
            )));
        }
        if index >= self.textures.len() {
            return Err(D3dError::Failed(format!(
                "texture {index}: the scene has {} textures",
                self.textures.len()
            )));
        }
        let shrunk = fit_to_limit(texture, MAX_TEXTURE_SIDE);
        let texture = shrunk.as_ref().unwrap_or(texture);
        let what = format!("texture {index}");
        let desc = D3D11_TEXTURE2D_DESC {
            Width: texture.width,
            Height: texture.height,
            // 0 asks for the whole chain; `GenerateMips` fills it.
            MipLevels: 0,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        };
        let mut created = None;
        // SAFETY: descriptor, pixels (rows top to bottom, `width * 4` bytes each, checked above)
        // and out pointers live through the calls; the context is the renderer's.
        let view = unsafe {
            ctx(
                &what,
                device.CreateTexture2D(&desc, None, Some(&mut created)),
            )?;
            let created = created.ok_or_else(|| D3dError::Failed(format!("{what}: no texture")))?;
            context.UpdateSubresource(
                &created,
                0,
                None,
                texture.rgba.as_ptr().cast(),
                texture.width * 4,
                0,
            );
            let mut view = None;
            ctx(
                &what,
                device.CreateShaderResourceView(&created, None, Some(&mut view)),
            )?;
            let view = view.ok_or_else(|| D3dError::Failed(format!("{what}: no view")))?;
            context.GenerateMips(&view);
            view
        };
        self.textures[index] = Some(view);
        Ok(())
    }

    /// Draws the scene with the pipeline state set up by the caller (shaders, layout, buffers,
    /// frame block): opaque and masked runs by material, then the blended runs far to near; or
    /// the hidden-line wireframe.
    pub(super) fn draw(
        &mut self,
        context: &ID3D11DeviceContext,
        p: &Pipeline,
        frame: &ModelFrame,
    ) -> Result<(), D3dError> {
        let mut bound = Bound { slot: u32::MAX };
        // SAFETY: every object bound belongs to the device of `context` and outlives the calls.
        unsafe {
            if frame.wireframe {
                // Hidden lines: the faces go into the depth buffer only, pushed back a little, then
                // the edges are drawn where they are in front.
                context.OMSetBlendState(&p.no_color, None, u32::MAX);
                context.OMSetDepthStencilState(&p.depth_write, 0);
                context.RSSetState(&p.solid_biased);
                self.bind_material(context, 0, &mut bound);
                context.DrawIndexed(self.index_count, 0, 0);
                context.OMSetBlendState(&p.opaque, None, u32::MAX);
                context.RSSetState(&p.wire);
                context.DrawIndexed(self.index_count, 0, 0);
                return Ok(());
            }
            context.RSSetState(&p.solid);
            context.OMSetBlendState(&p.opaque, None, u32::MAX);
            context.OMSetDepthStencilState(&p.depth_write, 0);
            for run in &self.plan.opaque {
                self.draw_run(context, run, &mut bound);
            }
            if !self.plan.blended.is_empty() {
                context.OMSetBlendState(&p.alpha, None, u32::MAX);
                context.OMSetDepthStencilState(&p.depth_test, 0);
                self.plan.sort_blended(frame.eye);
                for run in self.plan.sorted_blended() {
                    self.draw_run(context, run, &mut bound);
                }
            }
        }
        Ok(())
    }

    /// # Safety
    /// `context` is the renderer's, with the pipeline state set.
    unsafe fn draw_run(&self, context: &ID3D11DeviceContext, run: &Run, bound: &mut Bound) {
        // SAFETY: forwarded.
        unsafe {
            self.bind_material(context, run.slot, bound);
            context.DrawIndexed(run.index_count, run.first_index, 0);
        }
    }

    /// # Safety
    /// `context` is the renderer's.
    unsafe fn bind_material(&self, context: &ID3D11DeviceContext, slot: u32, bound: &mut Bound) {
        if bound.slot == slot {
            return;
        }
        bound.slot = slot;
        let texture = self
            .slot_texture
            .get(slot as usize)
            .copied()
            .flatten()
            .and_then(|i| {
                self.textures[i]
                    .as_ref()
                    .map(|t| (t, self.texture_sampler[i]))
            });
        let (view, sampler) =
            texture.unwrap_or((&self.white, sampler_index(Wrap::Repeat, Wrap::Repeat)));
        // SAFETY: the objects belong to the device of `context`.
        unsafe {
            context.PSSetConstantBuffers(1, Some(&[Some(self.materials[slot as usize].clone())]));
            context.PSSetShaderResources(0, Some(&[Some(view.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.samplers[sampler].clone())]));
        }
    }
}
