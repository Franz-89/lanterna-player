//! The video surface: one widget, two ways to show libmpv's frames.
//!
//! - `glarea` (default): a `GtkGLArea` that mpv draws into; GTK copies it into the window when it
//!   composes the frame with the controls.
//! - `offload` (`LANTERNA_VIDEO=offload`): mpv draws into GPU buffers of our own that GTK receives
//!   as dmabuf textures inside a `GtkGraphicsOffload`, so a Wayland compositor can show them as a
//!   layer of their own under the window, without that copy.
//!
//! The offload path reports any failure, before or after the first frame, and the view then
//! switches to the GLArea path by itself, keeping the file and its position.

mod dmabuf;
mod edit_pass;
pub(crate) mod gl;
#[cfg(test)]
mod gl_passes;
#[cfg(test)]
mod gl_test;
mod glarea;
mod model;
mod offload;
mod still;

/// Draws the Insta360 samples as 360 views into PNG files (see `app::tests::render_png`).
#[cfg(test)]
pub(crate) use crate::view360::sphere::tests::render_png as render_sphere_png;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use lanterna_core::{Player, Still};

use glarea::GlAreaView;
use offload::OffloadView;
use still::Picture;

/// Told in words when the renderer of a 3D model fails.
type OnModelError = Rc<dyn Fn(String)>;
/// Draws a still for a screenshot (see `still`).
type OnStill = Rc<dyn Fn(Still) -> Result<Picture, String>>;

/// What a video path tells the view.
#[derive(Clone)]
pub(crate) struct Hooks {
    /// A render drew a new video frame.
    pub new_frame: Rc<dyn Fn()>,
    /// The renderer is attached: the player may open files.
    pub attached: Rc<dyn Fn()>,
    /// The video cannot work at all, with the reason.
    pub failure: Rc<dyn Fn(String)>,
    /// Size in pixels of the open video, for the offscreen picture of the 360 pass.
    pub video_size: Rc<Cell<(u32, u32)>>,
    /// Counts the opened files: a 360 pass that failed tries again for each new one.
    pub generation: Rc<Cell<u32>>,
    /// The renderer of a 3D model failed, with the reason.
    pub model_error: OnModelError,
}

/// The video widget and the path that currently draws into it.
#[derive(Clone)]
pub struct VideoView {
    inner: Rc<Inner>,
}

struct Inner {
    frame: VideoFrame,
    backend: RefCell<Backend>,
    player: RefCell<Option<Arc<Player>>>,
    on_new_frame: Box<dyn Fn()>,
    on_attached: Box<dyn Fn()>,
    on_failure: Box<dyn Fn(String)>,
    /// `on_attached` has run: a renderer attached again after a fallback opens nothing.
    attached_once: Cell<bool>,
    /// Video track to select again once the GLArea renderer replaces the offload one mid-playback
    /// (freeing mpv's renderer turns the video off).
    restore_video: RefCell<Option<String>>,
    video_size: Rc<Cell<(u32, u32)>>,
    generation: Rc<Cell<u32>>,
    /// Told when the renderer of a 3D model fails.
    on_model_error: RefCell<Option<OnModelError>>,
}

enum Backend {
    None,
    GlArea(GlAreaView),
    Offload(OffloadView),
}

impl VideoView {
    /// Creates the view. `on_new_frame` runs after each render that drew a new video frame;
    /// `on_attached` once the renderer is attached and the player may open files, `on_failure`
    /// when that cannot happen.
    pub fn new(
        on_new_frame: impl Fn() + 'static,
        on_attached: impl Fn() + 'static,
        on_failure: impl Fn(String) + 'static,
    ) -> VideoView {
        let inner = Rc::new(Inner {
            frame: VideoFrame::new(),
            backend: RefCell::new(Backend::None),
            player: RefCell::new(None),
            on_new_frame: Box::new(on_new_frame),
            on_attached: Box::new(on_attached),
            on_failure: Box::new(on_failure),
            attached_once: Cell::new(false),
            restore_video: RefCell::new(None),
            video_size: Rc::new(Cell::new((0, 0))),
            generation: Rc::new(Cell::new(0)),
            on_model_error: RefCell::new(None),
        });
        if std::env::var("LANTERNA_VIDEO").is_ok_and(|v| v == "offload") {
            inner.use_offload();
        } else {
            inner.use_glarea();
        }
        VideoView { inner }
    }

