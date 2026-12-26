//! The 3D model on screen: the renderer and its swap chain, the textures that arrive while it is
//! open, and the redraws. The renderer is made when the first model opens, never at start-up, and
//! the buffers of a model are freed when another file opens.

use std::sync::Arc;
use std::time::Instant;

use lanterna_core::model3d::{DepthRange, NoticeReason, TextureStream};
use lanterna_core::{MediaInfo, ModelView};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::d3d::{Adapter, D3dError, D3dRenderer, ModelChain};
use crate::app::{App, WM_MODEL};
use crate::controls::osd::Osd;
use crate::strings::Key;

/// What the app keeps of the model that is open.
#[derive(Default)]
pub(crate) struct ModelHost {
    renderer: Option<D3dRenderer>,
    chain: Option<ModelChain>,
    /// The model drawn now; a different `Arc` after another file opened.
    shown: Option<Arc<ModelView>>,
    stream: Option<TextureStream>,
    /// Seconds are counted from here for the animations of the core.
    clock: Option<Instant>,
    /// The first picture of this model is not on screen yet.
    first_pending: bool,
    /// When the file was loaded by the core, for the timing line.
    loaded_at: Option<Instant>,
    /// The video container is hidden because a model is open.
    hides_container: bool,
    /// The renderer cannot be made or the model cannot be drawn: the window shows the error.
    failed: bool,
    /// A lost device is being replaced (a second loss in the middle gives up).
    recovering: bool,
}

impl ModelHost {
    /// Seconds on the steady clock the core's animations use.
    pub(crate) fn now(&mut self) -> f64 {
        self.clock
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f64()
    }

    pub(crate) fn is_open(&self) -> bool {
        self.shown.is_some()
    }
}

impl App {
    /// Brings the window to the kind of the file that was just loaded (`was_compact`: it came from the
    /// compact audio window): a model hides the video
    /// container and shows its own picture below the controls; anything else shows the container again
    /// and frees the model.
    pub(crate) fn sync_model_mode(&mut self, was_compact: bool) {
        use lanterna_core::media::profile::Renderer;
        use windows::Win32::UI::WindowsAndMessaging::{MoveWindow, SW_HIDE, SW_SHOWNA, ShowWindow};
        if self.profile.renderer == Renderer::Model {
            // SAFETY: hiding our own video container.
            unsafe {
                let _ = ShowWindow(self.container, SW_HIDE);
            }
            self.model.hides_container = true;
            if was_compact {
                // The size is never the model's: the window gets the default full size again.
                let fit = crate::app::VideoFit {
                    size: (1920, 1080),
                    center_on_monitor: false,
                    forced: true,
                };
                if self.can_fit_video() {
                    self.video_fit_pending = None;
                    self.apply_video_fit(fit);
                } else {
                    self.video_fit_pending = Some(fit);
                }
            }
            if let Some(info) = self.info.clone() {
                self.model_loaded(&info);
            }
        } else {
            self.model_closed();
            if std::mem::take(&mut self.model.hides_container) && !self.win.is_compact() {
                let (w, h) = self.client();
                // SAFETY: sizing and showing our own video container.
                unsafe {
                    let _ = MoveWindow(self.container, 0, 0, w, h, true);
                    let _ = ShowWindow(self.container, SW_SHOWNA);
                }
            }
        }
    }

    /// A model is the open file.
    pub(crate) fn model_is_open(&self) -> bool {
        self.model.is_open()
    }

    pub(crate) fn model_state(&self) -> Option<lanterna_core::ModelViewState> {
        if !self.model_is_open() {
            return None;
        }
        self.engine.player()?.model_state()
    }

    /// The core loaded a model: make the renderer if this is the first one, upload the mesh, start the
    /// textures and draw. Anything else that was open is already gone.
    pub(crate) fn model_loaded(&mut self, info: &MediaInfo) {
        self.model_release_scene();
        self.model.failed = false;
        self.model.first_pending = true;
        self.model.loaded_at = Some(info.loaded_at);
        let Some(view) = self.engine.player().and_then(|p| p.model()) else {
            log::warn!("a model was loaded and the player has none");
            self.model_fail(None);
            return;
        };
        match self.model_prepare(&view) {
            Ok(()) => {}
            Err(e) => {
                self.model_fail(Some(e));
                return;
            }
        }
        self.model.shown = Some(view);
        self.model_draw();
        if info.model.as_ref().is_some_and(|m| {
            m.warnings
                .iter()
                .any(|w| matches!(w, lanterna_core::model3d::Warning::MissingFile(_)))
        }) {
            self.osd(Osd::warning(Key::ModelMissingFiles));
        }
        // A Blender file shown without the modifiers only Blender can apply says so.
        if let Some(notice) = info
            .model
            .as_ref()
            .and_then(|m| lanterna_core::model3d::modifier_notice(&m.warnings))
        {
            let key = match notice.reason {
                NoticeReason::NoBlender => Key::ModelBlendNoBlender,
                NoticeReason::Unreachable => Key::ModelBlendSandbox,
                NoticeReason::BlenderFailed => Key::ModelBlendFailed,
                NoticeReason::NetworkPaths => Key::ModelBlendNetwork,
            };
            let text = crate::strings::text_with(key, &[("names", &notice.names)]);
            self.osd(Osd::warning(Osd::Message(text)));
        }
    }

