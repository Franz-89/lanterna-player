//! The default video path: a `GtkGLArea` that libmpv draws into through its OpenGL render API.
//! GTK then composites the area's texture with the rest of the window.
//!
//! The renderer is attached once the area is realized (its GL context exists) and the player is
//! ready, whichever comes last. mpv signals a new frame from its own threads; the signal is turned
//! into a `queue_render` on the main loop, where the `render` handler asks the core to draw into the
//! framebuffer GTK has bound. The renderer is detached before the area's GL context goes away.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk::glib::{self, SendWeakRef};
use gtk::prelude::*;
use lanterna_core::{Player, RenderHost, Still};

use super::edit_pass::EditPassGl;
use super::model::{Drawn, ModelPass, Wake, keep_ticking};
use super::still::{self, Picture, Stills};
use super::{Hooks, VideoFrame};
use crate::video::gl;
use crate::video::gl::{BindFramebuffer, Clear, ClearColor, GetIntegerv, GlLoader, SetViewport};
use crate::view360::sphere;
use crate::view360::sphere::SpherePass;

/// The widget and everything it needs to draw video.
#[derive(Clone)]
pub struct GlAreaView {
    inner: Rc<Inner>,
}

struct Inner {
    area: gtk::GLArea,
    frame: glib::WeakRef<VideoFrame>,
    player: RefCell<Option<Arc<Player>>>,
    /// GL entry points, resolved when the area is realized.
    gl: RefCell<Option<Gl>>,
    /// The second pass of 360 video, created with the GL entry points.
    sphere: RefCell<Option<SpherePass>>,
    edit: RefCell<Option<EditPassGl>>,
    /// The renderer of 3D models, made when the first one is drawn.
    model: RefCell<ModelPass>,
    /// An animation of the model drives the redraws (see `keep_ticking`).
    ticking: Rc<Cell<bool>>,
    attached: Cell<bool>,
    /// Set when the renderer goes away, for a thread that waits for a still.
    closed: RefCell<Arc<AtomicBool>>,
    /// The size GTK's buffer had at the last draw, in device pixels.
    surface: Cell<(i32, i32)>,
    /// A redraw has been requested and not rendered yet: further frame signals need not queue another.
    redraw_pending: Arc<AtomicBool>,
    /// New frame, renderer attached, video impossible (no GL context, renderer not attached).
    hooks: Hooks,
}

struct Gl {
    loader: Arc<GlLoader>,
    get_integerv: GetIntegerv,
    clear_color: ClearColor,
    clear: Clear,
    bind_framebuffer: BindFramebuffer,
    viewport: SetViewport,
}

/// mpv options for a CPU rasterizer (llvmpipe), applied only there; a real graphics card keeps mpv's
/// defaults. The 16-bit float intermediate buffer sometimes comes out black for good (about one
/// start in 25), and 8 bits per channel is all such a renderer is used for. The default downscaler
/// draws dark grid lines on pictures of about 2400x1600 or more, and the default chroma scaler
/// sometimes leaves a 360 photo green with a per-pixel hatch, so both use plain bilinear filtering.
/// The default upscaler (a wide windowed filter) draws dark lines across a picture or video that is
/// enlarged a lot, from about 300% up, so it is plain bilinear too.
const SOFTWARE_RENDERER_OPTIONS: [(&str, &str); 4] = [
    ("fbo-format", "rgba8"),
    ("dscale", "bilinear"),
    ("cscale", "bilinear"),
    ("scale", "bilinear"),
];

