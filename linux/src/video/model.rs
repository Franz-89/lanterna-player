//! The 3D model pass of the video paths: the core's OpenGL renderer draws the open model into the
//! framebuffer the path gives it, in place of libmpv (which holds no file for a model).
//!
//! The renderer is made the first time a model is drawn, with the path's GL context current, and is
//! deleted with it. The mesh goes to the GPU when a model is first drawn; the textures follow one
//! by one as the core decodes them, each wake of the stream asking for one more draw. Nothing draws
//! while the model is still: a draw is asked for by an input, a size change, a new texture or the
//! tick of an animation (`keep_ticking`).

use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use gtk::glib;
use gtk::prelude::*;
use lanterna_core::model3d::gl::GlRenderer;
use lanterna_core::model3d::{DepthRange, Scene, TextureStream};
use lanterna_core::{ModelView, Player};

use super::gl::GlLoader;

/// Asks for a redraw of the path from any thread: it touches nothing but weak references.
pub(super) type Wake = Arc<dyn Fn() + Send + Sync>;

/// What a draw of the model came to.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Drawn {
    /// The model is in the framebuffer; `first` for the first time since it was opened.
    Drew { first: bool },
    /// Nothing could be drawn into this size.
    Skipped,
    /// The renderer failed; the message is given once for each model, `None` the other times. The
    /// framebuffer is left to the caller to clear.
    Failed(Option<String>),
}

pub(super) struct ModelPass {
    renderer: Option<GlRenderer>,
    /// The renderer could not be made: why. Not tried again until another model opens.
    broken: Option<String>,
    /// The model the renderer holds, by identity (the pass keeps no reference to keep it alive).
    scene: Weak<Scene>,
    /// The mesh of `scene` was given to the renderer.
    uploaded: bool,
    /// Decodes the textures of `scene` on worker threads while there are some left.
    stream: Option<TextureStream>,
    /// The failure of this model was already given.
    reported: bool,
    /// The model was drawn at least once.
    shown: bool,
    wake: Wake,
}

impl ModelPass {
    pub(super) fn new(wake: Wake) -> ModelPass {
        ModelPass {
            renderer: None,
            broken: None,
            scene: Weak::new(),
            uploaded: false,
            stream: None,
            reported: false,
            shown: false,
            wake,
        }
    }