    fn model_prepare(&mut self, view: &Arc<ModelView>) -> Result<(), D3dError> {
        let (w, h) = self.client();
        let (w, h) = (w.max(1) as u32, h.max(1) as u32);
        if self.model.renderer.is_none() {
            let t = Instant::now();
            let renderer = D3dRenderer::new(Adapter::Default)?;
            log::info!(
                "model renderer ready in {:.1} ms ({})",
                t.elapsed().as_secs_f64() * 1e3,
                if renderer.is_software() {
                    "WARP"
                } else {
                    "GPU"
                }
            );
            self.model.renderer = Some(renderer);
        }
        let renderer = self.model.renderer.as_mut().expect("a renderer");
        if self.model.chain.is_none() {
            self.model.chain = Some(ModelChain::new(renderer.device(), w, h)?);
        }
        let t = Instant::now();
        renderer.set_scene(&view.scene)?;
        log::info!(
            "model uploaded in {:.1} ms ({} triangles)",
            t.elapsed().as_secs_f64() * 1e3,
            view.scene.triangle_count()
        );
        if !view.scene.textures.is_empty() {
            let hwnd = self.hwnd.0 as isize;
            let layers = view
                .frame(f64::from(w), f64::from(h), DepthRange::ZeroToOne)
                .layers;
            self.model.stream = Some(TextureStream::start(&view.scene, layers, move || {
                // SAFETY: posting to a window handle is allowed from any thread; a window that is gone
                // ignores it.
                unsafe {
                    let _ =
                        PostMessageW(Some(HWND(hwnd as *mut _)), WM_MODEL, WPARAM(0), LPARAM(0));
                }
            }));
        }
        if let Some(chain) = &self.model.chain {
            let chain = chain.chain().clone();
            self.with_ui(|ui| {
                ui.set_model_chain(Some(chain));
                Ok(())
            });
        }
        Ok(())
    }

    /// The renderer or the upload failed: the file is shown as not opened, with the usual words.
    fn model_fail(&mut self, error: Option<D3dError>) {
        match &error {
            Some(D3dError::Lost(m) | D3dError::Failed(m)) => log::error!("3D model: {m}"),
            None => {}
        }
        self.model.failed = true;
        self.model_release_scene();
        // No picture of the model before stays behind the error.
        self.model.chain = None;
        self.with_ui(|ui| {
            ui.set_model_chain(None);
            Ok(())
        });
        self.osd(Osd::error(Key::ErrorOpen));
        self.show_controls();
    }

    /// Frees the buffers and the textures of the model that was open; the renderer stays.
    fn model_release_scene(&mut self) {
        self.model.stream = None;
        self.model.shown = None;
        if let Some(renderer) = self.model.renderer.as_mut() {
            renderer.clear_scene();
        }
    }

    /// Gives the UI layer the swap chain of the model that is open (a rebuilt layer starts without it).
    pub(crate) fn model_attach_chain(&mut self) {
        if let Some(chain) = self.model.chain.as_ref().map(|c| c.chain().clone()) {
            self.with_ui(|ui| {
                ui.set_model_chain(Some(chain));
                Ok(())
            });
        }
    }

    /// Another kind of file opened, or nothing is open any more.
    pub(crate) fn model_closed(&mut self) {
        // A drag of the model that was open has nothing to move any more.
        self.model_drag = None;
        if self.model.shown.is_none() && self.model.stream.is_none() && self.model.chain.is_none() {
            return;
        }
        self.model_release_scene();
        // The next model gets a chain of its own size; the visual leaves the tree meanwhile.
        self.model.chain = None;
        self.with_ui(|ui| {
            ui.set_model_chain(None);
            Ok(())
        });
        self.model.first_pending = false;
    }