impl GlAreaView {
    /// Creates the area for `frame`; `hooks` says when frames are drawn and whether the renderer
    /// attached.
    pub fn new(frame: &VideoFrame, hooks: Hooks) -> GlAreaView {
        let area = gtk::GLArea::builder()
            .auto_render(false)
            .has_depth_buffer(false)
            .has_stencil_buffer(false)
            .hexpand(true)
            .vexpand(true)
            .focusable(false)
            .can_target(false)
            .build();
        // Black until the first frame, so nothing flashes.
        area.add_css_class("lanterna-surface");
        let redraw_pending = Arc::new(AtomicBool::new(false));
        let wake = wake_redraw(area.downgrade().into(), redraw_pending.clone());
        let inner = Rc::new(Inner {
            area,
            frame: frame.downgrade(),
            player: RefCell::new(None),
            gl: RefCell::new(None),
            sphere: RefCell::new(None),
            edit: RefCell::new(None),
            model: RefCell::new(ModelPass::new(wake)),
            ticking: Rc::new(Cell::new(false)),
            attached: Cell::new(false),
            closed: RefCell::default(),
            surface: Cell::new((0, 0)),
            redraw_pending,
            hooks,
        });
        let weak = Rc::downgrade(&inner);
        frame.set_still_handler(Some(Rc::new(move |still| {
            weak.upgrade()
                .ok_or_else(|| "the video area is gone".to_owned())
                .and_then(|inner| inner.draw_still(still))
        })));
        let view = GlAreaView { inner };
        view.connect_signals();
        view
    }

    pub fn widget(&self) -> &gtk::GLArea {
        &self.inner.area
    }

    /// Gives the view its player; the renderer is attached as soon as the area is realized.
    pub fn set_player(&self, player: Arc<Player>) {
        *self.inner.player.borrow_mut() = Some(player);
        self.inner.try_attach();
    }

    /// Detaches the renderer, with the area's GL context current. Safe to call more than once.
    pub fn release(&self) {
        self.inner.release();
    }

    fn connect_signals(&self) {
        let area = &self.inner.area;
        let inner = self.inner.clone();
        area.connect_realize(move |_| inner.realized());
        let inner = self.inner.clone();
        area.connect_unrealize(move |_| inner.release());
        let inner = self.inner.clone();
        area.connect_resize(move |area, _, _| {
            // The buffer was recreated, so its content is gone: draw again.
            inner.redraw_pending.store(true, Ordering::Release);
            area.queue_render();
        });
        let inner = self.inner.clone();
        area.connect_render(move |_, _| {
            inner.render();
            glib::Propagation::Stop
        });
    }
}

impl Inner {
    fn realized(self: &Rc<Self>) {
        self.area.make_current();
        if let Some(error) = self.area.error() {
            self.fail(format!("no OpenGL context for the video: {error}"));
            return;
        }
        let loader = Arc::new(GlLoader::for_current_context());
        let entry_points = (
            loader.function::<GetIntegerv>("glGetIntegerv"),
            loader.function::<ClearColor>("glClearColor"),
            loader.function::<Clear>("glClear"),
            loader.function::<BindFramebuffer>("glBindFramebuffer"),
            loader.function::<SetViewport>("glViewport"),
        );
        let (
            Some(get_integerv),
            Some(clear_color),
            Some(clear),
            Some(bind_framebuffer),
            Some(viewport),
        ) = entry_points
        else {
            self.fail("the OpenGL context lacks basic functions".into());
            return;
        };
        *self.sphere.borrow_mut() = SpherePass::new(&loader);
        *self.edit.borrow_mut() = EditPassGl::new(&loader);
        *self.gl.borrow_mut() = Some(Gl {
            loader,
            get_integerv,
            clear_color,
            clear,
            bind_framebuffer,
            viewport,
        });
        self.try_attach();
    }

    fn try_attach(&self) {
        if self.attached.get() || !self.area.is_realized() {
            return;
        }
        let (Some(player), Some(loader)) = (
            self.player.borrow().clone(),
            self.gl.borrow().as_ref().map(|gl| gl.loader.clone()),
        ) else {
            return;
        };
        self.area.make_current();
        // On a CPU rasterizer (llvmpipe) mpv's default shaders misrender, so mpv is given simpler
        // options before the renderer is attached; a real graphics card keeps mpv's defaults.
        if gl::renderer_name(&loader).is_some_and(|name| gl::is_software_renderer(&name)) {
            for (name, value) in SOFTWARE_RENDERER_OPTIONS {
                if let Err(e) = player.set_mpv_property(name, value) {
                    eprintln!("lanterna: cannot set the mpv option {name}: {e}");
                }
            }
        }
        let closed = Arc::new(AtomicBool::new(false));
        *self.closed.borrow_mut() = closed.clone();
        let host = Arc::new(Host {
            loader,
            stills: Stills::new(self.frame.clone().into(), closed),
            area: self.area.downgrade().into(),
            redraw_pending: self.redraw_pending.clone(),
        });
        match player.attach_gl_renderer(host) {
            Ok(()) => {
                self.attached.set(true);
                self.area.queue_render();
                (self.hooks.attached)();
            }
            Err(e) => self.fail(format!("cannot attach the video renderer: {e}")),
        }
    }