    /// Draws `model` into `fbo`, `size` pixels. `flipped`: the target has its first row on top (a
    /// dmabuf), not at the bottom (a GL texture). The path's context must be current.
    pub(super) fn draw(
        &mut self,
        loader: &GlLoader,
        model: &ModelView,
        fbo: u32,
        size: (i32, i32),
        flipped: bool,
    ) -> Drawn {
        let (Ok(width), Ok(height)) = (u32::try_from(size.0), u32::try_from(size.1)) else {
            return Drawn::Skipped;
        };
        if width == 0 || height == 0 {
            return Drawn::Skipped;
        }
        let frame = model.frame(
            f64::from(width),
            f64::from(height),
            DepthRange::MinusOneToOne,
        );
        if !Weak::ptr_eq(&self.scene, &Arc::downgrade(&model.scene)) {
            // Another model: its mesh replaces the old one, and the old textures are not wanted.
            self.stream = None;
            self.scene = Arc::downgrade(&model.scene);
            self.uploaded = false;
            self.reported = false;
            self.shown = false;
            self.broken = None;
        }
        if self.renderer.is_none() && self.broken.is_none() {
            // SAFETY: the path's context is current (caller) and `loader` resolves its functions.
            let made = unsafe { GlRenderer::new(|name| loader.address(name) as *const c_void) };
            match made {
                Ok(renderer) => self.renderer = Some(renderer),
                Err(e) => {
                    eprintln!("lanterna: 3D model renderer: {e}");
                    self.broken = Some(e);
                }
            }
        }
        let Some(renderer) = self.renderer.as_mut() else {
            let why = self.broken.clone().unwrap_or_default();
            return Drawn::Failed(Self::once(&mut self.reported, why));
        };
        if !self.uploaded {
            self.uploaded = true;
            // SAFETY: the context is current (caller).
            if let Err(e) = unsafe { renderer.set_scene(&model.scene) } {
                eprintln!("lanterna: 3D model: {e}");
                return Drawn::Failed(Self::once(&mut self.reported, e));
            }
            if !model.scene.textures.is_empty() {
                let wake = self.wake.clone();
                self.stream = Some(TextureStream::start(
                    &model.scene,
                    frame.layers,
                    move || wake(),
                ));
            }
        }
        if let Some(stream) = &self.stream {
            // A layer switched on after the file opened loads its textures now (a no-op otherwise); the
            // stream stays for as long as the model is open.
            stream.set_layers(frame.layers);
            while let Some(item) = stream.poll() {
                match item.result {
                    Ok(texture) => {
                        // SAFETY: the context is current (caller).
                        if let Err(e) = unsafe { renderer.set_texture(item.index, &texture) } {
                            eprintln!("lanterna: 3D model: {e}");
                        }
                    }
                    Err(e) => eprintln!("lanterna: 3D model texture {}: {e}", item.index),
                }
            }
        }
        // SAFETY: the context is current and `fbo` is a framebuffer of it, `width` x `height` big
        // (caller).
        let drawn = unsafe {
            if flipped {
                renderer.draw_flipped(&frame, fbo, width, height)
            } else {
                renderer.draw(&frame, fbo, width, height)
            }
        };
        match drawn {
            Ok(()) => Drawn::Drew {
                first: !std::mem::replace(&mut self.shown, true),
            },
            Err(e) => {
                eprintln!("lanterna: 3D model: {e}");
                Drawn::Failed(Self::once(&mut self.reported, e))
            }
        }
    }

    /// `message` the first time for a model, `None` after.
    fn once(reported: &mut bool, message: String) -> Option<String> {
        (!std::mem::replace(reported, true)).then_some(message)
    }

    /// Whether the renderer exists, so GL objects are held.
    pub(super) fn has_renderer(&self) -> bool {
        self.renderer.is_some()
    }

    /// No model is open: gives the GPU the mesh and the textures of the last one. The renderer
    /// stays. The context must be current.
    pub(super) fn clear_scene(&mut self) {
        self.stream = None;
        self.scene = Weak::new();
        self.reported = false;
        self.shown = false;
        self.broken = None;
        if std::mem::take(&mut self.uploaded)
            && let Some(renderer) = self.renderer.as_mut()
        {
            // SAFETY: the context is current (caller).
            unsafe { renderer.clear_scene() };
        }
    }

    /// Frees everything with the context current; the pass is empty after and can draw again.
    pub(super) fn free(&mut self) {
        self.clear_scene();
        if let Some(mut renderer) = self.renderer.take() {
            // SAFETY: the context is current (caller).
            unsafe { renderer.delete() };
        }
    }
}

/// While the open model animates (inertia, the turntable, a reset) asks `redraw` on every frame of
/// `widget`, after advancing the animation, and stops by itself when it ends. `running` says
/// whether such a callback exists: only one is made.
pub(super) fn keep_ticking<W: IsA<gtk::Widget>>(
    widget: &W,
    running: &Rc<Cell<bool>>,
    player: &Arc<Player>,
    redraw: fn(&W),
) {
    if !player.model_is_animating() || running.replace(true) {
        return;
    }
    let player = Arc::downgrade(player);
    let running = running.clone();
    widget.add_tick_callback(move |widget, _| {
        // The path that made this callback was released (its flag cleared): nothing to draw for.
        if !running.get() {
            return glib::ControlFlow::Break;
        }
        let Some(player) = player.upgrade() else {
            running.set(false);
            return glib::ControlFlow::Break;
        };
        if player.model_tick(crate::model_mode::seconds()) {
            redraw(widget);
        }
        if player.model_is_animating() {
            glib::ControlFlow::Continue
        } else {
            running.set(false);
            glib::ControlFlow::Break
        }
    });
}
