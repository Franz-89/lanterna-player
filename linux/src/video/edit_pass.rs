//! The live preview of the photo editor on the graphics card. While the core has an editing session
//! the host draws mpv's picture into an offscreen texture and core's edit preview pass
//! (`lanterna_core::gl_pass`) draws that texture over the surface with the adjustments, the crop,
//! the turn and the curves. Without a session nothing here exists: no program, no framebuffer, no
//! texture. Both video paths (GtkGLArea and offload) use it; every method needs the GL context of
//! the target current.

use std::ffi::c_void;

use lanterna_core::Player;
use lanterna_core::gl_pass::{EditPreviewPass, Format};

use crate::video::gl::GlLoader;

pub struct EditPassGl {
    pass: EditPreviewPass,
}

impl EditPassGl {
    /// Resolves the GL functions of the current context; `None` (and a line on stderr) when the
    /// context cannot run the pass. The context must be current.
    pub fn new(loader: &GlLoader) -> Option<EditPassGl> {
        // SAFETY: the context is current and the loader answers for it.
        let pass = unsafe { EditPreviewPass::new(|name| loader.address(name) as *const c_void) };
        match pass {
            Ok(pass) => Some(EditPassGl { pass }),
            Err(e) => {
                eprintln!("lanterna: edit preview: {e}");
                None
            }
        }
    }

    /// Draws one frame into framebuffer `target` (`width` x `height` pixels) when the core has a pass
    /// for it and returns what `flat` returned, drawing mpv's picture (with `flip_y` off) into the
    /// framebuffer and size it is given. `None` when there is no pass to draw: the caller draws as
    /// always (and what the pass held is freed). `flip` is true for a target whose first row is the
    /// top of the picture (a dmabuf), false for GTK's own framebuffer.
    pub fn render<T>(
        &mut self,
        player: &Player,
        target: i32,
        (width, height): (i32, i32),
        flip: bool,
        flat: impl FnOnce(i32, i32, i32) -> lanterna_core::Result<T>,
    ) -> Option<Result<T, String>> {
        let Some(data) = player.edit_pass(width.max(0) as u32, height.max(0) as u32) else {
            self.free();
            self.pass.retry();
            return None;
        };
        if self.pass.is_broken() {
            return None;
        }
        // SAFETY: the context is current.
        let offscreen = match unsafe { self.pass.prepare(&data, Format::Rgba8) } {
            Ok(offscreen) => offscreen,
            Err(e) => {
                eprintln!("lanterna: edit preview: {e}");
                self.free();
                return None;
            }
        };
        let drawn = match flat(offscreen.fbo as i32, offscreen.size.0, offscreen.size.1) {
            Ok(drawn) => drawn,
            Err(e) => return Some(Err(format!("cannot draw the video: {e}"))),
        };
        // SAFETY: the context is current.
        let result = unsafe { self.pass.draw(&data, target as u32, (width, height), flip) };
        Some(result.map(|()| drawn))
    }

    /// Frees everything held on the card. The context must be current.
    pub fn free(&mut self) {
        // SAFETY: the context is current.
        unsafe { self.pass.free() };
    }
}
