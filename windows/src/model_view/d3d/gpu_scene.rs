//! The buffers, material blocks and textures of the open model, and how they are drawn.

use super::cloud::GpuCloud;
use super::pipeline::Pipeline;
use super::textures::{self, Placeholders, sampler_index};
use super::{D3dError, ctx};
use lanterna_core::model3d::shader::MaterialUniforms;
use lanterna_core::model3d::{
    DecodedTexture, DrawPlan, Material, ModelFrame, Run, Scene, SlotBinding, Wrap, slots,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_VERTEX_BUFFER,
    D3D11_BUFFER_DESC, D3D11_SUBRESOURCE_DATA, D3D11_USAGE_IMMUTABLE, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11SamplerState, ID3D11ShaderResourceView,
};

/// Bytes of a vertex of the scene, and of an index.
pub(super) const VERTEX_BYTES: usize = 36;
pub(super) const INDEX_BYTES: usize = 4;

/// What the loaded model uses on the GPU.
pub struct GpuScene {
    /// The triangles; `None` for a scene that is only points.
    pub(super) vertex_buffer: Option<ID3D11Buffer>,
    pub(super) index_buffer: Option<ID3D11Buffer>,
    index_count: u32,
    /// The points, if the scene has any.
    pub(super) cloud: Option<GpuCloud>,
    /// One block per material; the last slot is the default material.
    materials: Vec<ID3D11Buffer>,
    /// The scene texture each of the five slots of each material names (`slots::named`).
    slot_textures: Vec<[Option<usize>; 5]>,
    /// Sampler (index into `samplers`) of each scene texture.
    texture_sampler: Vec<usize>,
    /// Whether each scene texture is read as sRGB (its role says).
    texture_srgb: Vec<bool>,
    /// The nine combinations of the wrap modes, by [`sampler_index`].
    samplers: Vec<ID3D11SamplerState>,
    /// By scene texture index; `None` until `set_texture`.
    textures: Vec<Option<ID3D11ShaderResourceView>>,
    placeholders: Placeholders,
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

/// Creates the buffers of `scene` on `device`. It needs only the device, not the immediate
/// context, so it can run on a worker thread while the window keeps answering.
pub fn upload_scene(device: &ID3D11Device, scene: &Scene) -> Result<GpuScene, D3dError> {
    if !scene.has_triangles() && scene.points.is_empty() {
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
    let triangles = scene.has_triangles();
    let vertex_buffer = triangles
        .then(|| {
            buffer(
                device,
                "the vertices",
                D3D11_BIND_VERTEX_BUFFER.0 as u32,
                bytes_of(&scene.vertices),
            )
        })
        .transpose()?;
    let index_buffer = triangles
        .then(|| {
            buffer(
                device,
                "the indices",
                D3D11_BIND_INDEX_BUFFER.0 as u32,
                bytes_of(&scene.indices),
            )
        })
        .transpose()?;
    let cloud = (!scene.points.is_empty())
        .then(|| GpuCloud::upload(device, &scene.points, scene.cloud))
        .transpose()?;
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
    let slot_textures = (0..slots)
        .map(|slot| {
            slots::named(
                scene.materials.get(slot).unwrap_or(&default),
                scene.textures.len(),
            )
        })
        .collect();
    let texture_sampler = scene
        .textures
        .iter()
        .map(|t| sampler_index(t.wrap_s, t.wrap_t))
        .collect();
    let texture_srgb = scene.textures.iter().map(|t| t.role.is_srgb()).collect();
    Ok(GpuScene {
        vertex_buffer,
        index_buffer,
        index_count: scene.indices.len() as u32,
        cloud,
        materials,
        slot_textures,
        texture_sampler,
        texture_srgb,
        samplers: textures::create_samplers(device)?,
        textures: vec![None; scene.textures.len()],
        placeholders: Placeholders::create(device)?,
        plan: DrawPlan::build(scene),
    })
}

/// What is bound on the pixel stage, so a run of the same material binds nothing.
struct Bound {
    slot: u32,
}

impl GpuScene {
    /// Uploads one decoded texture, in the format its role asks for (see [`textures::upload`]).
    pub(super) fn set_texture(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        index: usize,
        texture: &DecodedTexture,
    ) -> Result<(), D3dError> {
        let Some(srgb) = self.texture_srgb.get(index).copied() else {
            return Err(D3dError::Failed(format!(
                "texture {index}: the scene has {} textures",
                self.textures.len()
            )));
        };
        self.textures[index] = Some(textures::upload(device, context, index, texture, srgb)?);
        Ok(())
    }

    /// True when the scene has triangles to draw.
    pub(super) fn has_triangles(&self) -> bool {
        self.index_count > 0
    }

    /// Draws the opaque and masked triangles by material, with the pipeline state set up by the
    /// caller (shaders, layout, buffers, frame block); or the whole hidden-line wireframe.
    pub(super) fn draw_opaque(
        &mut self,
        context: &ID3D11DeviceContext,
        p: &Pipeline,
        frame: &ModelFrame,
    ) -> Result<(), D3dError> {
        if !self.has_triangles() {
            return Ok(());
        }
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
        }
        Ok(())
    }

    /// Draws the blended triangles far to near, after the opaque ones (and the points).
    pub(super) fn draw_blended(
        &mut self,
        context: &ID3D11DeviceContext,
        p: &Pipeline,
        frame: &ModelFrame,
    ) -> Result<(), D3dError> {
        if frame.wireframe || self.plan.blended.is_empty() {
            return Ok(());
        }
        let mut bound = Bound { slot: u32::MAX };
        // SAFETY: as in `draw_opaque`.
        unsafe {
            context.OMSetBlendState(&p.alpha, None, u32::MAX);
            context.OMSetDepthStencilState(&p.depth_test, 0);
            self.plan.sort_blended(frame.eye);
            for run in self.plan.sorted_blended() {
                self.draw_run(context, run, &mut bound);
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
        let bindings = slots::resolve(self.slot_textures[slot as usize], |i| {
            self.textures[i].is_some()
        });
        let repeat = self.samplers[sampler_index(Wrap::Repeat, Wrap::Repeat)].clone();
        let mut views: [Option<ID3D11ShaderResourceView>; 5] = Default::default();
        let mut samplers: [Option<ID3D11SamplerState>; 5] = Default::default();
        for (k, binding) in bindings.into_iter().enumerate() {
            let (view, sampler) = match binding {
                SlotBinding::Texture(i) => (
                    self.textures[i].clone(),
                    self.samplers[self.texture_sampler[i]].clone(),
                ),
                SlotBinding::Placeholder(p) => {
                    (Some(self.placeholders.get(p).clone()), repeat.clone())
                }
            };
            views[k] = view;
            samplers[k] = Some(sampler);
        }
        // SAFETY: the objects belong to the device of `context`.
        unsafe {
            context.PSSetConstantBuffers(1, Some(&[Some(self.materials[slot as usize].clone())]));
            context.PSSetShaderResources(0, Some(&views));
            context.PSSetSamplers(0, Some(&samplers));
        }
    }
}
