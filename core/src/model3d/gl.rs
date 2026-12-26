//! The OpenGL renderer of 3D models: OpenGL 3.2 core, or OpenGL ES 3.0, through `glow`. One code
//! path draws in the Linux app (GTK's `GtkGLArea`) and the macOS app (the `CAOpenGLLayer`, called
//! through UniFFI); the Windows app has its own Direct3D 11 renderer and the same shader
//! ([`shader`](super::shader)).
//!
//! The host owns the context. Every method needs it current, and every method puts back all the
//! GL state it touched (see `gl_pass::state::SavedState`), because mpv's render context and the toolkit use
//! the same context.
//!
//! # Conventions
//!
//! - Vertical orientation: [`GlRenderer::draw`] gives the picture the way a normal GL render has it:
//!   the first row of the target is the bottom of the picture. That is what `GtkGLArea` and the
//!   macOS layer want, the same as mpv's `flip_y = true` that both apps pass for their on-screen
//!   framebuffer. A target whose first row is the top (the Linux dmabuf path, where mpv is asked
//!   *not* to flip) takes [`GlRenderer::draw_flipped`].
//! - Depth: OpenGL clip space, `-1..1` ([`DepthRange::MinusOneToOne`](super::DepthRange)), depth
//!   test `LESS`, cleared to 1. Nothing is culled; see `model.wgsl` for why.
//! - Colour: the picture is drawn in a multisampled framebuffer of plain `RGBA8`, with colours
//!   already sRGB-encoded by the shader, then copied (resolved) to the host's framebuffer. The
//!   background is [`BACKGROUND`](super::BACKGROUND), opaque.
//! - Order: opaque and masked parts first (grouped by material), then the blended parts far to near
//!   by the centre of each part, without writing depth. Sorting is per part, not per triangle.
#![allow(unsafe_code)]

use std::ffi::c_void;

use glow::HasContext;

use super::scene::{TextureRole, Wrap};
use super::shader::{self, FrameUniforms, MaterialUniforms, glsl_layout};
use super::slots::{self, SlotBinding};
use super::{BACKGROUND, DecodedTexture, Material, ModelFrame, Scene};

mod points;
mod target;
mod textures;

use super::plan::{DrawPlan, Run};
use crate::gl_pass::state::{SavedState, TEXTURE_UNITS, set_clean};
use points::{Cloud, PointProgram};
use target::{Target, drain_errors};
use textures::{ANISOTROPY, MAX_TEXTURE_MAX_ANISOTROPY, Placeholders};

/// Bytes of a vertex of the scene, and of an index.
const VERTEX_BYTES: usize = 36;
const INDEX_BYTES: usize = 4;
/// The frame and material blocks sit on these uniform buffer binding points (the WGSL groups).
const FRAME_POINT: u32 = 0;
const MATERIAL_POINT: u32 = 1;

/// What the loaded model uses on the GPU.
struct Uploaded {
    vertex_buffer: glow::Buffer,
    index_buffer: glow::Buffer,
    index_count: i32,
    /// Every material block, `material_stride` bytes apart; the last slot is the default material.
    material_buffer: glow::Buffer,
    material_stride: i32,
    plan: DrawPlan,
    /// The scene texture each slot of each material names (the last material is the default one).
    slot_textures: Vec<[Option<usize>; 5]>,
    /// Wrap modes and role of each scene texture.
    wraps: Vec<(Wrap, Wrap)>,
    roles: Vec<TextureRole>,
    /// GL textures by scene texture index; `None` until `set_texture`.
    textures: Vec<Option<glow::Texture>>,
    /// Edges of the triangles as line indices, built the first time wireframe is drawn on ES.
    edges: Edges,
    /// The points of the scene, if it has any.
    cloud: Option<Cloud>,
}

/// The line indices of the wireframe on ES, built the first time they are needed.
enum Edges {
    Unbuilt,
    /// Building failed: not tried again for this scene.
    Failed,
    Ready(glow::Buffer, i32),
}

pub struct GlRenderer {
    gl: glow::Context,
    es: bool,
    program: glow::Program,
    samplers: Vec<Option<glow::UniformLocation>>,
    vao: glow::VertexArray,
    frame_buffer: glow::Buffer,
    placeholders: Placeholders,
    max_texture_size: i32,
    anisotropy: Option<f32>,
    uniform_alignment: i32,
    copy_program: glow::Program,
    copy_sampler: Option<glow::UniformLocation>,
    copy_vao: glow::VertexArray,
    /// The shader of the points, built when the first scene with points is loaded.
    points: Option<PointProgram>,
    scene: Option<Uploaded>,
    target: Option<Target>,
    deleted: bool,
}

