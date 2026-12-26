//! The sphere pass: mpv draws the flat picture into an offscreen texture and one fragment pass
//! projects it into the host's framebuffer with the shader of [`crate::video360::shader`].

use std::ffi::c_void;

use glow::HasContext;

use super::offscreen::{Format, Offscreen, Target, framebuffer, max_texture_size};
use super::program::{check_context, link, vertex_source};
use super::state::{SavedState, set_clean};
use crate::video360::offscreen::texture_size;
use crate::video360::projection::Projection;
use crate::video360::shader::{GL, GL_WITH_FLIP, GLES_WITH_FLIP, SphereUniforms};

/// Largest side of the offscreen picture unless the host says otherwise
/// ([`SpherePass::with_max_side`]): a sphere at this size already outresolves any window.
const MAX_SIDE: i32 = 8192;

/// How the rows of the targets of a pass run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rows {
    /// The first row of every target is the bottom one, as framebuffers have it (the shader has
    /// no flip, which would add a select to every pixel).
    BottomUp,
    /// A target may have its first row on top (a dmabuf): `draw` says which.
    Either,
}

/// The uniform locations of the sphere program.
struct Places {
    tex: Option<glow::UniformLocation>,
    size: Option<glow::UniformLocation>,
    target: Option<glow::UniformLocation>,
    angles: [Option<glow::UniformLocation>; 4],
    cov: [Option<glow::UniformLocation>; 2],
    offset: [Option<glow::UniformLocation>; 2],
    stereo: Option<glow::UniformLocation>,
    mode: Option<glow::UniformLocation>,
    flip: Option<glow::UniformLocation>,
    /// Geometry, rotation, k1..k4 and k5 of each lens.
    lens: [[Option<glow::UniformLocation>; 4]; 2],
    level: [Option<glow::UniformLocation>; 3],
    eac: Option<glow::UniformLocation>,
}

const LENS_NAMES: [[&str; 4]; 2] = [
    ["uL1Geo", "uL1Rot", "uL1Ka", "uL1K5"],
    ["uL2Geo", "uL2Rot", "uL2Ka", "uL2K5"],
];

struct Built {
    program: glow::Program,
    vao: glow::VertexArray,
    places: Places,
    /// The side of the largest offscreen picture: the context's texture limit (read once, when the
    /// program is built) under the pass's own cap.
    limit: i32,
}

/// The size of the offscreen picture mpv draws for `p`: a cubemap strip has its own, a video of
/// unknown size takes the target's.
pub fn sphere_source_size(p: &Projection, video: (u32, u32), target: (i32, i32)) -> (u32, u32) {
    p.eac.map(|e| e.frame_size()).unwrap_or_else(|| {
        if video.0 == 0 || video.1 == 0 {
            (target.0.max(1) as u32, target.1.max(1) as u32)
        } else {
            video
        }
    })
}

/// The second pass of 360 video. Every method needs the GL context of the target current, and
/// puts back the GL state it changed.
pub struct SpherePass {
    gl: glow::Context,
    es: bool,
    rows: Rows,
    /// The cap on the side of the offscreen picture, under the context's texture limit.
    max_side: i32,
    built: Option<Built>,
    target: Option<Target>,
    /// The pass cannot work (shader or framebuffer failed): the picture is drawn flat.
    broken: bool,
}

impl SpherePass {
    /// Resolves the GL functions of the current context through `get_proc` (null for an unknown
    /// name). Fails when the context is older than OpenGL 3.2 or OpenGL ES 3.0.
    ///
    /// # Safety
    /// The context must be current on this thread and `get_proc` must return the addresses of that
    /// context's functions.
    pub unsafe fn new(
        mut get_proc: impl FnMut(&str) -> *const c_void,
        rows: Rows,
    ) -> Result<Self, String> {
        // SAFETY: the caller promises the context and the loader.
        let gl = unsafe { glow::Context::from_loader_function(|name| get_proc(name)) };
        let es = check_context(&gl, &mut get_proc)?;
        Ok(Self {
            gl,
            es,
            rows,
            max_side: MAX_SIDE,
            built: None,
            target: None,
            broken: false,
        })
    }