    /// Draws the model now and shows it. Nothing happens when none is open.
    pub(crate) fn model_draw(&mut self) {
        let Some(view) = self.model.shown.clone() else {
            return;
        };
        let (w, h) = self.client();
        if w <= 0 || h <= 0 || self.is_iconic() {
            return;
        }
        let (w, h) = (w as u32, h as u32);
        let frame = view.frame(f64::from(w), f64::from(h), DepthRange::ZeroToOne);
        // A layer switched on after the file opened loads its textures now (a no-op otherwise); the
        // stream stays for as long as the model is open.
        if let Some(stream) = &self.model.stream {
            stream.set_layers(frame.layers);
        }
        let result = (|| -> Result<(), D3dError> {
            let (Some(renderer), Some(chain)) =
                (self.model.renderer.as_mut(), self.model.chain.as_mut())
            else {
                return Ok(());
            };
            if chain.size() != (w, h) {
                // The views of the last frame are released for good before the buffers change.
                renderer.flush();
            }
            chain.resize(w, h)?;
            let target = chain.back_buffer()?;
            renderer.draw(&frame, &target)?;
            chain.present()
        })();
        match result {
            Ok(()) => self.model_presented(),
            Err(D3dError::Lost(m)) => {
                log::warn!("the model device was lost: {m}");
                self.model_device_lost();
            }
            Err(D3dError::Failed(m)) => {
                log::error!("cannot draw the model: {m}");
                if !self.model.failed {
                    self.model_fail(Some(D3dError::Failed(m)));
                }
            }
        }
    }

    fn is_iconic(&self) -> bool {
        // SAFETY: plain query on our window.
        unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(self.hwnd) }.as_bool()
    }

    /// A picture was presented: the first one ends the start of the session like a video's first frame.
    fn model_presented(&mut self) {
        if !self.model.first_pending {
            return;
        }
        self.model.first_pending = false;
        if let Some(at) = self.model.loaded_at {
            log::info!(
                "first picture of the model {:.1} ms after it was loaded",
                at.elapsed().as_secs_f64() * 1e3
            );
        }
        // The compositor waits for the first frame before it makes a scene; a model has no mpv frame.
        self.needs_commit = true;
        if !crate::platform::timing::first_frame_done() {
            crate::platform::timing::mark_first_frame();
            self.on_first_frame();
        }
        self.flush();
    }

    /// The graphics device of the model went away: a new device, the same model, textures decoded again.
    fn model_device_lost(&mut self) {
        let Some(view) = self.model.shown.clone() else {
            return;
        };
        if self.model.recovering {
            // The new device was lost while it was being set up: give up with the open error.
            self.model_fail(Some(D3dError::Lost("the device was lost again".into())));
            return;
        }
        self.model.recovering = true;
        self.model.stream = None;
        self.model.renderer = None;
        self.model.chain = None;
        match self.model_prepare(&view) {
            Ok(()) => {
                self.model.shown = Some(view);
                self.model_draw();
            }
            Err(e) => self.model_fail(Some(e)),
        }
        self.model.recovering = false;
    }

    /// The window changed size: the picture follows.
    pub(crate) fn model_resized(&mut self) {
        if self.model.shown.is_some() {
            self.model_draw();
            self.arm_anim_timer();
        }
    }

    /// A worker decoded textures: upload what is ready and draw once.
    pub(crate) fn on_model_wake(&mut self) {
        let mut any = false;
        let mut lost = false;
        if let (Some(stream), Some(renderer)) =
            (self.model.stream.as_ref(), self.model.renderer.as_mut())
        {
            while let Some(item) = stream.poll() {
                match item.result {
                    Ok(texture) => match renderer.set_texture(item.index, &texture) {
                        Ok(()) => any = true,
                        Err(D3dError::Lost(_)) => {
                            lost = true;
                            break;
                        }
                        Err(D3dError::Failed(m)) => log::warn!("model texture {}: {m}", item.index),
                    },
                    Err(e) => log::warn!("model texture {}: {e}", item.index),
                }
            }
        }
        if lost {
            self.model_device_lost();
        } else if any {
            self.model_draw();
        }
    }

    /// Advances the animations of the model (inertia, turntable, the animated reset) and draws when
    /// they moved it. Returns whether more ticks are needed.
    pub(crate) fn model_tick(&mut self) -> bool {
        let Some(player) = self.engine.player() else {
            return false;
        };
        if !self.model.is_open() {
            return false;
        }
        let now = self.model.now();
        let moved = player.model_tick(now);
        let more = player.model_is_animating();
        if moved {
            self.model_draw();
        }
        more
    }

    /// The model needs the animation timer.
    pub(crate) fn model_animating(&self) -> bool {
        // A minimised window draws nothing, so it needs no timer; restoring it starts the timer again.
        self.model.is_open()
            && !self.is_iconic()
            && self.engine.player().is_some_and(|p| p.model_is_animating())
    }

    /// After an input that changed the view: draw it, and keep the timer running if it animates.
    pub(crate) fn model_changed(&mut self) {
        if !self.model.is_open() {
            return;
        }
        self.model_tick();
        self.arm_anim_timer();
    }
}