impl GlRenderer {
    /// Builds the renderer on the context that is current. `get_proc` is the host's
    /// `get_proc_address` (the one mpv's render API is given too).
    ///
    /// Fails, with a message fit for a log, when the context is older than OpenGL 3.2 (OpenGL ES 3.0)
    /// or a function is missing or the shader does not build.
    ///
    /// # Safety
    /// The context must be current on this thread, and `get_proc` must return the addresses of
    /// that context's functions (null for an unknown name).
    pub unsafe fn new(mut get_proc: impl FnMut(&str) -> *const c_void) -> Result<Self, String> {
        for name in [
            "glGenVertexArrays",
            "glBindBufferRange",
            "glGetUniformBlockIndex",
            "glBlitFramebuffer",
            "glRenderbufferStorageMultisample",
            "glGetStringi",
        ] {
            if get_proc(name).is_null() {
                return Err(format!("the OpenGL function {name} is missing"));
            }
        }
        // SAFETY: the caller promises the context and the loader.
        let gl = unsafe { glow::Context::from_loader_function(|name| get_proc(name)) };
        let version = gl.version();
        let es = version.is_embedded;
        let supported = if es {
            version.major >= 3
        } else {
            (version.major, version.minor) >= (3, 2)
        };
        if !supported {
            return Err(format!(
                "OpenGL {}{}.{} is too old: 3D models need OpenGL 3.2 or OpenGL ES 3.0",
                if es { "ES " } else { "" },
                version.major,
                version.minor
            ));
        }
        // SAFETY: the context is current.
        let parts = unsafe {
            let saved = SavedState::save(&gl, es);
            drain_errors(&gl);
            let parts = Parts::create(&gl, es);
            saved.restore(&gl);
            parts
        }?;
        Ok(Self {
            gl,
            es,
            program: parts.program,
            samplers: parts.samplers,
            vao: parts.vao,
            frame_buffer: parts.frame_buffer,
            placeholders: parts.placeholders,
            max_texture_size: parts.max_texture_size,
            anisotropy: parts.anisotropy,
            uniform_alignment: parts.uniform_alignment,
            copy_program: parts.copy_program,
            copy_sampler: parts.copy_sampler,
            copy_vao: parts.copy_vao,
            points: None,
            scene: None,
            target: None,
            deleted: false,
        })
    }

    /// True for an OpenGL ES context.
    pub fn is_embedded(&self) -> bool {
        self.es
    }

    /// Uploads the model: the vertex and index buffers as they are (static draw) and one uniform
    /// block per material. Textures stay the 1x1 white one until [`set_texture`](Self::set_texture).
    /// Replaces the model that was loaded.
    ///
    /// Fails when the model is too big for the buffers (more than 2 GiB of vertices or of
    /// indices) or the GPU runs out of memory; the renderer is then empty, not broken.
    ///
    /// # Safety
    /// The context given to [`new`](Self::new) must be current.
    pub unsafe fn set_scene(&mut self, scene: &Scene) -> Result<(), String> {
        // SAFETY: the context is current (caller); the objects are ours.
        unsafe {
            self.release_scene();
            let vertex_bytes = scene.vertices.len() * VERTEX_BYTES;
            let index_bytes = scene.indices.len() * INDEX_BYTES;
            if !scene.has_triangles() && scene.points.is_empty() {
                return Err("the model has nothing to draw".into());
            }
            if vertex_bytes > i32::MAX as usize || index_bytes > i32::MAX as usize {
                return Err(format!(
                    "the model is too big for the GPU buffers ({} vertices, {} indices)",
                    scene.vertices.len(),
                    scene.indices.len()
                ));
            }
            let saved = SavedState::save(&self.gl, self.es);
            drain_errors(&self.gl);
            if !scene.points.is_empty() && self.points.is_none() {
                match PointProgram::create(&self.gl, self.es) {
                    Ok(program) => self.points = Some(program),
                    // A context that cannot instance: the triangles still show, a cloud alone
                    // is refused.
                    Err(e) if !scene.has_triangles() => {
                        saved.restore(&self.gl);
                        return Err(e);
                    }
                    Err(_) => {}
                }
            }
            let uploaded = self.upload(scene, vertex_bytes, index_bytes);
            saved.restore(&self.gl);
            self.scene = Some(uploaded?);
            Ok(())
        }
    }

