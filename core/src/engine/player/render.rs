//! The OpenGL renderer: attach, draw a frame, report the swap, detach.

use super::*;

impl Player {
    /// Creates the OpenGL render context so mpv can draw into the host's framebuffer. Only for
    /// players created with `render_api = true`. Call it on the thread that owns the current OpenGL
    /// context, with that context current, before [`Player::open`]: until a renderer is attached mpv
    /// holds the video output back (audio and metadata still load). Attaching twice is an error.
    pub fn attach_gl_renderer(&self, host: Arc<dyn RenderHost>) -> Result<()> {
        let sh = self.alive()?;
        if !sh.render_api {
            return Err(CoreError::InvalidArgument(
                "the player was not created with render_api".into(),
            ));
        }
        let mut slot = lock(&sh.render);
        if slot.is_some() {
            return Err(CoreError::InvalidArgument(
                "a renderer is already attached".into(),
            ));
        }
        let proc_host = Arc::clone(&host);
        let update_host = Arc::clone(&host);
        let callbacks = GlRenderCallbacks {
            get_proc_address: Box::new(move |name| {
                proc_host.get_proc_address(name.to_string()) as usize
            }),
            on_update: Box::new(move || update_host.on_frame_ready()),
        };
        *slot = Some(GlRenderContext::new(&sh.mpv, callbacks)?);
        *lock(&sh.render_host) = Some(host);
        Ok(())
    }

    /// Draws the current video frame into framebuffer `fbo` (`width` x `height` pixels), flipped
    /// vertically when `flip_y` is true. Call it on the GL thread, with the GL context current,
    /// after [`RenderHost::on_frame_ready`] and whenever the surface needs repainting (resize, a
    /// fresh buffer from the host). It always draws: with no new frame mpv redraws the last one
    /// (black before any file is loaded). Returns whether mpv reported a new frame since the last
    /// call; swap buffers and call [`Player::report_swap`] only then.
    pub fn render_frame(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Result<bool> {
        // Before the draw: mpv reports the size during it, and the event thread then reads this one.
        // The photo editor's pass has the picture drawn into a texture of its own instead.
        if width > 0 && height > 0 && !self.shared.editing() {
            *lock(&self.shared.surface) = Some((width, height));
        }
        self.draw_frame(fbo, width, height, flip_y)
    }

    /// [`Player::render_frame`] for a target that is not the host's surface.
    pub(super) fn draw_frame(
        &self,
        fbo: i32,
        width: i32,
        height: i32,
        flip_y: bool,
    ) -> Result<bool> {
        let sh = self.alive()?;
        let slot = lock(&sh.render);
        let Some(ctx) = slot.as_ref() else {
            return Err(CoreError::InvalidArgument("no renderer attached".into()));
        };
        if width <= 0 || height <= 0 || fbo < 0 {
            return Err(CoreError::InvalidArgument(format!(
                "bad render target {fbo} {width}x{height}"
            )));
        }
        // libmpv requires update() before render(); its flags tell whether the frame is new.
        let new_frame = ctx.update();
        ctx.render(fbo, width, height, flip_y)?;
        Ok(new_frame)
    }

    /// Tells mpv the frame drawn by [`Player::render_frame`] was presented. Does nothing without a
    /// renderer.
    pub fn report_swap(&self) {
        if let Some(ctx) = lock(&self.shared.render).as_ref() {
            ctx.report_swap();
        }
    }

    /// Frees the render context. Call it on the GL thread with the GL context current, before
    /// [`Player::shutdown`]. When it returns, `RenderHost` is never called again. Does nothing
    /// without a renderer; a new one can be attached afterwards. Must not be called from inside a
    /// `RenderHost` callback.
    pub fn detach_renderer(&self) {
        // The host goes with the context, under the context's lock (the order attaching takes
        // them in), so no attach in progress leaves a host behind; a repaint request in progress
        // ends before this returns.
        let ctx = {
            let mut slot = lock(&self.shared.render);
            lock(&self.shared.render_host).take();
            slot.take()
        };
        if let Some(ctx) = ctx {
            ctx.free();
        }
    }
}
