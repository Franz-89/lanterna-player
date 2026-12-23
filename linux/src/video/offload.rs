//! The optimised video path (`LANTERNA_VIDEO=offload`): libmpv draws each frame into a GPU buffer
//! of our own (see `dmabuf`), which GTK receives as a `GdkDmabufTexture` shown by a `GtkPicture`
//! inside a `GtkGraphicsOffload`. On Wayland GTK can give that buffer to the compositor as a
//! subsurface under the window (no copy; the controls stay on top, drawn by the window); where it
//! cannot, GTK composites it like any other texture.
//!
//! Frames are drawn on the main loop as soon as mpv has one, with a GL context of our own made
//! from the window's surface. A buffer is used again only after GTK has let go of every texture
//! made from it, and only once the compositor has finished reading it. Any failure, before or after the first frame, is reported once, from the main
//! loop, through `on_unavailable`; the view then stops drawing and its owner switches paths.

use std::cell::{Cell, RefCell};
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use gtk::gdk;
use gtk::glib::{self, SendWeakRef};
use gtk::prelude::*;
use lanterna_core::{Player, RenderHost, Still};

use super::dmabuf::{FOURCC_XRGB8888, Memory, Targets};
use super::edit_pass::EditPassGl;
use super::model::{Drawn, ModelPass, Wake, keep_ticking};
use super::still::{self, Picture, Stills};
use super::{Hooks, VideoFrame};
use crate::video::gl::GlLoader;
use crate::view360::sphere;
use crate::view360::sphere::SpherePass;
use gtk::glib::SignalHandlerId;

/// Test switch: `LANTERNA_OFFLOAD_FAIL=gbm` (no libgbm, see `dmabuf`), `import` (GTK refuses the
/// buffer) or `frame` (a failure after 90 frames, mid-playback).
#[derive(Clone, Copy, PartialEq)]
enum FailTest {
    None,
    Import,
    Frame,
}

const FAIL_AFTER_FRAMES: u32 = 90;

pub struct OffloadView {
    inner: Rc<Inner>,
}

struct Inner {
    frame: glib::WeakRef<VideoFrame>,
    picture: gtk::Picture,
    offload: gtk::GraphicsOffload,
    /// Our GL context, made from the window's surface (and so on GTK's EGL display).
    context: RefCell<Option<gdk::GLContext>>,
    loader: RefCell<Option<Arc<GlLoader>>>,
    /// The second pass of 360 video, in our context.
    sphere: RefCell<Option<SpherePass>>,
    edit: RefCell<Option<EditPassGl>>,
    /// The renderer of 3D models, in our context, made when the first one is drawn.
    model: RefCell<ModelPass>,
    /// An animation of the model drives the redraws (see `keep_ticking`).
    ticking: Rc<Cell<bool>>,
    targets: RefCell<Option<Targets>>,
    player: RefCell<Option<Arc<Player>>>,
    attached: Cell<bool>,
    /// Set when the renderer goes away, for a thread that waits for a still.
    closed: RefCell<Arc<AtomicBool>>,
    /// A redraw is scheduled and not done yet: mpv's further frame signals need not schedule another.
    redraw_pending: Arc<AtomicBool>,
    /// The last redraw found every buffer in use; the next release asks for it again.
    starved: Arc<AtomicBool>,
    rendering: Cell<bool>,
    failed: Cell<bool>,
    frames: Cell<u32>,
    fail_test: FailTest,
    hooks: Hooks,
    on_unavailable: Rc<dyn Fn(String)>,
    /// Watches the window surface's scale, to draw again at the new resolution.
    scale_watch: RefCell<Option<(gdk::Surface, SignalHandlerId)>>,
    /// Video track to select again when the renderer attaches after a release (freeing mpv's
    /// renderer turns the video off).
    restore_video: RefCell<Option<String>>,
}