    unsafe fn upload(
        &self,
        scene: &Scene,
        vertex_bytes: usize,
        index_bytes: usize,
    ) -> Result<Uploaded, String> {
        let gl = &self.gl;
        let mut created: Vec<glow::Buffer> = Vec::new();
        // SAFETY: the context is current (caller); `bytes_of` views plain-old-data slices.
        let result = (|| unsafe {
            let new_buffer = |created: &mut Vec<glow::Buffer>| -> Result<glow::Buffer, String> {
                let b = gl.create_buffer()?;
                created.push(b);
                Ok(b)
            };
            gl.bind_vertex_array(Some(self.vao));
            let vertex_buffer = new_buffer(&mut created)?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vertex_buffer));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytes_of(&scene.vertices[..], vertex_bytes),
                glow::STATIC_DRAW,
            );
            let stride = VERTEX_BYTES as i32;
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 12);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 24);
            gl.vertex_attrib_pointer_f32(3, 4, glow::UNSIGNED_BYTE, true, stride, 32);
            for location in 0..4 {
                gl.enable_vertex_attrib_array(location);
            }
            let index_buffer = new_buffer(&mut created)?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(index_buffer));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                bytes_of(&scene.indices[..], index_bytes),
                glow::STATIC_DRAW,
            );
            check_memory(gl, "the model")?;

            // One block per material, and the default material after them.
            let used = MaterialUniforms::SIZE;
            let align = self.uniform_alignment as usize;
            let stride_bytes = used.div_ceil(align) * align;
            let slots = scene.materials.len() + 1;
            let total = slots
                .checked_mul(stride_bytes)
                .filter(|&t| t <= i32::MAX as usize)
                .ok_or("the materials do not fit a GPU buffer")?;
            let mut blocks = vec![0u8; total];
            let default = Material::default();
            for (slot, chunk) in blocks.chunks_exact_mut(stride_bytes).enumerate() {
                let material = scene.materials.get(slot).unwrap_or(&default);
                chunk[..used].copy_from_slice(MaterialUniforms::new(material).as_bytes());
            }
            let material_buffer = new_buffer(&mut created)?;
            gl.bind_buffer(glow::UNIFORM_BUFFER, Some(material_buffer));
            gl.buffer_data_u8_slice(glow::UNIFORM_BUFFER, &blocks, glow::STATIC_DRAW);
            check_memory(gl, "the materials")?;

            let cloud = if scene.points.is_empty() || self.points.is_none() {
                None
            } else {
                Some(Cloud::upload(gl, &scene.points, scene.cloud, &mut created)?)
            };

            let slot_textures = (0..slots)
                .map(|slot| {
                    slots::named(
                        scene.materials.get(slot).unwrap_or(&default),
                        scene.textures.len(),
                    )
                })
                .collect();
            Ok(Uploaded {
                vertex_buffer,
                index_buffer,
                index_count: scene.indices.len() as i32,
                material_buffer,
                material_stride: stride_bytes as i32,
                plan: DrawPlan::build(scene),
                slot_textures,
                wraps: scene
                    .textures
                    .iter()
                    .map(|t| (t.wrap_s, t.wrap_t))
                    .collect(),
                roles: scene.textures.iter().map(|t| t.role).collect(),
                textures: vec![None; scene.textures.len()],
                edges: Edges::Unbuilt,
                cloud,
            })
        })();
        if result.is_err() {
            // SAFETY: the buffers were created above and nothing else uses them.
            unsafe {
                for b in created {
                    gl.delete_buffer(b);
                }
            }
        }
        result
    }

    /// Uploads one decoded texture (`SRGB8_ALPHA8` for colour and glow, `RGBA8` for the others;
    /// mipmaps, anisotropic filtering when the GPU has it). Call it later, one texture at a time, as they are decoded: the mesh shows with white in
    /// place of a texture that has not arrived (see [`slots`](super::slots)). A texture that was set
    /// before is replaced.
    ///
    /// # Safety
    /// The context given to [`new`](Self::new) must be current.
    pub unsafe fn set_texture(
        &mut self,
        index: usize,
        texture: &DecodedTexture,
    ) -> Result<(), String> {
        let (w, h) = (texture.width as usize, texture.height as usize);
        if w == 0
            || h == 0
            || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(texture.rgba.len())
        {
            return Err(format!(
                "texture {index}: the pixels do not match {w} x {h}"
            ));
        }
        // A texture the GPU cannot take is shrunk, not left out.
        let shrunk = super::fit_to_limit(texture, self.max_texture_size as u32);
        let texture = shrunk.as_ref().unwrap_or(texture);
        let Some(up) = self.scene.as_mut() else {
            return Err("set_texture needs a scene".into());
        };
        let (Some(wrap), Some(role)) = (up.wraps.get(index).copied(), up.roles.get(index).copied())
        else {
            return Err(format!(
                "texture {index}: the scene has {} textures",
                up.wraps.len()
            ));
        };
        let gl = &self.gl;
        // SAFETY: the context is current (caller); the texture is ours.
        unsafe {
            let saved = SavedState::save(gl, self.es);
            drain_errors(gl);
            let result = textures::upload(gl, texture, role, wrap, self.anisotropy);
            saved.restore(gl);
            let t = result.map_err(|e| format!("texture {index}: {e}"))?;
            if let Some(old) = up.textures[index].replace(t) {
                gl.delete_texture(old);
            }
        }
        Ok(())
    }

    /// Draws the picture into framebuffer `fbo` (0 is the default framebuffer), `width` x `height`
    /// pixels, first row at the bottom (see the module docs). Clears to
    /// [`BACKGROUND`](super::BACKGROUND), so a renderer without a scene draws the empty view.
    ///
    /// Everything the draw changes in the context is put back. An error means the picture could not
    /// be drawn (a size the GPU cannot hold, no memory); the next call tries again.
    ///
    /// # Safety
    /// The context given to [`new`](Self::new) must be current, and `fbo` must be a framebuffer of
    /// it, at least `width` x `height` pixels.
    pub unsafe fn draw(
        &mut self,
        frame: &ModelFrame,
        fbo: u32,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        // SAFETY: forwarded.
        unsafe { self.draw_oriented(frame, fbo, width, height, false) }
    }

    /// Like [`draw`](Self::draw) for a target whose first row is the top of the picture.
    ///
    /// # Safety
    /// As [`draw`](Self::draw).
    pub unsafe fn draw_flipped(
        &mut self,
        frame: &ModelFrame,
        fbo: u32,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        // SAFETY: forwarded.
        unsafe { self.draw_oriented(frame, fbo, width, height, true) }
    }

    unsafe fn draw_oriented(
        &mut self,
        frame: &ModelFrame,
        fbo: u32,
        width: u32,
        height: u32,
        flip: bool,
    ) -> Result<(), String> {
        let (w, h) = (
            i32::try_from(width).unwrap_or(0),
            i32::try_from(height).unwrap_or(0),
        );
        // SAFETY: the context is current (caller).
        unsafe {
            let saved = SavedState::save(&self.gl, self.es);
            // Errors the host left pending are not ours; ours must not reach the host.
            drain_errors(&self.gl);
            set_clean(&self.gl, self.es);
            let result = self.draw_inner(frame, fbo, w, h, flip);
            let error = self.gl.get_error();
            drain_errors(&self.gl);
            saved.restore(&self.gl);
            match result {
                Ok(()) if error != glow::NO_ERROR => {
                    Err(format!("OpenGL error {error:#x} while drawing the model"))
                }
                other => other,
            }
        }
    }

    unsafe fn draw_inner(
        &mut self,
        frame: &ModelFrame,
        fbo: u32,
        width: i32,
        height: i32,
        flip: bool,
    ) -> Result<(), String> {
        // SAFETY: the context is current (caller); every object used is ours or the host's `fbo`.
        unsafe {
            let gl = &self.gl;
            if self
                .target
                .as_ref()
                .is_none_or(|t| (t.width, t.height) != (width, height))
            {
                if let Some(old) = self.target.take() {
                    old.delete(gl);
                }
                self.target = Some(Target::new(gl, width, height)?);
            }
            let target_fbo = self.target.as_ref().ok_or("no framebuffer")?.fbo;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(target_fbo));
            gl.viewport(0, 0, width, height);
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::STENCIL_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            gl.disable(glow::POLYGON_OFFSET_FILL);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.depth_mask(true);
            gl.color_mask(true, true, true, true);
            gl.clear_color(BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 1.0);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);

            self.draw_scene(frame, flip, (width, height));

            // Resolve the samples into a plain RGBA8 texture (same format and size on both sides, so
            // the blit is valid everywhere), then draw that into the host's framebuffer with a
            // triangle: the host's format may be float, 10 bit, sRGB or multisampled, none of which
            // a blit is allowed to resolve into on every driver.
            let gl = &self.gl;
            let target = self.target.as_ref().ok_or("no framebuffer")?;
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(target.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(target.resolve_fbo));
            gl.blit_framebuffer(
                0,
                0,
                width,
                height,
                0,
                0,
                width,
                height,
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(
                glow::FRAMEBUFFER,
                std::num::NonZeroU32::new(fbo).map(glow::NativeFramebuffer),
            );
            gl.viewport(0, 0, width, height);
            gl.disable(glow::DEPTH_TEST);
            gl.depth_mask(false);
            gl.color_mask(true, true, true, true);
            gl.use_program(Some(self.copy_program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(target.resolve_texture));
            if let Some(location) = self.copy_sampler.as_ref() {
                gl.uniform_1_i32(Some(location), 0);
            }
            gl.bind_vertex_array(Some(self.copy_vao));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
        Ok(())
    }

    unsafe fn draw_scene(&mut self, frame: &ModelFrame, flip: bool, size: (i32, i32)) {
        let gl = &self.gl;
        let Some(up) = self.scene.as_mut() else {
            return;
        };
        let uniforms = FrameUniforms::new(frame, flip);
        // SAFETY: the context is current (caller); the objects are ours.
        unsafe {
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            // Sampler k reads texture unit k.
            for (unit, location) in self.samplers.iter().enumerate() {
                gl.uniform_1_i32(location.as_ref(), unit as i32);
            }
            gl.bind_buffer(glow::UNIFORM_BUFFER, Some(self.frame_buffer));
            gl.buffer_sub_data_u8_slice(glow::UNIFORM_BUFFER, 0, uniforms.as_bytes());
            gl.bind_buffer_base(glow::UNIFORM_BUFFER, FRAME_POINT, Some(self.frame_buffer));
            let mut bound = Bound::default();

            if frame.wireframe && up.index_count > 0 {
                // Hidden lines: the faces go into the depth buffer only, pushed back a little, then
                // the edges are drawn where they are in front.
                gl.color_mask(false, false, false, false);
                gl.enable(glow::POLYGON_OFFSET_FILL);
                gl.polygon_offset(1.0, 1.0);
                bind_material(gl, up, &self.placeholders, 0, &mut bound);
                gl.draw_elements(glow::TRIANGLES, up.index_count, glow::UNSIGNED_INT, 0);
                gl.disable(glow::POLYGON_OFFSET_FILL);
                gl.color_mask(true, true, true, true);
                let edges = uniforms.with_edges();
                // Binding a range of the material buffer also made it the generic binding.
                gl.bind_buffer(glow::UNIFORM_BUFFER, Some(self.frame_buffer));
                gl.buffer_sub_data_u8_slice(glow::UNIFORM_BUFFER, 0, edges.as_bytes());
                if self.es {
                    if matches!(up.edges, Edges::Unbuilt) {
                        up.edges = match build_edges(gl, up) {
                            Ok((buffer, count)) => Edges::Ready(buffer, count),
                            Err(_) => Edges::Failed,
                        };
                    }
                    if let Edges::Ready(buffer, count) = up.edges {
                        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(buffer));
                        gl.draw_elements(glow::LINES, count, glow::UNSIGNED_INT, 0);
                        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(up.index_buffer));
                    }
                } else {
                    gl.polygon_mode(glow::FRONT_AND_BACK, glow::LINE);
                    gl.draw_elements(glow::TRIANGLES, up.index_count, glow::UNSIGNED_INT, 0);
                    gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
                }
                draw_cloud(
                    gl,
                    up,
                    self.points.as_ref(),
                    (self.program, self.vao),
                    frame,
                    size,
                );
                return;
            }

            for run in &up.plan.opaque {
                draw_run(gl, up, &self.placeholders, run, &mut bound);
            }
            draw_cloud(
                gl,
                up,
                self.points.as_ref(),
                (self.program, self.vao),
                frame,
                size,
            );
            if !up.plan.blended.is_empty() {
                gl.enable(glow::BLEND);
                gl.blend_func_separate(
                    glow::SRC_ALPHA,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ZERO,
                    glow::ONE,
                );
                gl.depth_mask(false);
                up.plan.sort_blended(frame.eye);
                let up: &Uploaded = up;
                for run in up.plan.sorted_blended() {
                    draw_run(gl, up, &self.placeholders, run, &mut bound);
                }
                gl.depth_mask(true);
                gl.disable(glow::BLEND);
            }
        }
    }

    /// Frees the GPU buffers and textures of the model that was loaded (the renderer itself stays and
    /// draws the empty view until the next [`set_scene`](Self::set_scene)).
    ///
    /// # Safety
    /// The context given to [`new`](Self::new) must be current.
    pub unsafe fn clear_scene(&mut self) {
        if self.deleted {
            return;
        }
        // SAFETY: the context is current (caller); the objects are ours.
        unsafe {
            let saved = SavedState::save(&self.gl, self.es);
            self.release_scene();
            saved.restore(&self.gl);
        }
    }

    /// Frees every GL object. The context must be current. The renderer can be dropped after.
    ///
    /// # Safety
    /// The context given to [`new`](Self::new) must be current.
    pub unsafe fn delete(&mut self) {
        if self.deleted {
            return;
        }
        // SAFETY: the context is current (caller); the objects are ours.
        unsafe {
            let saved = SavedState::save(&self.gl, self.es);
            self.release_scene();
            if let Some(t) = self.target.take() {
                t.delete(&self.gl);
            }
            if let Some(points) = self.points.take() {
                points.delete(&self.gl);
            }
            self.gl.delete_program(self.program);
            self.gl.delete_program(self.copy_program);
            self.gl.delete_vertex_array(self.copy_vao);
            self.gl.delete_vertex_array(self.vao);
            self.gl.delete_buffer(self.frame_buffer);
            self.placeholders.delete(&self.gl);
            saved.restore(&self.gl);
        }
        self.deleted = true;
    }

    unsafe fn release_scene(&mut self) {
        let Some(up) = self.scene.take() else {
            return;
        };
        let gl = &self.gl;
        // SAFETY: the context is current (caller); the objects are ours.
        unsafe {
            for b in [up.vertex_buffer, up.index_buffer, up.material_buffer] {
                gl.delete_buffer(b);
            }
            if let Edges::Ready(b, _) = up.edges {
                gl.delete_buffer(b);
            }
            if let Some(cloud) = &up.cloud {
                cloud.delete(gl);
            }
            for t in up.textures.into_iter().flatten() {
                gl.delete_texture(t);
            }
        }
    }
}