    pub fn widget(&self) -> &VideoFrame {
        &self.inner.frame
    }

    /// The size in pixels of the open video: the 360 pass draws the flat picture at that size.
    pub fn set_video_size(&self, size: (u32, u32)) {
        self.inner.video_size.set(size);
    }

    /// A new file was loaded.
    pub fn new_file(&self) {
        self.inner
            .generation
            .set(self.inner.generation.get().wrapping_add(1));
        // The last picture of a 3D model must not stay on screen when a file without a video
        // frame (music) replaces it: mpv asks for no draw then.
        self.redraw();
    }

    /// Draws again now with the player's current view (a 360 view turned while no new frame comes).
    pub fn redraw(&self) {
        match &*self.inner.backend.borrow() {
            Backend::GlArea(view) => view.widget().queue_render(),
            Backend::Offload(_) => self.inner.frame.request_redraw(),
            Backend::None => {}
        }
    }

    /// Gives the view its player; the renderer is attached as soon as the widget is realized.
    pub fn set_player(&self, player: Arc<Player>) {
        *self.inner.player.borrow_mut() = Some(player.clone());
        match &*self.inner.backend.borrow() {
            Backend::GlArea(view) => view.set_player(player),
            Backend::Offload(view) => view.set_player(player),
            Backend::None => {}
        }
    }

    /// Sets what runs, on the main loop, when the renderer of a 3D model fails.
    pub fn set_model_error_handler(&self, handler: impl Fn(String) + 'static) {
        *self.inner.on_model_error.borrow_mut() = Some(Rc::new(handler));
    }

    /// Detaches the renderer, with its GL context current. Safe to call more than once.
    pub fn release(&self) {
        match &*self.inner.backend.borrow() {
            Backend::GlArea(view) => view.release(),
            Backend::Offload(view) => view.release(),
            Backend::None => {}
        }
    }
}

impl Inner {
    fn hooks(self: &Rc<Self>) -> Hooks {
        let (frame, attached, failure, model_error) = (
            Rc::downgrade(self),
            Rc::downgrade(self),
            Rc::downgrade(self),
            Rc::downgrade(self),
        );
        Hooks {
            new_frame: Rc::new(move || {
                if let Some(inner) = frame.upgrade() {
                    (inner.on_new_frame)();
                }
            }),
            attached: Rc::new(move || {
                if let Some(inner) = attached.upgrade() {
                    inner.renderer_attached();
                }
            }),
            failure: Rc::new(move |message| {
                if let Some(inner) = failure.upgrade() {
                    (inner.on_failure)(message);
                }
            }),
            video_size: self.video_size.clone(),
            generation: self.generation.clone(),
            model_error: Rc::new(move |message| {
                if let Some(inner) = model_error.upgrade() {
                    let handler = inner.on_model_error.borrow().clone();
                    if let Some(handler) = handler {
                        handler(message);
                    }
                }
            }),
        }
    }

    fn renderer_attached(&self) {
        if let Some(track) = self.restore_video.take()
            && let Some(player) = self.player.borrow().as_ref()
            && let Err(e) = player.set_mpv_property("vid", &track)
        {
            eprintln!("lanterna: cannot turn the video back on: {e}");
        }
        if !self.attached_once.replace(true) {
            (self.on_attached)();
        }
    }

    fn use_glarea(self: &Rc<Self>) {
        self.frame.set_handlers(None, None);
        let view = GlAreaView::new(&self.frame, self.hooks());
        self.frame.set_child(Some(view.widget().upcast_ref()));
        if let Some(player) = self.player.borrow().clone() {
            view.set_player(player);
        }
        *self.backend.borrow_mut() = Backend::GlArea(view);
    }