    fn fail(&self, message: String) {
        eprintln!("lanterna: {message}");
        (self.hooks.failure)(message);
    }

    fn release(&self) {
        self.closed.borrow().store(true, Ordering::Release);
        if self.attached.replace(false)
            && let Some(player) = self.player.borrow().as_ref()
        {
            // The renderer owns GL objects of this context: it must be current while they go.
            self.area.make_current();
            player.detach_renderer();
        }
        if let Some(mut pass) = self.sphere.borrow_mut().take() {
            self.area.make_current();
            pass.free();
        }
        if let Some(mut pass) = self.edit.borrow_mut().take() {
            self.area.make_current();
            pass.free();
        }
        // A model animation stops with the context (a later draw starts it again).
        self.ticking.set(false);
        if self.model.borrow().has_renderer() {
            self.area.make_current();
            self.model.borrow_mut().free();
        }
        *self.gl.borrow_mut() = None;
    }

    /// Draws a still for a screenshot, outside GTK's frame cycle; the area then draws again.
    fn draw_still(&self, still: Still) -> Result<Picture, String> {
        let gl = self.gl.borrow();
        let player = self.player.borrow();
        let (Some(gl), Some(player), true) = (gl.as_ref(), player.as_ref(), self.attached.get())
        else {
            return Err("the video is not drawn".into());
        };
        self.area.make_current();
        let mut pass = self.sphere.borrow_mut();
        let (surface, video) = (self.surface.get(), self.hooks.video_size.get());
        let picture = still::draw(&gl.loader, player, pass.as_mut(), still, surface, video);
        self.area.queue_render();
        picture
    }

    fn render(&self) {
        self.redraw_pending.store(false, Ordering::Release);
        let gl = self.gl.borrow();
        let Some(gl) = gl.as_ref() else { return };
        let player = self.player.borrow();
        if self.attached.get()
            && let Some(player) = player.as_ref()
        {
            let mut framebuffer = 0;
            // GTK sets the viewport to its real buffer, whose size in device pixels is not always
            // the widget size times the integer scale factor (fractional scaling).
            let mut viewport = [0; 4];
            // SAFETY: GTK has made the area's context current for this signal; `framebuffer` is a
            // valid out-parameter for a single-integer query and `viewport` for a four-integer one.
            unsafe {
                (gl.get_integerv)(gl::FRAMEBUFFER_BINDING, &mut framebuffer);
                (gl.get_integerv)(gl::VIEWPORT, viewport.as_mut_ptr());
            }
            let (width, height) = (viewport[2], viewport[3]);
            self.surface.set((width, height));
            let drawn = self.draw(gl, player, framebuffer, (width, height));
            // The next draw reads the size of GTK's buffer from the viewport, which GTK sets only when
            // the area is resized. mpv leaves the one of whatever it drew into (the offscreen picture of
            // the 360 pass and of the edit preview has the size of the video).
            // SAFETY: the area's context is current; both calls take the values read above.
            unsafe {
                (gl.bind_framebuffer)(gl::FRAMEBUFFER, framebuffer as u32);
                (gl.viewport)(viewport[0], viewport[1], width, height);
            }
            if drawn {
                return;
            }
        }
        Self::clear(gl);
    }