impl Drop for GlRenderer {
    fn drop(&mut self) {
        if !self.deleted {
            // The context may not be current here, so nothing is freed: the host must call
            // `delete` first (the objects go with the context anyway).
            log::warn!(
                "GlRenderer dropped without delete(): its GL objects live until the context dies"
            );
        }
    }
}

/// Which material block and textures the draw has bound, so a run of the same material binds nothing.
struct Bound {
    slot: u32,
    textures: [Option<glow::Texture>; TEXTURE_UNITS],
}

impl Default for Bound {
    fn default() -> Self {
        Self {
            slot: u32::MAX,
            textures: [None; TEXTURE_UNITS],
        }
    }
}

/// The points of the scene, after the opaque triangles (they write depth like them).
unsafe fn draw_cloud(
    gl: &glow::Context,
    up: &Uploaded,
    program: Option<&PointProgram>,
    triangles: (glow::Program, glow::VertexArray),
    frame: &ModelFrame,
    size: (i32, i32),
) {
    if let (Some(cloud), Some(program)) = (&up.cloud, program) {
        // SAFETY: the context is current (caller); the objects are ours.
        unsafe {
            cloud.draw(gl, program, frame, size);
            // The blended triangles that follow read the triangle layout again.
            gl.use_program(Some(triangles.0));
            gl.bind_vertex_array(Some(triangles.1));
        }
    }
}

