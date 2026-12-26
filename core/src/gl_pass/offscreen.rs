//! The texture mpv draws the flat picture into, and its framebuffer.

use std::num::NonZeroU32;

use glow::HasContext;

/// Pixel format of an offscreen picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// 8 bits a channel.
    Rgba8,
    /// Half floats: a picture wider than SDR (needs a context that can render to them).
    Rgba16f,
}

/// The framebuffer a host has mpv draw the flat picture into, and its size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offscreen {
    pub fbo: u32,
    pub size: (i32, i32),
}

/// The framebuffer object with id `id` (0, the host's own, is `None`).
pub(super) fn framebuffer(id: u32) -> Option<glow::Framebuffer> {
    NonZeroU32::new(id).map(glow::NativeFramebuffer)
}

/// Linear filtering and clamped edges for the 2D texture bound to the active unit.
///
/// # Safety
/// The context must be current.
pub(super) unsafe fn set_sampling(gl: &glow::Context) {
    // SAFETY: the caller promises a current context with a 2D texture bound.
    unsafe {
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
    }
}

/// The largest side of a texture the context takes.
///
/// # Safety
/// The context must be current.
pub(super) unsafe fn max_texture_size(gl: &glow::Context) -> i32 {
    // SAFETY: a plain query on the current context.
    unsafe { gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) }.max(1)
}

/// A texture with a framebuffer that has it as its colour attachment.
pub(super) struct Target {
    fbo: glow::Framebuffer,
    texture: glow::Texture,
    size: (i32, i32),
    format: Format,
}

impl Target {
    /// Makes the target `size` pixels of `format`, or `None` when the framebuffer is incomplete.
    /// Changes the bindings of the framebuffer and of texture unit 0: the caller saves and restores
    /// them.
    ///
    /// # Safety
    /// The context must be current.
    pub(super) unsafe fn new(
        gl: &glow::Context,
        size: (i32, i32),
        format: Format,
    ) -> Result<Target, String> {
        let (internal, kind) = match format {
            Format::Rgba8 => (glow::RGBA8, glow::UNSIGNED_BYTE),
            Format::Rgba16f => (glow::RGBA16F, glow::HALF_FLOAT),
        };
        // SAFETY: the caller promises a current context; the objects are made and owned here.
        unsafe {
            let texture = gl.create_texture()?;
            let fbo = match gl.create_framebuffer() {
                Ok(fbo) => fbo,
                Err(e) => {
                    gl.delete_texture(texture);
                    return Err(e);
                }
            };
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                internal as i32,
                size.0,
                size.1,
                0,
                glow::RGBA,
                kind,
                glow::PixelUnpackData::Slice(None),
            );
            set_sampling(gl);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let complete =
                gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            let target = Target {
                fbo,
                texture,
                size,
                format,
            };
            if complete {
                Ok(target)
            } else {
                target.free(gl);
                Err("the offscreen framebuffer is incomplete".into())
            }
        }
    }

    pub(super) fn size(&self) -> (i32, i32) {
        self.size
    }

    pub(super) fn format(&self) -> Format {
        self.format
    }

    pub(super) fn texture(&self) -> glow::Texture {
        self.texture
    }

    pub(super) fn offscreen(&self) -> Offscreen {
        Offscreen {
            fbo: self.fbo.0.get(),
            size: self.size,
        }
    }

    /// # Safety
    /// The context must be current.
    pub(super) unsafe fn free(self, gl: &glow::Context) {
        // SAFETY: the objects are ours.
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_texture(self.texture);
        }
    }
}