    fn use_offload(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let view = OffloadView::new(&self.frame, self.hooks(), move |reason| {
            if let Some(inner) = weak.upgrade() {
                inner.fall_back(&reason);
            }
        });
        self.frame.set_child(Some(view.widget().upcast_ref()));
        *self.backend.borrow_mut() = Backend::Offload(view);
    }

    /// Replaces the offload path with the GLArea one. Runs from the main loop, never from inside a
    /// render.
    fn fall_back(self: &Rc<Self>, reason: &str) {
        eprintln!("lanterna: video offload unavailable ({reason}); using GtkGLArea");
        let old = std::mem::replace(&mut *self.backend.borrow_mut(), Backend::None);
        if let Backend::Offload(view) = old {
            if view.is_attached()
                && let Some(player) = self.player.borrow().as_ref()
                && let Ok(track) = player.mpv_property("vid")
                && track != "no"
            {
                *self.restore_video.borrow_mut() = Some(track);
            }
            view.release();
        }
        self.use_glarea();
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct VideoFrame {
        pub child: RefCell<Option<gtk::Widget>>,
        pub size: Cell<(i32, i32)>,
        /// Told when the frame gets a new size.
        pub on_resize: RefCell<Option<Rc<dyn Fn()>>>,
        /// Asked to draw now (see [`super::VideoFrame::request_redraw`]).
        pub on_redraw: RefCell<Option<Rc<dyn Fn()>>>,
        /// Asked to draw a still for a screenshot.
        pub on_still: RefCell<Option<OnStill>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for VideoFrame {
        const NAME: &'static str = "LanternaVideoFrame";
        type Type = super::VideoFrame;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for VideoFrame {
        fn dispose(&self) {
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for VideoFrame {
        // The video takes the space it is given and asks for none (as a bare GtkGLArea did): a
        // picture would otherwise ask for the size of its last frame.
        fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.child.borrow().as_ref() {
                // GTK wants every child measured before it is allocated.
                let _ = child.measure(gtk::Orientation::Horizontal, -1);
                let _ = child.measure(gtk::Orientation::Vertical, width);
                child.allocate(width, height, baseline, None);
            }
            if self.size.replace((width, height)) != (width, height) {
                let on_resize = self.on_resize.borrow().clone();
                if let Some(f) = on_resize {
                    f();
                }
            }
        }
    }
}

glib::wrapper! {
    /// The widget the window shows: black, without input, holding the current video path's widget.
    pub struct VideoFrame(ObjectSubclass<imp::VideoFrame>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl VideoFrame {
    fn new() -> VideoFrame {
        let frame: VideoFrame = glib::Object::new();
        frame.set_hexpand(true);
        frame.set_vexpand(true);
        frame.set_can_target(false);
        frame.set_focusable(false);
        // Black until the first frame, so nothing flashes.
        frame.add_css_class("lanterna-surface");
        frame
    }

    fn set_child(&self, child: Option<&gtk::Widget>) {
        if let Some(old) = self.imp().child.take() {
            old.unparent();
        }
        if let Some(child) = child {
            child.set_parent(self);
            *self.imp().child.borrow_mut() = Some(child.clone());
        }
        self.queue_resize();
    }

    fn set_handlers(&self, on_resize: Option<Rc<dyn Fn()>>, on_redraw: Option<Rc<dyn Fn()>>) {
        *self.imp().on_resize.borrow_mut() = on_resize;
        *self.imp().on_redraw.borrow_mut() = on_redraw;
    }

    fn set_still_handler(&self, on_still: Option<OnStill>) {
        *self.imp().on_still.borrow_mut() = on_still;
    }

    /// Has the current path draw `still`, now.
    fn draw_still(&self, still: Still) -> Result<Picture, String> {
        let on_still = self.imp().on_still.borrow().clone();
        on_still.ok_or("no video path")?(still)
    }

    /// Runs the current path's redraw handler (the offload path draws outside GTK's frame cycle).
    fn request_redraw(&self) {
        let on_redraw = self.imp().on_redraw.borrow().clone();
        if let Some(f) = on_redraw {
            f();
        }
    }
}