impl OffloadView {
    /// Creates the widgets inside `frame`; `on_unavailable` runs once, from the main loop, if this
    /// path cannot show video.
    pub fn new(
        frame: &VideoFrame,
        hooks: Hooks,
        on_unavailable: impl Fn(String) + 'static,
    ) -> OffloadView {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Fill)
            .can_shrink(true)
            .can_target(false)
            .focusable(false)
            .build();
        let offload = gtk::GraphicsOffload::builder()
            .child(&picture)
            // Lets the compositor show letterboxed video without blending what is under it.
            .black_background(true)
            .enabled(gtk::GraphicsOffloadEnabled::Enabled)
            .can_target(false)
            .focusable(false)
            .build();
        let fail_test = match std::env::var("LANTERNA_OFFLOAD_FAIL").as_deref() {
            Ok("import") => FailTest::Import,
            Ok("frame") => FailTest::Frame,
            _ => FailTest::None,
        };
        let redraw_pending = Arc::new(AtomicBool::new(false));
        let wake = wake_redraw(frame.downgrade().into(), redraw_pending.clone());
        let inner = Rc::new(Inner {
            frame: frame.downgrade(),
            picture,
            offload,
            context: RefCell::new(None),
            loader: RefCell::new(None),
            sphere: RefCell::new(None),
            edit: RefCell::new(None),
            model: RefCell::new(ModelPass::new(wake)),
            ticking: Rc::new(Cell::new(false)),
            targets: RefCell::new(None),
            player: RefCell::new(None),
            attached: Cell::new(false),
            closed: RefCell::default(),
            redraw_pending,
            starved: Arc::new(AtomicBool::new(false)),
            rendering: Cell::new(false),
            failed: Cell::new(false),
            frames: Cell::new(0),
            fail_test,
            hooks,
            on_unavailable: Rc::new(on_unavailable),
            scale_watch: RefCell::new(None),
            restore_video: RefCell::new(None),
        });
        let weak = Rc::downgrade(&inner);
        inner.picture.connect_realize(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.realized();
            }
        });
        let weak = Rc::downgrade(&inner);
        inner.picture.connect_unrealize(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.release();
            }
        });
        inner.install_handlers();
        OffloadView { inner }
    }

    pub fn widget(&self) -> &gtk::GraphicsOffload {
        &self.inner.offload
    }

    /// Gives the view its player; the renderer is attached as soon as the widget is realized.
    pub fn set_player(&self, player: Arc<Player>) {
        *self.inner.player.borrow_mut() = Some(player);
        self.inner.try_attach();
    }

    pub fn is_attached(&self) -> bool {
        self.inner.attached.get()
    }

    /// Detaches the renderer and frees the GL objects, with our context current. Safe to call more
    /// than once.
    pub fn release(&self) {
        self.inner.release();
    }
}

impl Inner {
    /// Hooks the frame's resize and redraw requests to this path (again after a release).
    fn install_handlers(self: &Rc<Self>) {
        let Some(frame) = self.frame.upgrade() else {
            return;
        };
        let (resized, redraw) = (Rc::downgrade(self), Rc::downgrade(self));
        frame.set_handlers(
            Some(Rc::new(move || {
                if let Some(inner) = resized.upgrade() {
                    // The buffers have the old size: draw again at the new one.
                    inner.schedule_render();
                }
            })),
            Some(Rc::new(move || {
                if let Some(inner) = redraw.upgrade() {
                    inner.render();
                }
            })),
        );
        let weak = Rc::downgrade(self);
        frame.set_still_handler(Some(Rc::new(move |still| {
            weak.upgrade()
                .ok_or_else(|| "the video path is gone".to_owned())
                .and_then(|inner| inner.draw_still(still))
        })));
    }

    fn realized(self: &Rc<Self>) {
        if self.failed.get() {
            return;
        }
        self.install_handlers();
        match self.setup() {
            Ok(()) => self.try_attach(),
            Err(reason) => self.fail(reason),
        }
    }

