//! The framebuffer the model is drawn into before it is copied to the host's: multisampled colour
//! and depth renderbuffers (4x, then 2x, then single sampled when the GPU or the driver says no).

use glow::HasContext;

pub(super) struct Target {
    pub fbo: glow::Framebuffer,
    color: glow::Renderbuffer,
    depth: glow::Renderbuffer,
    /// Single-sampled RGBA8 the picture is resolved into; the host's framebuffer is drawn from it.
    pub resolve_fbo: glow::Framebuffer,
    pub resolve_texture: glow::Texture,
    pub width: i32,
    pub height: i32,
    /// 0 when not multisampled.
    pub samples: i32,
}

impl Target {
    /// Creates the target, or says why it cannot.
    ///
    /// # Safety
    /// The context must be current.
    pub unsafe fn new(gl: &glow::Context, width: i32, height: i32) -> Result<Self, String> {
        // SAFETY: the caller promises a current context; objects are created here and owned.
        unsafe {
            let limit = gl.get_parameter_i32(glow::MAX_RENDERBUFFER_SIZE);
            if width < 1 || height < 1 || width > limit || height > limit {
                return Err(format!(
                    "a {width} x {height} picture does not fit the GPU (limit {limit})"
                ));
            }
            let max_samples = gl.get_parameter_i32(glow::MAX_SAMPLES).max(0);
            let fbo = gl.create_framebuffer()?;
            let color = gl
                .create_renderbuffer()
                .inspect_err(|_| gl.delete_framebuffer(fbo))?;
            let depth = gl.create_renderbuffer().inspect_err(|_| {
                gl.delete_framebuffer(fbo);
                gl.delete_renderbuffer(color);
            })?;
            let resolve_fbo = gl.create_framebuffer().inspect_err(|_| {
                gl.delete_framebuffer(fbo);
                gl.delete_renderbuffer(color);
                gl.delete_renderbuffer(depth);
            })?;
            let resolve_texture = gl.create_texture().inspect_err(|_| {
                gl.delete_framebuffer(fbo);
                gl.delete_renderbuffer(color);
                gl.delete_renderbuffer(depth);
                gl.delete_framebuffer(resolve_fbo);
            })?;
            let mut target = Self {
                fbo,
                color,
                depth,
                resolve_fbo,
                resolve_texture,
                width,
                height,
                samples: 0,
            };
            drain_errors(gl);
            for samples in [4, 2, 0] {
                if samples > max_samples {
                    continue;
                }
                if target.attach(gl, samples) && target.attach_resolve(gl) {
                    target.samples = samples;
                    return Ok(target);
                }
            }
            let message = "the GPU cannot allocate the model framebuffer".to_string();
            target.delete(gl);
            Err(message)
        }
    }

    /// Allocates and attaches the renderbuffers with `samples` samples; false when it fails.
    unsafe fn attach(&self, gl: &glow::Context, samples: i32) -> bool {
        // SAFETY: current context, our own objects.
        unsafe {
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(self.color));
            storage(gl, samples, glow::RGBA8, self.width, self.height);
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(self.depth));
            storage(
                gl,
                samples,
                glow::DEPTH_COMPONENT24,
                self.width,
                self.height,
            );
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            if gl.get_error() != glow::NO_ERROR {
                drain_errors(gl);
                return false;
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::RENDERBUFFER,
                Some(self.color),
            );
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(self.depth),
            );
            let complete =
                gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            drain_errors(gl);
            complete
        }
    }

    unsafe fn attach_resolve(&self, gl: &glow::Context) -> bool {
        // SAFETY: current context, our own objects.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.resolve_texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                self.width,
                self.height,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::NEAREST as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::NEAREST as i32,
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
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.resolve_fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.resolve_texture),
                0,
            );
            let complete =
                gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            let clean = gl.get_error() == glow::NO_ERROR;
            drain_errors(gl);
            complete && clean
        }
    }

    /// # Safety
    /// The context must be current and the objects not in use.
    pub unsafe fn delete(&self, gl: &glow::Context) {
        // SAFETY: current context, our own objects.
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_renderbuffer(self.color);
            gl.delete_renderbuffer(self.depth);
            gl.delete_framebuffer(self.resolve_fbo);
            gl.delete_texture(self.resolve_texture);
        }
    }
}

unsafe fn storage(gl: &glow::Context, samples: i32, format: u32, width: i32, height: i32) {
    // SAFETY: current context; a renderbuffer is bound.
    unsafe {
        if samples > 0 {
            gl.renderbuffer_storage_multisample(glow::RENDERBUFFER, samples, format, width, height);
        } else {
            gl.renderbuffer_storage(glow::RENDERBUFFER, format, width, height);
        }
    }
}

/// Reads away the errors that are pending, so what comes next is judged on its own.
///
/// # Safety
/// The context must be current.
pub(super) unsafe fn drain_errors(gl: &glow::Context) {
    // SAFETY: glGetError on the current context; bounded, a lost context returns errors forever.
    unsafe {
        for _ in 0..16 {
            if gl.get_error() == glow::NO_ERROR {
                break;
            }
        }
    }
}