unsafe fn draw_run(
    gl: &glow::Context,
    up: &Uploaded,
    placeholders: &Placeholders,
    run: &Run,
    bound: &mut Bound,
) {
    // SAFETY: the context is current; the objects are ours.
    unsafe {
        bind_material(gl, up, placeholders, run.slot, bound);
        gl.draw_elements(
            glow::TRIANGLES,
            run.index_count as i32,
            glow::UNSIGNED_INT,
            (run.first_index as usize * INDEX_BYTES) as i32,
        );
    }
}

unsafe fn bind_material(
    gl: &glow::Context,
    up: &Uploaded,
    placeholders: &Placeholders,
    slot: u32,
    bound: &mut Bound,
) {
    // SAFETY: the context is current; the objects are ours.
    unsafe {
        if bound.slot != slot {
            gl.bind_buffer_range(
                glow::UNIFORM_BUFFER,
                MATERIAL_POINT,
                Some(up.material_buffer),
                slot as i32 * up.material_stride,
                MaterialUniforms::SIZE as i32,
            );
            bound.slot = slot;
        }
        // The texture of each slot, or what stands in for it until it arrives.
        let named = up
            .slot_textures
            .get(slot as usize)
            .copied()
            .unwrap_or([None; 5]);
        let views = slots::resolve(named, |i| up.textures.get(i).is_some_and(Option::is_some));
        for (unit, view) in views.into_iter().enumerate() {
            let texture = match view {
                SlotBinding::Texture(i) => up.textures[i],
                SlotBinding::Placeholder(p) => Some(placeholders.get(p)),
            };
            if bound.textures[unit] != texture {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                gl.bind_texture(glow::TEXTURE_2D, texture);
                bound.textures[unit] = texture;
            }
        }
    }
}