    /// Creates the context and the buffers, then checks the whole chain once with a black buffer
    /// before mpv is involved, so a refusal shows up before playback starts.
    fn setup(self: &Rc<Self>) -> Result<(), String> {
        let display = self.picture.display();
        if !display.type_().name().starts_with("GdkWayland") {
            return Err("it needs a Wayland session".into());
        }
        let surface = self
            .picture
            .native()
            .and_then(|n| n.surface())
            .ok_or("no window surface")?;
        let weak = Rc::downgrade(self);
        let watch = surface.connect_scale_notify(move |_| {
            if let Some(inner) = weak.upgrade() {
                // A paused frame must be drawn again at the new resolution too.
                inner.schedule_render();
            }
        });
        *self.scale_watch.borrow_mut() = Some((surface.clone(), watch));
        let context = surface
            .create_gl_context()
            .map_err(|e| format!("no OpenGL context: {e}"))?;
        context
            .realize()
            .map_err(|e| format!("no OpenGL context: {e}"))?;
        context.make_current();
        *self.context.borrow_mut() = Some(context);
        let loader = Arc::new(GlLoader::for_current_context());
        let formats = display.dmabuf_formats();
        let formats: Vec<(u32, u64)> = (0..formats.n_formats())
            .map(|i| formats.format(i))
            .collect();
        let targets = Targets::new(&loader, &formats)?;
        *self.sphere.borrow_mut() = SpherePass::new(&loader);
        *self.edit.borrow_mut() = EditPassGl::new(&loader);
        *self.loader.borrow_mut() = Some(loader);
        let mut slot = self.targets.borrow_mut();
        let targets = slot.insert(targets);

        let index = targets.acquire(64, 64)?.ok_or("no buffer")?;
        targets.clear(targets.buffer(index));
        targets.finish(index);
        // SAFETY: the texture is dropped below, before anything can close the buffer's descriptors.
        let texture = unsafe { builder(&display, &targets.buffer(index).memory).build() }
            .map_err(|e| format!("GTK refuses the buffer: {e}"))?;
        drop(texture);
        if self.fail_test == FailTest::Import {
            return Err("GTK refuses the buffer (LANTERNA_OFFLOAD_FAIL=import)".into());
        }
        eprintln!("lanterna: video offload on ({})", targets.describe());
        Ok(())
    }

    fn try_attach(self: &Rc<Self>) {
        if self.attached.get() || self.failed.get() || !self.picture.is_realized() {
            return;
        }
        let (Some(player), Some(loader)) =
            (self.player.borrow().clone(), self.loader.borrow().clone())
        else {
            return;
        };
        if let Some(context) = self.context.borrow().as_ref() {
            context.make_current();
        }
        let closed = Arc::new(AtomicBool::new(false));
        *self.closed.borrow_mut() = closed.clone();
        let host = Arc::new(Host {
            loader,
            stills: Stills::new(self.frame.clone().into(), closed),
            frame: self.frame.clone().into(),
            redraw_pending: self.redraw_pending.clone(),
        });
        match player.attach_gl_renderer(host) {
            Ok(()) => {
                self.attached.set(true);
                if let Some(track) = self.restore_video.take()
                    && let Err(e) = player.set_mpv_property("vid", &track)
                {
                    eprintln!("lanterna: cannot turn the video back on: {e}");
                }
                self.redraw_pending.store(false, Ordering::Release);
                self.schedule_render();
                (self.hooks.attached)();
            }
            Err(e) => self.fail(format!("cannot attach the video renderer: {e}")),
        }
    }