    /// Sets the cap on the side of the offscreen picture (8192 by default); the context's own
    /// texture limit applies under it. A host that has always used the whole limit passes
    /// `i32::MAX`. Call it before the first `prepare`.
    #[must_use]
    pub fn with_max_side(mut self, side: i32) -> Self {
        self.max_side = side.max(1);
        self
    }

    /// True after a failure (shader or framebuffer): the host draws the flat picture.
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Allows one more try after a failure (a new file).
    pub fn retry(&mut self) {
        self.broken = false;
    }

    /// True while the offscreen picture exists.
    pub fn has_target(&self) -> bool {
        self.target.is_some()
    }

    /// Makes sure the offscreen picture fits a video of `video` pixels (see [`sphere_source_size`])
    /// in `format`, and returns the framebuffer mpv draws the flat picture into, not flipped.
    /// Builds the program the first time.
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn prepare(
        &mut self,
        video: (u32, u32),
        format: Format,
    ) -> Result<Offscreen, String> {
        if self.broken {
            return Err("the 360 pass is not available".into());
        }
        // The usual frame: nothing to make, so no GL call at all.
        if let Some(held) = self.held(video, format) {
            return Ok(held);
        }
        // SAFETY: the caller promises a current context; the state read is written back.
        unsafe {
            let saved = SavedState::save(&self.gl, self.es);
            let made = self.make(video, format);
            saved.restore(&self.gl);
            if made.is_err() {
                self.broken = true;
            }
            made
        }
    }

    /// The offscreen picture when it already has the size and format `video` and `format` ask for.
    fn held(&self, video: (u32, u32), format: Format) -> Option<Offscreen> {
        let built = self.built.as_ref()?;
        let target = self.target.as_ref()?;
        let (w, h) = texture_size(video, built.limit as u32);
        (target.size() == (w as i32, h as i32) && target.format() == format)
            .then(|| target.offscreen())
    }

    /// # Safety
    /// The context must be current.
    unsafe fn make(&mut self, video: (u32, u32), format: Format) -> Result<Offscreen, String> {
        // SAFETY: the caller promises a current context.
        unsafe {
            if self.built.is_none() {
                self.built = Some(self.build()?);
            }
            if self.held(video, format).is_none() {
                let limit = self.built.as_ref().map_or(1, |b| b.limit);
                let (w, h) = texture_size(video, limit as u32);
                self.release_target();
                self.target = Some(Target::new(&self.gl, (w as i32, h as i32), format)?);
            }
        }
        self.target
            .as_ref()
            .map(Target::offscreen)
            .ok_or_else(|| "no offscreen picture".into())
    }