/// Reads the index buffer back and uploads the three edges of every triangle as line indices.
unsafe fn build_edges(gl: &glow::Context, up: &Uploaded) -> Result<(glow::Buffer, i32), String> {
    // SAFETY: the context is current; the index buffer is ours, bound while the mapping is read.
    unsafe {
        let bytes = up.index_count as usize * INDEX_BYTES;
        // Six indices per triangle: twice the index buffer, which must still fit the 2 GiB limit.
        if bytes.checked_mul(2).is_none_or(|b| b > i32::MAX as usize) {
            return Err("the edges would not fit a GPU buffer".into());
        }
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(up.index_buffer));
        let pointer = gl.map_buffer_range(
            glow::ELEMENT_ARRAY_BUFFER,
            0,
            bytes as i32,
            glow::MAP_READ_BIT,
        );
        if pointer.is_null() {
            return Err("cannot read the indices back".into());
        }
        let indices = std::slice::from_raw_parts(pointer.cast::<u32>(), up.index_count as usize);
        let mut lines: Vec<u32> = Vec::with_capacity(indices.len() * 2);
        for t in indices.as_chunks::<3>().0 {
            lines.extend_from_slice(&[t[0], t[1], t[1], t[2], t[2], t[0]]);
        }
        gl.unmap_buffer(glow::ELEMENT_ARRAY_BUFFER);
        // `glUnmapBuffer` can say the contents were lost (it returns false); glow hides the value,
        // but the copy above was already taken, and a lost mapping raises no error here, so a bad
        // read shows as an error at the next check.
        check_memory(gl, "the index read-back")?;
        let buffer = gl.create_buffer()?;
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(buffer));
        gl.buffer_data_u8_slice(
            glow::ELEMENT_ARRAY_BUFFER,
            bytes_of(&lines[..], lines.len() * 4),
            glow::STATIC_DRAW,
        );
        let stored = check_memory(gl, "the edges");
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(up.index_buffer));
        if let Err(e) = stored {
            gl.delete_buffer(buffer);
            return Err(e);
        }
        Ok((buffer, lines.len() as i32))
    }
}

