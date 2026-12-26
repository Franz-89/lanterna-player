//! The second pass of 360 video. The libmpv OpenGL render API uses mpv's old renderer, which cannot
//! run the core's mpv user shader, so the host projects: mpv renders the flat picture into an
//! offscreen texture at the video's size, and core's sphere pass (`lanterna_core::gl_pass`) draws it
//! into the target framebuffer. This file holds what only the app knows: the GL loader, the one
//! eye of a stereo file (mpv crops it, so the shader does not), the target that may have its first
//! row on top (a dmabuf), and the one new try a failed pass gets for each file. Both video paths
//! (GtkGLArea and offload) use it while the projection is 360; flat video keeps its single pass.
//! Every method needs the GL context of the target current.

use std::ffi::c_void;

use lanterna_core::gl_pass::{self, Format, Rows, sphere_source_size};
use lanterna_core::video360::projection::{IDENTITY, Rotation};
use lanterna_core::video360::shader::SphereUniforms;
use lanterna_core::{Player, Projection, ViewState};

use crate::video::gl::GlLoader;

#[cfg(test)]
pub(crate) mod tests;

/// The view, the projection and the rotation that levels the picture (the identity when it is not
/// levelled) while the video is a sphere, `None` for a flat video.
pub fn active(player: &Player) -> Option<(ViewState, Projection, Rotation)> {
    // Read together, so a new file's lenses never meet the previous file's levelling.
    let (view, projection, level) = player.sphere_view();
    projection
        .is_360()
        .then(|| (view, projection, level.unwrap_or(IDENTITY)))
}

pub struct SpherePass {
    pass: gl_pass::SpherePass,
    /// The file generation the pass last saw: a new file gets one more try after a failure.
    generation: u32,
}

impl SpherePass {
    /// Resolves the GL functions of the current context; `None` (and a line on stderr) when the
    /// context cannot run the pass. The context must be current.
    pub fn new(loader: &GlLoader) -> Option<SpherePass> {
        // SAFETY: the context is current and the loader answers for it.
        let pass = unsafe {
            gl_pass::SpherePass::new(|name| loader.address(name) as *const c_void, Rows::Either)
        };
        match pass {
            Ok(pass) => Some(SpherePass {
                pass,
                generation: 0,
            }),
            Err(e) => {
                eprintln!("lanterna: 360 view: {e}");
                None
            }
        }
    }

    pub fn is_broken(&self) -> bool {
        self.pass.is_broken()
    }

    /// Tells the pass which file is open: after a failure it tries again once for each new file.
    pub fn sync_generation(&mut self, generation: u32) {
        if self.generation != generation {
            self.generation = generation;
            self.pass.retry();
        }
    }

    /// Frees the offscreen picture (a flat video does not need it). The context must be current.
    pub fn release_target(&mut self) {
        // SAFETY: the context is current.
        unsafe { self.pass.release_target() };
    }

    /// True while the offscreen picture exists.
    pub fn has_target(&self) -> bool {
        self.pass.has_target()
    }

    /// Draws the current frame into framebuffer `target` (`width` x `height` pixels) as the
    /// perspective view. `flat` has mpv draw the flat picture first, into the offscreen framebuffer it
    /// is given with its size. `flip` is true for a target whose first row is the top of the picture
    /// (a dmabuf). Returns what `flat` returned.
    pub fn render<T>(
        &mut self,
        (view, projection, level): (ViewState, Projection, Rotation),
        video: (u32, u32),
        target: i32,
        (width, height): (i32, i32),
        flip: bool,
        flat: impl FnOnce(i32, i32, i32) -> lanterna_core::Result<T>,
    ) -> Result<T, String> {
        let source = sphere_source_size(&projection, video, (width, height));
        // SAFETY: the context is current.
        let offscreen = unsafe { self.pass.prepare(source, Format::Rgba8) }?;
        // mpv draws the flat picture, not flipped (its first row is the top of the picture, which
        // is v = 0 of the texture and of the shader's coordinates).
        let drawn = flat(offscreen.fbo as i32, offscreen.size.0, offscreen.size.1)
            .map_err(|e| format!("cannot draw the video: {e}"))?;
        // A stereo file is cropped to its first eye by mpv, so the picture is already one eye.
        let uniforms = SphereUniforms::new(&view, &projection, level, true);
        // SAFETY: the context is current.
        unsafe {
            self.pass
                .draw(&uniforms, target as u32, (width, height), flip)
        }?;
        Ok(drawn)
    }

    /// Frees the GL objects. The context must be current.
    pub fn free(&mut self) {
        // SAFETY: the context is current.
        unsafe { self.pass.free() };
    }
}