    /// Draws on the next main loop pass, unless a draw is already on its way.
    fn schedule_render(self: &Rc<Self>) {
        if self.redraw_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(inner) = weak.upgrade() {
                inner.render();
            }
        });
    }

    /// The size of the buffers: the widget in device pixels (fractional scales included).
    fn target_size(&self) -> (u32, u32) {
        let scale = self
            .picture
            .native()
            .and_then(|n| n.surface())
            .map_or(1.0, |s| s.scale());
        let px = |logical: i32| (f64::from(logical.max(0)) * scale).ceil() as u32;
        (px(self.picture.width()), px(self.picture.height()))
    }

    /// Draws a still for a screenshot into a framebuffer of its own, then the window's picture again.
    fn draw_still(self: &Rc<Self>, still: Still) -> Result<Picture, String> {
        let context = self.context.borrow();
        let loader = self.loader.borrow();
        let player = self.player.borrow();
        let (Some(context), Some(loader), Some(player), true) = (
            context.as_ref(),
            loader.as_ref(),
            player.as_ref(),
            self.attached.get() && !self.failed.get(),
        ) else {
            return Err("the video is not drawn".into());
        };
        context.make_current();
        let (width, height) = self.target_size();
        let mut pass = self.sphere.borrow_mut();
        let (surface, video) = ((width as i32, height as i32), self.hooks.video_size.get());
        let picture = still::draw(loader, player, pass.as_mut(), still, surface, video);
        self.schedule_render();
        picture
    }

    fn render(self: &Rc<Self>) {
        self.redraw_pending.store(false, Ordering::Release);
        if self.failed.get() || !self.attached.get() || self.rendering.replace(true) {
            return;
        }
        let result = self.draw();
        self.rendering.set(false);
        match result {
            Ok(Some((texture, new_frame))) => {
                self.picture.set_paintable(Some(&texture));
                let player = self.player.borrow().clone();
                if let Some(player) = &player {
                    if player.model().is_some() {
                        // The model is redrawn only as it changes or animates.
                        if let Some(frame) = self.frame.upgrade() {
                            keep_ticking(&frame, &self.ticking, player, |frame: &VideoFrame| {
                                frame.request_redraw();
                            });
                        }
                    } else if new_frame {
                        player.report_swap();
                    }
                }
                if new_frame {
                    (self.hooks.new_frame)();
                }
            }
            Ok(None) => {}
            Err(reason) => self.fail(reason),
        }
    }

    /// Draws mpv's current frame into a free buffer and wraps it as a texture for GTK. `None` when
    /// there is nothing to draw into yet, or every buffer is still in use.
    fn draw(&self) -> Result<Option<(gdk::Texture, bool)>, String> {
        let Some(player) = self.player.borrow().clone() else {
            return Ok(None);
        };
        let (width, height) = self.target_size();
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let context = self.context.borrow();
        let Some(context) = context.as_ref() else {
            return Ok(None);
        };
        context.make_current();
        let mut targets = self.targets.borrow_mut();
        let Some(targets) = targets.as_mut() else {
            return Ok(None);
        };
        let index = match targets.acquire(width, height)? {
            Some(index) => index,
            None => {
                self.starved.store(true, Ordering::Release);
                // A release may have come between the two lines above.
                match targets.acquire(width, height)? {
                    Some(index) => index,
                    None => return Ok(None),
                }
            }
        };
        self.starved.store(false, Ordering::Release);

        let fbo = targets.buffer(index).fbo as i32;
        // Not flipped, unlike the GLArea path: GTK shows the area's GL texture bottom row first,
        // but reads a dmabuf top row first, which is how mpv draws into a framebuffer of its own.
        let size = (width as i32, height as i32);
        let new_frame = match player.model() {
            Some(model) => self.draw_model(&model, targets, index, size),
            None => {
                self.model.borrow_mut().clear_scene();
                self.draw_video(&player, fbo, size)?
            }
        };
        targets.finish(index);

        let buffer = targets.buffer(index);
        let builder = builder(&self.picture.display(), &buffer.memory);
        let held = buffer.hold();
        let released = Arc::new(AtomicBool::new(false));
        let release = Release {
            held: held.clone(),
            released: released.clone(),
            frame: self.frame.clone().into(),
            starved: self.starved.clone(),
        };
        // SAFETY: the buffer counts the texture as a user until the release function runs, and the
        // ring frees no memory (descriptors included) that is still counted.
        let texture =
            unsafe { builder.build_with_release_func(move || release.run()) }.map_err(|e| {
                // No texture, so GTK should not call the release function; if it does anyway,
                // the count is lowered only once.
                release_hold(&held, &released);
                format!("GTK refuses the buffer: {e}")
            })?;

        let frames = self.frames.get() + 1;
        self.frames.set(frames);
        if self.fail_test == FailTest::Frame && frames == FAIL_AFTER_FRAMES {
            return Err(format!(
                "test failure after {frames} frames (LANTERNA_OFFLOAD_FAIL=frame)"
            ));
        }
        Ok(Some((texture, new_frame)))
    }

    /// Draws mpv's current frame, or the 360 view of it, into the buffer `fbo`.
    fn draw_video(&self, player: &Player, fbo: i32, size: (i32, i32)) -> Result<bool, String> {
        // The photo editor's preview; a dmabuf has its first row at the top.
        if let Some(pass) = self.edit.borrow_mut().as_mut()
            && let Some(drawn) = pass.render(player, fbo, size, true, |fbo, w, h| {
                player.render_frame(fbo, w, h, false)
            })
        {
            return drawn;
        }
        let mut sphere = self.sphere.borrow_mut();
        let active = sphere::active(player);
        if let Some(pass) = sphere.as_mut() {
            pass.sync_generation(self.hooks.generation.get());
            // A flat video has no use for the offscreen picture.
            if pass.has_target() && active.is_none() {
                pass.release_target();
            }
        }
        // A 360 video goes through the second pass, whose target (a dmabuf) has the top row first.
        let projected = match (active, sphere.as_mut()) {
            (Some(view), Some(pass)) if !pass.is_broken() => {
                let video = self.hooks.video_size.get();
                pass.render(view, video, fbo, size, true, |fbo, w, h| {
                    player.render_frame(fbo, w, h, false)
                })
                .map_err(|e| eprintln!("lanterna: 360 view: {e}"))
                .ok()
            }
            _ => None,
        };
        let new_frame = match projected {
            Some(new_frame) => new_frame,
            None => player
                .render_frame(fbo, size.0, size.1, false)
                .map_err(|e| format!("cannot draw the video: {e}"))?,
        };
        Ok(new_frame)
    }

    /// Draws the open 3D model into the buffer `index` (its first row is the top); a model that
    /// cannot be drawn leaves the buffer black and is reported once. True for the first draw.
    fn draw_model(
        &self,
        model: &lanterna_core::ModelView,
        targets: &Targets,
        index: usize,
        size: (i32, i32),
    ) -> bool {
        let buffer = targets.buffer(index);
        let loader = self.loader.borrow();
        let drawn = match loader.as_ref() {
            Some(loader) => self
                .model
                .borrow_mut()
                .draw(loader, model, buffer.fbo, size, true),
            None => Drawn::Skipped,
        };
        match drawn {
            Drawn::Drew { first } => first,
            Drawn::Skipped => {
                targets.clear(buffer);
                false
            }
            Drawn::Failed(message) => {
                targets.clear(buffer);
                if let Some(message) = message {
                    (self.hooks.model_error)(message);
                }
                false
            }
        }
    }

    fn fail(&self, reason: String) {
        if self.failed.replace(true) {
            return;
        }
        let on_unavailable = self.on_unavailable.clone();
        glib::idle_add_local_once(move || on_unavailable(reason));
    }

    fn release(&self) {
        // The idle draw that would have cleared it may never run now (its handler is gone): a
        // flag left set would make every later `schedule_render` return at once.
        self.redraw_pending.store(false, Ordering::Release);
        self.closed.borrow().store(true, Ordering::Release);
        self.picture.set_paintable(None::<&gdk::Paintable>);
        let context = self.context.borrow_mut().take();
        let Some(context) = context else { return };
        // The renderer and the buffers own GL objects of this context: it must be current while they go.
        context.make_current();
        if self.attached.replace(false)
            && let Some(player) = self.player.borrow().as_ref()
        {
            if let Ok(track) = player.mpv_property("vid")
                && track != "no"
            {
                *self.restore_video.borrow_mut() = Some(track);
            }
            player.detach_renderer();
        }
        if let Some((surface, watch)) = self.scale_watch.borrow_mut().take() {
            surface.disconnect(watch);
        }
        if let Some(mut pass) = self.sphere.borrow_mut().take() {
            pass.free();
        }
        if let Some(mut pass) = self.edit.borrow_mut().take() {
            pass.free();
        }
        self.ticking.set(false);
        self.model.borrow_mut().free();
        if let Some(targets) = self.targets.borrow_mut().take() {
            targets.release();
        }
        *self.loader.borrow_mut() = None;
        gdk::GLContext::clear_current();
        if let Some(frame) = self.frame.upgrade() {
            frame.set_handlers(None, None);
        }
    }
}

