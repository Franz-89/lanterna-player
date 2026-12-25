//! The edit preview pass: mpv draws the picture of the photo editor into an offscreen texture and
//! one fragment pass ([`edit_pass_glsl`]) draws it over the host's framebuffer with the adjustments,
//! the crop, the turn and the curves of an [`EditPass`].

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;

use glow::HasContext;

use super::offscreen::{Format, Offscreen, Target, framebuffer, max_texture_size, set_sampling};
use super::program::{check_context, link, vertex_source};
use super::state::{SavedState, set_clean};
use crate::image::edit::{CURVE_TABLE_SIZE, EditPass, edit_pass_glsl};

struct Built {
    program: glow::Program,
    vao: glow::VertexArray,
    /// The context's texture limit, read once when the program is built.
    limit: i32,
    tex: Option<glow::UniformLocation>,
    curves: Option<glow::UniformLocation>,
    target: Option<glow::UniformLocation>,
    flip: Option<glow::UniformLocation>,
    /// The location of each named uniform of a pass, looked up once per name.
    places: HashMap<&'static str, Option<glow::UniformLocation>>,
}

/// The curve table on the card, and the table it shows (so that the table of another session is
/// never taken for this one).
struct Curves {
    texture: glow::Texture,
    shown: Arc<Vec<u16>>,
}

/// The live preview of the photo editor. Every method needs the GL context of the target current
/// and puts back the GL state it changed.
pub struct EditPreviewPass {
    gl: glow::Context,
    es: bool,
    built: Option<Built>,
    target: Option<Target>,
    curves: Option<Curves>,
    /// The program cannot be built or the framebuffer is incomplete: the picture is drawn as it is.
    broken: bool,
}

impl EditPreviewPass {
    /// Resolves the GL functions of the current context through `get_proc` (null for an unknown
    /// name). Fails when the context is older than OpenGL 3.2 or OpenGL ES 3.0.
    ///
    /// # Safety
    /// The context must be current on this thread and `get_proc` must return the addresses of that
    /// context's functions.
    pub unsafe fn new(mut get_proc: impl FnMut(&str) -> *const c_void) -> Result<Self, String> {
        // SAFETY: the caller promises the context and the loader.
        let gl = unsafe { glow::Context::from_loader_function(|name| get_proc(name)) };
        let es = check_context(&gl, &mut get_proc)?;
        Ok(Self {
            gl,
            es,
            built: None,
            target: None,
            curves: None,
            broken: false,
        })
    }

    /// True after a failure: the host draws the picture as it is.
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Allows one more try after a failure.
    pub fn retry(&mut self) {
        self.broken = false;
    }

    /// Makes the offscreen picture of `data.picture` pixels (capped at the context's limit) in
    /// `format` and the curve texture, and returns the framebuffer mpv draws the picture into, not
    /// flipped. Builds the program the first time.
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn prepare(&mut self, data: &EditPass, format: Format) -> Result<Offscreen, String> {
        if self.broken {
            return Err("the edit pass is not available".into());
        }
        // The usual frame: the picture and the curves are as wanted, so no GL call at all.
        if let Some(held) = self.held(data, format) {
            return Ok(held);
        }
        // SAFETY: the caller promises a current context; the state read is written back.
        unsafe {
            let saved = SavedState::save(&self.gl, self.es);
            let made = self.make(data, format);
            saved.restore(&self.gl);
            if made.is_err() {
                self.broken = true;
            }
            made
        }
    }

    /// The size of the offscreen picture for `data`: its own, capped at the context's limit.
    fn wanted(built: &Built, data: &EditPass) -> (i32, i32) {
        let side = |v: u32| i32::try_from(v).unwrap_or(i32::MAX).clamp(1, built.limit);
        (side(data.picture.0), side(data.picture.1))
    }

    /// The offscreen picture when it has the size and format `data` and `format` ask for and the
    /// curve texture shows the table of `data`.
    fn held(&self, data: &EditPass, format: Format) -> Option<Offscreen> {
        let built = self.built.as_ref()?;
        let target = self.target.as_ref()?;
        let curves = self.curves.as_ref()?;
        (target.size() == Self::wanted(built, data)
            && target.format() == format
            && Arc::ptr_eq(&curves.shown, &data.curves))
        .then(|| target.offscreen())
    }

    /// # Safety
    /// The context must be current.
    unsafe fn make(&mut self, data: &EditPass, format: Format) -> Result<Offscreen, String> {
        // SAFETY: the caller promises a current context.
        unsafe {
            if self.built.is_none() {
                self.built = Some(self.build()?);
            }
            let wanted = self
                .built
                .as_ref()
                .map_or((1, 1), |b| Self::wanted(b, data));
            let held = self
                .target
                .as_ref()
                .is_some_and(|t| t.size() == wanted && t.format() == format);
            if !held {
                if let Some(old) = self.target.take() {
                    old.free(&self.gl);
                }
                self.target = Some(Target::new(&self.gl, wanted, format)?);
            }
            let shown = self.curves.as_ref().map(|c| &c.shown);
            if !shown.is_some_and(|old| Arc::ptr_eq(old, &data.curves)) {
                self.upload_curves(data)?;
            }
        }
        self.target
            .as_ref()
            .map(Target::offscreen)
            .ok_or_else(|| "no offscreen picture".into())
    }