/// The bytes of a slice of plain-old-data values (`Vertex`, `u32`).
fn bytes_of<T: Copy>(slice: &[T], expected: usize) -> &[u8] {
    assert_eq!(std::mem::size_of_val(slice), expected);
    // SAFETY: `T` is `Vertex` (`repr(C)`, 36 bytes, no padding) or `u32`; every byte is a valid `u8`,
    // and the length is the slice's own size in bytes.
    unsafe { std::slice::from_raw_parts(slice.as_ptr().cast::<u8>(), expected) }
}

/// An `OUT_OF_MEMORY` (or other) error after an allocation, as a message.
///
/// # Safety
/// The context must be current.
unsafe fn check_memory(gl: &glow::Context, what: &str) -> Result<(), String> {
    // SAFETY: glGetError on the current context.
    let error = unsafe { gl.get_error() };
    if error == glow::NO_ERROR {
        return Ok(());
    }
    // SAFETY: as above.
    unsafe { drain_errors(gl) };
    if error == glow::OUT_OF_MEMORY {
        Err(format!("the GPU is out of memory for {what}"))
    } else {
        Err(format!("OpenGL error {error:#x} while uploading {what}"))
    }
}

/// What does not depend on a model.
struct Parts {
    program: glow::Program,
    samplers: Vec<Option<glow::UniformLocation>>,
    vao: glow::VertexArray,
    frame_buffer: glow::Buffer,
    placeholders: Placeholders,
    max_texture_size: i32,
    anisotropy: Option<f32>,
    uniform_alignment: i32,
    copy_program: glow::Program,
    copy_sampler: Option<glow::UniformLocation>,
    copy_vao: glow::VertexArray,
}

/// The objects made so far, to delete when a later step fails.
#[derive(Default)]
struct Made {
    programs: Vec<glow::Program>,
    vaos: Vec<glow::VertexArray>,
    buffers: Vec<glow::Buffer>,
    textures: Vec<glow::Texture>,
}

impl Made {
    unsafe fn delete(self, gl: &glow::Context) {
        // SAFETY: the context is current; the objects were created by the caller and are unused.
        unsafe {
            self.programs.into_iter().for_each(|o| gl.delete_program(o));
            self.vaos
                .into_iter()
                .for_each(|o| gl.delete_vertex_array(o));
            self.buffers.into_iter().for_each(|o| gl.delete_buffer(o));
            self.textures.into_iter().for_each(|o| gl.delete_texture(o));
        }
    }
}

impl Parts {
    unsafe fn create(gl: &glow::Context, es: bool) -> Result<Self, String> {
        let mut made = Made::default();
        // SAFETY: the context is current (caller).
        let result = unsafe { Self::create_into(gl, es, &mut made) };
        if result.is_err() {
            // SAFETY: as above.
            unsafe { made.delete(gl) };
        }
        result
    }

    unsafe fn create_into(gl: &glow::Context, es: bool, made: &mut Made) -> Result<Self, String> {
        // SAFETY: the context is current (caller).
        unsafe {
            let (program, samplers) = build_program(gl, es)?;
            made.programs.push(program);
            if samplers.iter().any(Option::is_none) {
                return Err("the model shader has no texture sampler".into());
            }
            let (copy_program, copy_sampler) = build_copy_program(gl, es)?;
            made.programs.push(copy_program);
            let copy_sampler = copy_sampler.ok_or("the copy shader has no texture sampler")?;
            let vao = gl.create_vertex_array()?;
            made.vaos.push(vao);
            // A vertex array with no attribute: the copy triangle comes from `gl_VertexID`.
            let copy_vao = gl.create_vertex_array()?;
            made.vaos.push(copy_vao);
            let frame_buffer = gl.create_buffer()?;
            made.buffers.push(frame_buffer);
            gl.bind_buffer(glow::UNIFORM_BUFFER, Some(frame_buffer));
            gl.buffer_data_size(
                glow::UNIFORM_BUFFER,
                FrameUniforms::SIZE as i32,
                glow::DYNAMIC_DRAW,
            );
            let placeholders = Placeholders::create(gl, &mut made.textures)?;
            check_memory(gl, "the renderer")?;
            let extensions = gl.supported_extensions();
            let anisotropy = (extensions.contains("GL_EXT_texture_filter_anisotropic")
                || extensions.contains("GL_ARB_texture_filter_anisotropic"))
            .then(|| {
                gl.get_parameter_f32(MAX_TEXTURE_MAX_ANISOTROPY)
                    .min(ANISOTROPY)
            })
            .filter(|a| *a > 1.0);
            drain_errors(gl);
            Ok(Self {
                program,
                samplers,
                vao,
                frame_buffer,
                placeholders,
                max_texture_size: gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE),
                anisotropy,
                uniform_alignment: gl
                    .get_parameter_i32(glow::UNIFORM_BUFFER_OFFSET_ALIGNMENT)
                    .max(1),
                copy_program,
                copy_sampler: Some(copy_sampler),
                copy_vao,
            })
        }
    }
}