/// A texture builder for `memory`; the caller keeps the descriptors open while the texture lives.
fn builder(display: &gdk::Display, memory: &Memory) -> gdk::DmabufTextureBuilder {
    let mut builder = gdk::DmabufTextureBuilder::new()
        .set_display(display)
        .set_width(memory.width)
        .set_height(memory.height)
        .set_fourcc(FOURCC_XRGB8888)
        .set_modifier(memory.modifier)
        .set_n_planes(memory.planes.len() as u32);
    for (index, plane) in memory.planes.iter().enumerate() {
        let index = index as u32;
        // SAFETY: the descriptor stays open for as long as `memory` lives, which the caller ensures
        // outlasts the texture.
        builder = unsafe { builder.set_fd(index, plane.fd.as_raw_fd()) }
            .set_offset(index, plane.offset)
            .set_stride(index, plane.stride);
    }
    builder
}

/// Lowers the buffer's user count once, however many times it is asked.
fn release_hold(held: &AtomicIsize, released: &AtomicBool) {
    if !released.swap(true, Ordering::AcqRel) {
        held.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What GTK's release function does, on whatever thread GTK runs it: one user less for the
/// buffer (the memory itself is freed later, on the main thread), and a redraw if the ring had no
/// free buffer.
struct Release {
    held: Arc<AtomicIsize>,
    /// Set by the first lowering of `held`, so that a texture that failed to build and GTK's
    /// release function cannot both lower it.
    released: Arc<AtomicBool>,
    frame: SendWeakRef<VideoFrame>,
    starved: Arc<AtomicBool>,
}

impl Release {
    fn run(self) {
        release_hold(&self.held, &self.released);
        if self.starved.swap(false, Ordering::AcqRel) {
            redraw_later(self.frame);
        }
    }
}

/// Runs the frame's redraw on the main loop on a later pass: GTK may release a texture, and mpv
/// may signal a frame, while a redraw is running.
fn redraw_later(frame: SendWeakRef<VideoFrame>) {
    let mut frame = Some(frame);
    glib::idle_add_full(glib::Priority::DEFAULT, move || {
        if let Some(frame) = frame.take().and_then(|f| f.upgrade()) {
            frame.request_redraw();
        }
        glib::ControlFlow::Break
    });
}

/// A redraw request that any thread may make: a texture of a model was decoded.
fn wake_redraw(frame: SendWeakRef<VideoFrame>, redraw_pending: Arc<AtomicBool>) -> Wake {
    Arc::new(move || {
        if redraw_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        redraw_later(frame.clone());
    })
}

/// What mpv needs from GTK: GL function addresses, and a way to ask for a redraw.
struct Host {
    loader: Arc<GlLoader>,
    stills: Stills,
    frame: SendWeakRef<VideoFrame>,
    redraw_pending: Arc<AtomicBool>,
}

impl RenderHost for Host {
    fn get_proc_address(&self, name: String) -> u64 {
        self.loader.address(&name) as u64
    }

    fn save_still(&self, still: Still, path: String) -> bool {
        self.stills.save(still, &path)
    }

    fn on_frame_ready(&self) {
        if self.redraw_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        redraw_later(self.frame.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_is_lowered_once() {
        let held = AtomicIsize::new(1);
        let released = AtomicBool::new(false);
        release_hold(&held, &released);
        release_hold(&held, &released);
        assert_eq!(held.load(Ordering::Acquire), 0);
    }
}