    /// Draws what is open into GTK's framebuffer. False when nothing could be drawn (the caller
    /// clears the area).
    fn draw(
        &self,
        gl: &Gl,
        player: &Arc<Player>,
        framebuffer: i32,
        (width, height): (i32, i32),
    ) -> bool {
        // A 3D model is drawn by the core's own renderer: mpv holds no file.
        if let Some(model) = player.model() {
            self.render_model(gl, player, &model, framebuffer, (width, height));
            return true;
        }
        self.model.borrow_mut().clear_scene();
        let done = |new_frame: bool| {
            if new_frame {
                player.report_swap();
                (self.hooks.new_frame)();
            }
        };
        // The photo editor's preview: mpv draws the picture offscreen and the pass draws it with the
        // adjustments into GTK's framebuffer (first row at the bottom, as GL has it).
        if let Some(pass) = self.edit.borrow_mut().as_mut()
            && let Some(drawn) =
                pass.render(player, framebuffer, (width, height), false, |fbo, w, h| {
                    player.render_frame(fbo, w, h, false)
                })
        {
            match drawn {
                Ok(new_frame) => {
                    done(new_frame);
                    return true;
                }
                Err(e) => eprintln!("lanterna: edit preview: {e}"),
            }
        }
        if let Some(pass) = self.sphere.borrow_mut().as_mut() {
            pass.sync_generation(self.hooks.generation.get());
            // A flat video has no use for the offscreen picture.
            if pass.has_target() && sphere::active(player).is_none() {
                pass.release_target();
            }
        }
        // A 360 video goes through the second pass: mpv draws the flat picture offscreen and
        // the pass projects it into GTK's framebuffer (origin at the bottom left, as GL has it).
        if let Some(view) = sphere::active(player)
            && let Some(pass) = self.sphere.borrow_mut().as_mut()
            && !pass.is_broken()
        {
            let video = self.hooks.video_size.get();
            match pass.render(
                view,
                video,
                framebuffer,
                (width, height),
                false,
                |fbo, w, h| player.render_frame(fbo, w, h, false),
            ) {
                Ok(new_frame) => {
                    done(new_frame);
                    return true;
                }
                Err(e) => eprintln!("lanterna: 360 view: {e}"),
            }
        }
        // GTK's framebuffer is a texture with the origin at the bottom left, which GTK flips
        // itself when it composes the window: mpv must draw upside down into it.
        match player.render_frame(framebuffer, width, height, true) {
            Ok(new_frame) => {
                done(new_frame);
                return true;
            }
            Err(e) => eprintln!("lanterna: cannot draw the video: {e}"),
        }
        false
    }

    fn clear(gl: &Gl) {
        // SAFETY: the area's context is current; both calls take plain values.
        unsafe {
            (gl.clear_color)(0.0, 0.0, 0.0, 1.0);
            (gl.clear)(gl::COLOR_BUFFER_BIT);
        }
    }

    /// Draws the open 3D model into GTK's framebuffer, which has its origin at the bottom left.
    fn render_model(
        &self,
        gl: &Gl,
        player: &Arc<Player>,
        model: &lanterna_core::ModelView,
        framebuffer: i32,
        size: (i32, i32),
    ) {
        let drawn = self.model.borrow_mut().draw(
            &gl.loader,
            model,
            u32::try_from(framebuffer).unwrap_or(0),
            size,
            false,
        );
        match drawn {
            Drawn::Drew { first } => {
                if first {
                    (self.hooks.new_frame)();
                }
                keep_ticking(&self.area, &self.ticking, player, |area| {
                    area.queue_render()
                });
            }
            Drawn::Skipped => Self::clear(gl),
            Drawn::Failed(message) => {
                Self::clear(gl);
                if let Some(message) = message {
                    (self.hooks.model_error)(message);
                }
            }
        }
    }
}

/// A redraw request that any thread may make: a texture of a model was decoded.
fn wake_redraw(area: SendWeakRef<gtk::GLArea>, redraw_pending: Arc<AtomicBool>) -> Wake {
    Arc::new(move || {
        if redraw_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let area = area.clone();
        glib::MainContext::default().invoke(move || {
            if let Some(area) = area.upgrade() {
                area.queue_render();
            }
        });
    })
}

/// What mpv needs from GTK: GL function addresses, and a way to ask for a redraw.
struct Host {
    loader: Arc<GlLoader>,
    stills: Stills,
    area: SendWeakRef<gtk::GLArea>,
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
        let area = self.area.clone();
        glib::MainContext::default().invoke(move || {
            if let Some(area) = area.upgrade() {
                area.queue_render();
            }
        });
    }
}