/// The picture is drawn into the host's framebuffer by a triangle that reads the resolved texel for
/// texel, so any target format works.
const COPY_VERTEX_150: &str = "#version 150 core
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
";
const COPY_FRAGMENT_150: &str = "#version 150 core
uniform sampler2D picture;
out vec4 color;
void main() { color = texelFetch(picture, ivec2(gl_FragCoord.xy), 0); }
";
const COPY_VERTEX_ES: &str = "#version 300 es
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
";
const COPY_FRAGMENT_ES: &str = "#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
uniform sampler2D picture;
layout(location = 0) out vec4 color;
void main() { color = texelFetch(picture, ivec2(gl_FragCoord.xy), 0); }
";

unsafe fn build_copy_program(
    gl: &glow::Context,
    es: bool,
) -> Result<(glow::Program, Option<glow::UniformLocation>), String> {
    let (vertex, fragment) = if es {
        (COPY_VERTEX_ES, COPY_FRAGMENT_ES)
    } else {
        (COPY_VERTEX_150, COPY_FRAGMENT_150)
    };
    // SAFETY: the context is current (caller).
    unsafe {
        let program = compile_program(gl, vertex, fragment, &[], &[])?;
        let sampler = gl.get_uniform_location(program, "picture");
        Ok((program, sampler))
    }
}

/// Compiles and links the shader of the context's flavour and binds its names: attribute
/// locations, uniform block points and the texture unit.
unsafe fn build_program(
    gl: &glow::Context,
    es: bool,
) -> Result<(glow::Program, Vec<Option<glow::UniformLocation>>), String> {
    let (vertex, fragment, attributes, blocks, samplers) = if es {
        (
            shader::GLSL_ES300_VERTEX,
            shader::GLSL_ES300_FRAGMENT,
            glsl_layout::GLSL_ES300_ATTRIBUTES,
            glsl_layout::GLSL_ES300_BLOCKS,
            glsl_layout::GLSL_ES300_SAMPLERS,
        )
    } else {
        (
            shader::GLSL150_VERTEX,
            shader::GLSL150_FRAGMENT,
            glsl_layout::GLSL150_ATTRIBUTES,
            glsl_layout::GLSL150_BLOCKS,
            glsl_layout::GLSL150_SAMPLERS,
        )
    };
    // SAFETY: the context is current (caller); the program is created and owned here.
    unsafe {
        let program = compile_program(gl, vertex, fragment, attributes, blocks)?;
        let samplers = samplers
            .iter()
            .map(|name| gl.get_uniform_location(program, name))
            .collect();
        Ok((program, samplers))
    }
}

/// Compiles, links and binds a program. A uniform block that is named but not found is an error: the
/// frame and material data would silently stay unbound.
unsafe fn compile_program(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
    attributes: &[(&str, u32)],
    blocks: &[(&str, u32)],
) -> Result<glow::Program, String> {
    // SAFETY: the context is current (caller); the objects are created and owned here.
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        let mut result = Ok(());
        for (kind, source) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let compiled = gl.create_shader(kind).and_then(|s| {
                gl.shader_source(s, source);
                gl.compile_shader(s);
                if gl.get_shader_compile_status(s) {
                    Ok(s)
                } else {
                    let log = gl.get_shader_info_log(s);
                    gl.delete_shader(s);
                    Err(format!("the model shader does not compile: {log}"))
                }
            });
            match compiled {
                Ok(s) => {
                    gl.attach_shader(program, s);
                    shaders.push(s);
                }
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        if result.is_ok() {
            for (name, location) in attributes {
                gl.bind_attrib_location(program, *location, name);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                result = Err(format!(
                    "the model shader does not link: {}",
                    gl.get_program_info_log(program)
                ));
            }
        }
        for s in shaders {
            gl.detach_shader(program, s);
            gl.delete_shader(s);
        }
        if result.is_ok() {
            for (name, group) in blocks {
                match gl.get_uniform_block_index(program, name) {
                    Some(index) => gl.uniform_block_binding(program, index, *group),
                    None => {
                        result = Err(format!("the model shader has no uniform block {name}"));
                        break;
                    }
                }
            }
        }
        if let Err(e) = result {
            gl.delete_program(program);
            return Err(e);
        }
        Ok(program)
    }
}
