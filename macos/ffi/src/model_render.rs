//! The OpenGL renderer of 3D models for the macOS layer: core's `GlRenderer` and `TextureStream` behind one object, so
//! Swift never touches a vertex, a texture or a camera. The layer calls `draw` with its own framebuffer; the scene is
//! uploaded once per model, textures follow as they are decoded, and the camera and the light come from the player.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lc::model3d::gl::GlRenderer;
use lc::model3d::{DepthRange, Scene, TextureStream};

use crate::error::LanternaError;
use crate::listener::RenderHost;
use crate::player::Player;
use crate::sync::lock_unpoisoned;

/// What lives on the GPU: the renderer, the scene it holds (compared by identity with the one the player has open)
/// and the stream that decodes its textures.
struct Gpu {
    gl: GlRenderer,
    /// The scene uploaded, or whose upload failed (so it is not tried again on every draw).
    scene: Option<Arc<Scene>>,
    stream: Option<TextureStream>,
    /// Asked for a redraw when a texture arrives. Held strongly, because an `Arc` that comes from Swift is made fresh
    /// by each call, so a `Weak` taken from the argument would be dead as soon as `new` returns; the stream's worker
    /// threads get a `Weak` of it, and `release` drops it with the rest (which also ends the cycle with the host).
    host: Arc<dyn RenderHost>,
}

impl Gpu {
    /// Frees the buffers and textures of the scene (the renderer stays). The context must be current.
    fn clear_scene(&mut self) {
        self.stream = None;
        if self.scene.take().is_some() {
            // SAFETY: the caller has the context of `gl` current.
            unsafe { self.gl.clear_scene() };
        }
    }
}

/// `GlRenderer` holds raw GL function pointers and object names that are only good on the thread that has the context
/// current. Every method of `ModelRenderer` is called by the app with its CGL context current on that one thread (the
/// layer's draw, the renderer's detach), so the object is only ever used there; the mutex around it is for Swift's
/// `Sendable` checks and for `release`, which the app also calls with the context current.
struct OnGlThread(Gpu);

// SAFETY: see `OnGlThread`: the value moves between threads only as part of the shared object, and is used only under
// the mutex with the context current.
unsafe impl Send for OnGlThread {}

/// Draws the 3D model the player has open into an OpenGL framebuffer of the host's context.
///
/// Every method needs that context current on the calling thread. Create it on the first model (never at start-up),
/// call `release` before the context goes away or the layer that owns the context is replaced.
#[derive(uniffi::Object)]
pub struct ModelRenderer {
    gpu: Mutex<Option<OnGlThread>>,
}

#[uniffi::export]
impl ModelRenderer {
    /// Builds the renderer on the context that is current, resolving GL functions through `host` (the same
    /// `get_proc_address` mpv's render context gets). Fails with the reason when the context is older than OpenGL 3.2
    /// or the shader does not build.
    #[uniffi::constructor]
    pub fn new(host: Arc<dyn RenderHost>) -> Result<Arc<ModelRenderer>, LanternaError> {
        let loader = Arc::clone(&host);
        // SAFETY: the app calls this with its context current on this thread, and `get_proc_address` returns the
        // addresses of that context's functions (0 for an unknown name).
        let gl = unsafe {
            GlRenderer::new(|name| {
                loader.get_proc_address(name.to_string()) as usize as *const c_void
            })
        }
        .map_err(|message| LanternaError::Unsupported { message })?;
        Ok(Arc::new(ModelRenderer {
            gpu: Mutex::new(Some(OnGlThread(Gpu {
                gl,
                scene: None,
                stream: None,
                host,
            }))),
        }))
    }