    /// Draws the picture mpv put into the offscreen framebuffer, edited as `data` says, into
    /// framebuffer `target` (`size` pixels). `flip` is true for a target whose first row is the top
    /// of the picture (a dmabuf). `data` is the one given to [`prepare`](Self::prepare).
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn draw(
        &mut self,
        data: &EditPass,
        target: u32,
        size: (i32, i32),
        flip: bool,
    ) -> Result<(), String> {
        let (Some(_), Some(_), Some(_)) = (&self.built, &self.target, &self.curves) else {
            return Err("the edit pass was not prepared".into());
        };
        self.locate(data);
        let (Some(built), Some(picture), Some(curves)) = (&self.built, &self.target, &self.curves)
        else {
            return Err("the edit pass was not prepared".into());
        };
        let gl = &self.gl;
        // SAFETY: the caller promises a current context; every object is ours.
        unsafe {
            let saved = SavedState::save(gl, self.es);
            set_clean(gl, self.es);
            gl.bind_framebuffer(glow::FRAMEBUFFER, framebuffer(target));
            gl.viewport(0, 0, size.0, size.1);
            gl.disable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::SCISSOR_TEST);
            gl.use_program(Some(built.program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(picture.texture()));
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(curves.texture));
            gl.uniform_1_i32(built.tex.as_ref(), 0);
            gl.uniform_1_i32(built.curves.as_ref(), 1);
            gl.uniform_2_f32(built.target.as_ref(), size.0 as f32, size.1 as f32);
            gl.uniform_1_f32(built.flip.as_ref(), if flip { 1.0 } else { 0.0 });
            for (name, value) in &data.uniforms {
                if let Some(at) = built.places.get(name) {
                    gl.uniform_1_f32(at.as_ref(), *value);
                }
            }
            gl.bind_vertex_array(Some(built.vao));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            saved.restore(gl);
        }
        Ok(())
    }

    /// Frees every GL object. The pass can be prepared again.
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn free(&mut self) {
        // SAFETY: the caller promises a current context; the objects are ours.
        unsafe {
            if let Some(target) = self.target.take() {
                target.free(&self.gl);
            }
            if let Some(curves) = self.curves.take() {
                self.gl.delete_texture(curves.texture);
            }
            if let Some(built) = self.built.take() {
                self.gl.delete_vertex_array(built.vao);
                self.gl.delete_program(built.program);
            }
        }
    }

    /// Uploads the curve table: 16 bits a channel on desktop GL, 8 bits on GLES (which has no
    /// filterable 16-bit format without an extension).
    ///
    /// # Safety
    /// The context must be current; its bindings are the caller's to save.
    unsafe fn upload_curves(&mut self, data: &EditPass) -> Result<(), String> {
        if data.curves.len() != CURVE_TABLE_SIZE * 4 {
            return Err("the curve table has an unexpected size".into());
        }
        let (internal, kind, bytes): (u32, u32, Vec<u8>) = if self.es {
            let to_byte = |v: &u16| ((u32::from(*v) * 255 + 32767) / 65535) as u8;
            (
                glow::RGBA8,
                glow::UNSIGNED_BYTE,
                data.curves.iter().map(to_byte).collect(),
            )
        } else {
            (
                glow::RGBA16,
                glow::UNSIGNED_SHORT,
                data.curves.iter().flat_map(|v| v.to_ne_bytes()).collect(),
            )
        };
        let gl = &self.gl;
        // SAFETY: the caller promises a current context; `bytes` holds `CURVE_TABLE_SIZE` RGBA
        // pixels of `kind`, one row of whole pixels (right with every unpack alignment).
        unsafe {
            let texture = match &self.curves {
                Some(c) => c.texture,
                None => gl.create_texture()?,
            };
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                internal as i32,
                CURVE_TABLE_SIZE as i32,
                1,
                0,
                glow::RGBA,
                kind,
                glow::PixelUnpackData::Slice(Some(&bytes)),
            );
            set_sampling(gl);
            self.curves = Some(Curves {
                texture,
                shown: Arc::clone(&data.curves),
            });
        }
        Ok(())
    }

    /// Looks up the locations of the uniforms `data` names, once per name.
    fn locate(&mut self, data: &EditPass) {
        let Some(built) = self.built.as_mut() else {
            return;
        };
        for (name, _) in &data.uniforms {
            if !built.places.contains_key(name) {
                // SAFETY: the context is current (the caller of `draw` promises it) and the
                // program is ours.
                let at = unsafe { self.gl.get_uniform_location(built.program, name) };
                built.places.insert(*name, at);
            }
        }
    }

    /// # Safety
    /// The context must be current.
    unsafe fn build(&self) -> Result<Built, String> {
        let gl = &self.gl;
        // SAFETY: the caller promises a current context; the objects are ours.
        unsafe {
            let program = link(
                gl,
                "edit preview",
                &vertex_source(self.es),
                &edit_pass_glsl(self.es),
            )?;
            let at = |name: &str| gl.get_uniform_location(program, name);
            let vao = match gl.create_vertex_array() {
                Ok(vao) => vao,
                Err(e) => {
                    gl.delete_program(program);
                    return Err(e);
                }
            };
            Ok(Built {
                program,
                vao,
                limit: max_texture_size(gl),
                tex: at("uTex"),
                curves: at("uCurves"),
                target: at("uTarget"),
                flip: at("uFlip"),
                places: HashMap::new(),
            })
        }
    }
}