    /// Draws the picture mpv put into the offscreen framebuffer as the view `u` into framebuffer
    /// `target` (`size` pixels). `flip` is true for a target whose first row is the top of the
    /// picture; it needs [`Rows::Either`].
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn draw(
        &mut self,
        u: &SphereUniforms,
        target: u32,
        size: (i32, i32),
        flip: bool,
    ) -> Result<(), String> {
        if flip && self.rows == Rows::BottomUp {
            return Err("a flipped target needs Rows::Either".into());
        }
        let (Some(built), Some(picture)) = (&self.built, &self.target) else {
            return Err("the 360 pass was not prepared".into());
        };
        let gl = &self.gl;
        let (p, offscreen) = (&built.places, picture.size());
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
            gl.uniform_1_i32(p.tex.as_ref(), 0);
            gl.uniform_2_f32(p.size.as_ref(), offscreen.0 as f32, offscreen.1 as f32);
            gl.uniform_2_f32(p.target.as_ref(), size.0 as f32, size.1 as f32);
            let v = &u.view;
            for (at, value) in p.angles.iter().zip([v.yaw, v.pitch, v.roll, v.fov]) {
                gl.uniform_1_f32(at.as_ref(), value as f32);
            }
            gl.uniform_1_f32(p.cov[0].as_ref(), u.cov.0 as f32);
            gl.uniform_1_f32(p.cov[1].as_ref(), u.cov.1 as f32);
            gl.uniform_1_f32(p.offset[0].as_ref(), u.offset.0 as f32);
            gl.uniform_1_f32(p.offset[1].as_ref(), u.offset.1 as f32);
            gl.uniform_1_i32(p.stereo.as_ref(), u.stereo);
            gl.uniform_1_i32(p.flip.as_ref(), i32::from(flip));
            gl.uniform_1_i32(p.mode.as_ref(), u.mode);
            for (l, at) in u.lenses.iter().zip(&p.lens) {
                gl.uniform_4_f32(
                    at[0].as_ref(),
                    l.u as f32,
                    l.v as f32,
                    l.radius as f32,
                    l.half_fov as f32,
                );
                gl.uniform_3_f32(at[1].as_ref(), l.yaw as f32, l.pitch as f32, l.roll as f32);
                let k = l.k.map(|k| k as f32);
                gl.uniform_4_f32(at[2].as_ref(), k[0], k[1], k[2], k[3]);
                gl.uniform_1_f32(at[3].as_ref(), k[4]);
            }
            gl.uniform_4_f32(
                p.eac.as_ref(),
                u.eac[0] as f32,
                u.eac[1] as f32,
                u.eac[2] as f32,
                u.eac[3] as f32,
            );
            for (row, at) in u.level.iter().zip(&p.level) {
                gl.uniform_3_f32(at.as_ref(), row[0] as f32, row[1] as f32, row[2] as f32);
            }
            gl.bind_vertex_array(Some(built.vao));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            saved.restore(gl);
        }
        Ok(())
    }

    /// Frees the offscreen picture (a flat video does not need it).
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn release_target(&mut self) {
        if let Some(target) = self.target.take() {
            // SAFETY: the caller promises a current context; the target is ours.
            unsafe { target.free(&self.gl) };
        }
    }

    /// Frees every GL object. The pass can be prepared again.
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn free(&mut self) {
        // SAFETY: the caller promises a current context.
        unsafe {
            self.release_target();
            if let Some(built) = self.built.take() {
                self.gl.delete_vertex_array(built.vao);
                self.gl.delete_program(built.program);
            }
        }
    }

    /// # Safety
    /// The context must be current.
    unsafe fn build(&self) -> Result<Built, String> {
        let fragment = match (self.rows, self.es) {
            (Rows::BottomUp, false) => GL,
            (Rows::Either, false) => GL_WITH_FLIP,
            // There is no ES text without the flip uniform; `draw` sets it to 0 for BottomUp.
            (_, true) => GLES_WITH_FLIP,
        };
        let gl = &self.gl;
        // SAFETY: the caller promises a current context; the objects are ours.
        unsafe {
            let program = link(gl, "360", &vertex_source(self.es), fragment)?;
            let at = |name: &str| gl.get_uniform_location(program, name);
            let places = Places {
                tex: at("uTex"),
                size: at("uSize"),
                target: at("uTarget"),
                angles: ["uYaw", "uPitch", "uRoll", "uFov"].map(at),
                cov: ["uCovH", "uCovV"].map(at),
                offset: ["uOffH", "uOffV"].map(at),
                stereo: at("uStereo"),
                mode: at("uMode"),
                flip: at("uFlip"),
                lens: LENS_NAMES.map(|names| names.map(at)),
                level: ["uLv0", "uLv1", "uLv2"].map(at),
                eac: at("uEac"),
            };
            match gl.create_vertex_array() {
                Ok(vao) => Ok(Built {
                    program,
                    vao,
                    places,
                    limit: max_texture_size(gl).min(self.max_side),
                }),
                Err(e) => {
                    gl.delete_program(program);
                    Err(e)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sphere_source_size;
    use crate::video360::gopro::EacLayout;
    use crate::video360::projection::Projection;

    #[test]
    fn a_cubemap_strip_has_the_size_of_its_layout() {
        let mut p = Projection::flat();
        let layout = EacLayout::max_5k();
        p.eac = Some(layout);
        assert_eq!(
            sphere_source_size(&p, (5248, 2624), (800, 600)),
            layout.frame_size()
        );
    }

    #[test]
    fn a_video_keeps_its_size_and_one_of_unknown_size_takes_the_targets() {
        let p = Projection::flat();
        assert_eq!(sphere_source_size(&p, (1920, 960), (800, 600)), (1920, 960));
        assert_eq!(sphere_source_size(&p, (0, 960), (800, 600)), (800, 600));
        assert_eq!(sphere_source_size(&p, (0, 0), (0, -3)), (1, 1));
    }
}