    /// Draws the model `player` has open into framebuffer `fbo` (`width` x `height` pixels, first row at the
    /// bottom, as the layer wants it), at `now` seconds on the clock the app uses for every model call. Whatever the
    /// target format (8-bit, float, sRGB) the picture comes out as an ordinary SDR one.
    ///
    /// Returns false, drawing nothing, when the open file is not a model (the scene of a model that was closed is
    /// freed); the caller then draws its own picture. A failure to upload the model or to draw is an error; the
    /// empty view is drawn instead, and the same failure is not reported again for the same model.
    pub fn draw(
        &self,
        player: Arc<Player>,
        fbo: i32,
        width: i32,
        height: i32,
        now: f64,
    ) -> Result<bool, LanternaError> {
        let mut guard = lock_unpoisoned(&self.gpu);
        let Some(OnGlThread(gpu)) = guard.as_mut() else {
            return Ok(false);
        };
        let Some(view) = player.inner.model() else {
            gpu.clear_scene();
            return Ok(false);
        };
        if width <= 0 || height <= 0 || fbo < 0 {
            return Err(LanternaError::InvalidArgument {
                message: format!("bad render target {fbo} {width}x{height}"),
            });
        }
        view.tick(now);
        let frame = view.frame(
            f64::from(width),
            f64::from(height),
            DepthRange::MinusOneToOne,
        );
        let mut failure = None;
        if !gpu
            .scene
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, &view.scene))
        {
            gpu.stream = None;
            let scene = Arc::clone(&view.scene);
            // SAFETY: the app has the context of `gl` current.
            match unsafe { gpu.gl.set_scene(&scene) } {
                Ok(()) => {
                    let host = Arc::downgrade(&gpu.host);
                    gpu.stream = Some(TextureStream::start(&scene, frame.layers, move || {
                        if let Some(host) = host.upgrade() {
                            host.on_frame_ready();
                        }
                    }));
                }
                Err(message) => failure = Some(message),
            }
            gpu.scene = Some(scene);
        }
        // The mesh shows first; each texture that has arrived is uploaded now, until none is left. A layer switched on
        // after the file opened queues what it is missing (a no-op otherwise); the stream stays for as long as the
        // model is open so that it can.
        if let Some(stream) = &gpu.stream {
            stream.set_layers(frame.layers);
            while let Some(texture) = stream.poll() {
                match texture.result {
                    // SAFETY: as above.
                    Ok(pixels) => {
                        if let Err(message) = unsafe { gpu.gl.set_texture(texture.index, &pixels) }
                        {
                            log::warn!("3D model: {message}");
                        }
                    }
                    Err(error) => log::warn!("3D model texture {}: {error}", texture.index),
                }
            }
        }
        // SAFETY: as above; `fbo` is a framebuffer of that context at least `width` x `height` pixels.
        let drawn = unsafe { gpu.gl.draw(&frame, fbo as u32, width as u32, height as u32) };
        if let Some(message) = failure {
            return Err(LanternaError::Unsupported { message });
        }
        drawn.map_err(|message| LanternaError::Unsupported { message })?;
        Ok(true)
    }

    /// Frees the buffers and textures of the model that was open, keeping the renderer for the next one. Context
    /// current.
    pub fn clear_scene(&self) {
        if let Some(OnGlThread(gpu)) = lock_unpoisoned(&self.gpu).as_mut() {
            gpu.clear_scene();
        }
    }

    /// Frees every GL object. Call it with the context current, before the context is destroyed or the layer that
    /// owns it is replaced; the renderer draws nothing afterwards.
    pub fn release(&self) {
        let taken = lock_unpoisoned(&self.gpu).take();
        if let Some(OnGlThread(mut gpu)) = taken {
            gpu.stream = None;
            // SAFETY: the app has the context of `gl` current.
            unsafe { gpu.gl.delete() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::still::Still;

    /// A host whose OpenGL has no functions at all.
    struct NoGl;

    impl RenderHost for NoGl {
        fn get_proc_address(&self, _name: String) -> u64 {
            0
        }
        fn on_frame_ready(&self) {}
        fn save_still(&self, _still: Still, _path: String) -> bool {
            false
        }
    }

    #[test]
    fn a_context_without_opengl_is_an_error_with_a_reason_not_a_crash() {
        let Err(error) = ModelRenderer::new(Arc::new(NoGl)) else {
            panic!("a renderer was built without any GL function");
        };
        assert!(
            matches!(&error, LanternaError::Unsupported { message } if message.contains("glGenVertexArrays")),
            "{error}"
        );
    }
}
