//! The widget that draws everything laid over the video: the soft shade under the header bar, the
//! bottom bar, the centre play/pause glyph and the OSD pill. It takes no input (the controls
//! coordinator hit-tests the pointer events of the window against the model) and only redraws when
//! the model changes, so playback costs it nothing.
//!
//! It is also the parent, in the accessibility tree, of the objects that describe the drawn
//! controls to a screen reader (`a11y.rs`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use super::a11y;
use super::layout::{self, Rect, Shape, WidgetId, shape_of};
use super::model::{Bar, Icon, Kind, Slider, Widget};
use super::notice::{self, Severity};
use super::orient_sphere::{self, OrientView};
use super::paint::{Align, Cache, Font, Painter};
use super::panel::Panel;
use crate::theme::{self, Color};

/// Top of the OSD pill under the header bar.
pub const OSD_TOP_UNDER_HEADER: f32 = 54.0;

/// Top of the OSD pill in picture-in-picture.
const OSD_TOP_PIP: f32 = 8.0;

/// The seek tooltip: the time (and chapter) under the pointer, with a picture of that moment.
#[derive(Clone)]
pub struct Tooltip {
    pub text: String,
    /// Pointer x in layer coordinates.
    pub anchor_x: f32,
    /// Room for a picture is reserved.
    pub with_thumb: bool,
    /// The picture, or None while it is still being made (a placeholder is drawn).
    pub thumb: Option<gdk::Texture>,
    /// Width over height of the picture.
    pub aspect: f32,
}

/// What an audio file adds to the window: the cover and the texts, and (in the compact window)
/// where the content starts below the header bar.
#[derive(Clone, Default)]
pub struct AudioView {
    /// The small player window; false in full screen.
    pub compact: bool,
    /// Height of the header bar above the content in the compact window (0 in full screen).
    pub top: f32,
    pub title: String,
    /// "Artist · Album", or whichever exists; empty when neither does.
    pub details: String,
    /// The cover, or None for the lantern.
    pub cover: Option<gdk::Texture>,
}

impl AudioView {
    /// The geometry of the cover and texts within a layer `w` x `h`.
    pub fn geometry(&self, w: f32, h: f32) -> layout::AudioGeometry {
        layout::audio_geometry(
            w,
            (h - self.top).max(0.0),
            self.compact,
            !self.details.is_empty(),
        )
    }

    /// Where the block of the cover and texts is, in layer coordinates.
    pub fn origin(&self, g: &layout::AudioGeometry) -> (f32, f32) {
        (g.bounds.x, g.bounds.y + self.top)
    }
}

/// Everything the layer draws. Written by the coordinator, read by `snapshot`.
pub struct Model {
    pub bar: Bar,
    /// Opacity of the shade and the bar: 0 hidden, 1 shown. The header bar fades with it.
    pub controls_t: f32,
    /// The controls are meant to exist at all (a file is loaded).
    pub wanted: bool,
    /// The header bar is on screen, so the OSD sits below it.
    pub header_visible: bool,
    /// The empty state is on screen (no file), so the OSD sits above the lantern.
    pub empty: bool,
    /// How many files Continue watching has (the rows that fit in the window are shown).
    pub recent_count: usize,
    pub osd_text: String,
    /// How serious the message is: the icon beside it.
    pub osd_severity: Severity,
    pub osd_alpha: f32,
    /// The permanent line while casting ("Casting to <TV> \u{b7} state"); empty otherwise.
    pub status: String,
    /// Progress of the centre glyph, 0 just pressed, 1 gone.
    pub glyph_progress: f32,
    /// What the glyph shows (the pause icon while playing, the play icon while paused).
    pub glyph_playing: bool,
    pub focused: Option<WidgetId>,
    pub tooltip: Option<Tooltip>,
    /// The panel in the side slot (settings or about) and how far it has slid in: 0 gone, 1 shown.
    pub panel: Option<Panel>,
    /// The panel is open (it may still be sliding in); false while it slides out.
    pub panel_open: bool,
    pub panel_t: f32,
    /// Height of the header bar while it is on screen: the panel starts below it.
    pub panel_top: f32,
    /// Picture-in-Picture: the bar is the compact one.
    pub pip: bool,
    /// The 360 orientation sphere while the video is a sphere; `None` for a flat video.
    pub orient: Option<OrientView>,
    /// The pointer is over the orientation sphere.
    pub orient_hot: bool,
    /// The subtitle text drawn by the layer while a 360 video plays (mpv's own would be projected
    /// onto the sphere); empty otherwise.
    pub subtitle: String,
    /// An audio file is open: its cover and texts are drawn, and the compact window has its own bar.
    pub audio: Option<AudioView>,
    /// The "translating subtitles" indicator, while an automatic translation is awaited.
    pub working: Option<Working>,
}

/// The indicator of the automatic translation: its text and where it is in its fade and turn.
pub struct Working {
    text: String,
    shown_at: Instant,
    frame_at: Instant,
    fade_in_at: Instant,
    fade_out_at: Option<Instant>,
}

impl Working {
    pub fn opacity(&self) -> f32 {
        let progress = |start: Instant| {
            (self.frame_at.saturating_duration_since(start).as_secs_f32()
                / theme::WORKING_FADE.as_secs_f32())
            .min(1.0)
        };
        self.fade_out_at
            .map_or(1.0, |at| 1.0 - progress(at))
            .min(progress(self.fade_in_at))
    }

    fn expired(&self, now: Instant) -> bool {
        self.fade_out_at
            .is_some_and(|at| now >= at + theme::WORKING_FADE)
    }
}

impl Model {
    /// Sets the translation indicator, allowing a brief hold and fade when cleared. True when
    /// something changed that needs a redraw.
    pub fn set_working(&mut self, text: Option<&str>) -> bool {
        let now = Instant::now();
        if self.working.as_ref().is_some_and(|w| w.expired(now)) {
            self.working = None;
            if text.is_none() {
                return true;
            }
        }
        match (&mut self.working, text) {
            (None, None) => false,
            (None, Some(text)) => {
                self.working = Some(Working {
                    text: text.into(),
                    shown_at: now,
                    frame_at: now,
                    fade_in_at: now,
                    fade_out_at: None,
                });
                true
            }
            (Some(w), Some(text)) => {
                let changed = w.text != text || w.fade_out_at.is_some();
                if w.fade_out_at.is_some_and(|at| w.frame_at >= at) {
                    w.fade_in_at = w.frame_at - theme::WORKING_FADE.mul_f32(w.opacity());
                }
                w.fade_out_at = None;
                if w.text != text {
                    text.clone_into(&mut w.text);
                }
                changed
            }
            (Some(w), None) => {
                if w.fade_out_at.is_some() {
                    return false;
                }
                w.fade_out_at = Some(now.max(w.fade_in_at + theme::WORKING_MIN_SHOW));
                true
            }
        }
    }

    /// The next frame of the indicator.
    pub fn tick_working(&mut self) {
        if let Some(w) = &mut self.working {
            w.frame_at = Instant::now();
        }
    }

    /// The indicator is on and there is room for it.
    pub fn working_visible(&self, w: f32, h: f32) -> bool {
        self.working.is_some() && self.working_area(w, h).is_some()
    }

    /// The strip the indicator sits in: above the subtitles, at the bottom centre, below the
    /// message line, and not in the compact windows, the audio window or the empty state.
    fn working_area(&self, w: f32, h: f32) -> Option<Rect> {
        if self.empty || self.audio.is_some() || self.pip || !self.wanted {
            return None;
        }
        let width = w - 2.0 * theme::SUBTITLE_BAR_GAP;
        let inset = if self.controls_t > 0.0 {
            layout::bar_height(false) + layout::bar_margin(false) + theme::SUBTITLE_BAR_GAP
        } else {
            theme::SUBTITLE_BAR_GAP
        };
        let y = h - inset - theme::WORKING_SUBTITLE_CLEARANCE - theme::WORKING_H;
        let top = osd_top(self, w, h) + theme::OSD_PILL_H + theme::SUBTITLE_BAR_GAP;
        (width >= theme::WORKING_MIN_W && y >= top)
            .then(|| Rect::new(theme::SUBTITLE_BAR_GAP, y, width, theme::WORKING_H))
    }

    /// The compact audio window is on screen.
    pub fn audio_compact(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.compact)
    }

    /// The bar in layer coordinates, without the slide of its fade.
    pub fn bar_rect(&self, w: f32, h: f32) -> Rect {
        match self.audio.as_ref().filter(|a| a.compact) {
            Some(a) => {
                let r = layout::audio_bar_rect(w, (h - a.top).max(0.0));
                Rect::new(r.x, r.y + a.top, r.w, r.h)
            }
            None => layout::bar_rect(w, h, self.reserve_t(), self.pip),
        }
    }

    /// Width of the room the bar, tooltip and feedback keep to: the side panel overlays the
    /// compact audio window instead of narrowing it.
    pub fn content_width(&self, w: f32) -> f32 {
        if self.audio_compact() {
            w
        } else {
            layout::content_width(w, self.reserve_t())
        }
    }

    /// How far the side panel has pushed the video area aside: the wide shortcuts panel covers
    /// the picture instead of squeezing it.
    pub fn reserve_t(&self) -> f32 {
        if matches!(self.panel, Some(Panel::Shortcuts(_))) {
            0.0
        } else {
            self.panel_t
        }
    }

    /// Width of the side panel in the current window.
    pub fn panel_width(&self, w: f32) -> f32 {
        self.panel
            .as_ref()
            .map_or(theme::SETTINGS_W, |p| p.width_for(w))
    }

    /// Brings what depends on the layer's size and on the side panel back in line: the width of
    /// the bar and the height of the panel.
    pub fn sync_geometry(&mut self, w: f32, h: f32) {
        let bar_w = match self.audio.as_ref().filter(|a| a.compact) {
            Some(a) => layout::audio_bar_width(w, (h - a.top).max(0.0)),
            None => layout::bar_width_with_panel(w, self.reserve_t(), self.pip),
        };
        if self.bar.width != bar_w {
            self.bar.set_width(bar_w);
        }
        let height = layout::panel_rect(w, h, self.panel_top, self.panel_width(w)).h;
        if let Some(panel) = self.panel.as_mut() {
            panel.set_size(w, height);
        }
    }
}

impl Default for Model {
    fn default() -> Model {
        Model {
            bar: Bar::new(),
            controls_t: 0.0,
            wanted: false,
            header_visible: true,
            empty: true,
            recent_count: 0,
            osd_text: String::new(),
            osd_severity: Severity::Info,
            osd_alpha: 0.0,
            status: String::new(),
            glyph_progress: 1.0,
            glyph_playing: false,
            focused: None,
            tooltip: None,
            panel: None,
            panel_open: false,
            panel_t: 0.0,
            panel_top: 0.0,
            pip: false,
            orient: None,
            orient_hot: false,
            subtitle: String::new(),
            audio: None,
            working: None,
        }
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Layer {
        pub model: RefCell<Model>,
        /// Textures of the glass panels and icons.
        pub cache: RefCell<Cache>,
        /// Told when the layer is given a new size.
        pub on_resize: RefCell<Option<std::rc::Rc<dyn Fn()>>>,
        /// The accessible objects of the controls, once something asked for them.
        pub a11y: RefCell<Option<a11y::Tree>>,
        /// The first of them, for `first_accessible_child` (which GTK may call while the tree is
        /// being updated, so it is kept apart).
        pub a11y_first: RefCell<Option<gtk::Accessible>>,
        pub a11y_started: Cell<bool>,
        /// An update of the accessible objects is queued.
        pub a11y_queued: Cell<bool>,
        /// The window's activation is followed (the focus is only exposed while it is active).
        pub a11y_window: Cell<bool>,
        /// A screen reader set the value of a slider.
        pub on_value: RefCell<Option<a11y::ValueFn>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Layer {
        const NAME: &'static str = "LanternaControlsLayer";
        type Type = super::Layer;
        type ParentType = gtk::Widget;
        // Re-implemented over the widget's own, for the children that are not widgets.
        type Interfaces = (gtk::Accessible,);
    }

    impl ObjectImpl for Layer {}

    impl AccessibleImpl for Layer {
        fn first_accessible_child(&self) -> Option<gtk::Accessible> {
            // Assistive technology is looking: from now on the controls are described.
            self.obj().start_a11y();
            self.a11y_first.borrow().clone()
        }
    }

    impl WidgetImpl for Layer {
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.model
                .borrow_mut()
                .sync_geometry(width as f32, height as f32);
            let on_resize = self.on_resize.borrow().clone();
            if let Some(f) = on_resize {
                f();
            }
            self.obj().queue_a11y();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let model = self.model.borrow();
            let widget: &gtk::Widget = obj.upcast_ref();
            draw(&Painter::new(snapshot, widget, &self.cache), &model, w, h);
        }
    }
}

glib::wrapper! {
    pub struct Layer(ObjectSubclass<imp::Layer>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Layer {
    pub fn new() -> Layer {
        let layer: Layer = glib::Object::new();
        layer.set_can_target(false);
        layer.set_can_focus(false);
        layer.set_focusable(false);
        layer
    }

    /// Reads or changes the model; the caller asks for the redraw.
    pub fn with<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
        let r = f(&mut self.imp().model.borrow_mut());
        self.queue_a11y();
        r
    }

    /// `f` runs when a screen reader sets the value of the seek or volume slider; it returns
    /// whether the value was taken.
    pub fn connect_a11y_value(&self, f: impl Fn(WidgetId, f64) -> bool + 'static) {
        *self.imp().on_value.borrow_mut() = Some(Rc::new(f));
    }

    /// Starts describing the controls to assistive technology (once). Called when a screen reader
    /// asks for the layer's children and when the keyboard moves the focus ring, which is how a
    /// screen reader user goes through the controls; before that nothing is built.
    pub fn start_a11y(&self) {
        let imp = self.imp();
        if imp.a11y_started.replace(true) {
            return;
        }
        let weak = self.downgrade();
        let on_value: a11y::ValueFn = Rc::new(move |id, v| {
            let f = weak
                .upgrade()
                .and_then(|l| l.imp().on_value.borrow().clone());
            f.is_some_and(|f| f(id, v))
        });
        *imp.a11y.borrow_mut() = Some(a11y::Tree::new(on_value));
        self.sync_a11y();
    }

    /// Queues an update of the accessible objects (coalesced to one per main loop turn).
    fn queue_a11y(&self) {
        let imp = self.imp();
        if !imp.a11y_started.get() || imp.a11y_queued.replace(true) {
            return;
        }
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(layer) = weak.upgrade() {
                layer.sync_a11y();
            }
        });
    }

    fn sync_a11y(&self) {
        let imp = self.imp();
        imp.a11y_queued.set(false);
        let mut specs = {
            let model = imp.model.borrow();
            a11y::describe(&model, self.width() as f32, self.height() as f32)
        };
        // Like real widgets, a control has the focus only while its window is the active one.
        let window = self.root().and_downcast::<gtk::Window>();
        if let Some(window) = window.as_ref()
            && !imp.a11y_window.replace(true)
        {
            let weak = self.downgrade();
            window.connect_is_active_notify(move |_| {
                if let Some(layer) = weak.upgrade() {
                    layer.queue_a11y();
                }
            });
        }
        let active = window.is_some_and(|w| w.is_active());
        if !active {
            for s in &mut specs {
                s.focused = false;
            }
        }
        let Ok(mut tree) = imp.a11y.try_borrow_mut() else {
            // Re-entered from GTK while updating: the queued update catches up.
            self.queue_a11y();
            return;
        };
        if let Some(tree) = tree.as_mut() {
            tree.sync(&specs, self.upcast_ref(), &imp.a11y_first, active);
        }
    }

    /// `f` runs whenever the layer gets a new size (not while the model is borrowed).
    pub fn connect_resized(&self, f: impl Fn() + 'static) {
        *self.imp().on_resize.borrow_mut() = Some(std::rc::Rc::new(f));
    }

    pub fn read<R>(&self, f: impl FnOnce(&Model) -> R) -> R {
        f(&self.imp().model.borrow())
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing

fn draw(p: &Painter, m: &Model, w: f32, h: f32) {
    // The bar, the tooltip and the centred feedback keep to the room left of the side panel.
    let cw = m.content_width(w);
    if !m.subtitle.is_empty() {
        draw_subtitle(p, m, cw, h);
    }
    if let Some(audio) = m.audio.as_ref().filter(|_| m.wanted) {
        // The open settings dim the cover like the rest of the window.
        p.snap.push_opacity(f64::from(1.0 - 0.58 * m.panel_t));
        draw_audio(p, audio, w, h);
        p.snap.pop();
    }
    if m.wanted && m.controls_t > 0.0 {
        let t = m.controls_t;
        let compact = m.audio_compact();
        p.snap.push_opacity(f64::from(t));
        if m.header_visible && !compact {
            p.wash(Rect::new(0.0, 0.0, w, theme::TOP_H), 0.0, theme::TOP_SHADE);
        }
        let r = m.bar_rect(w, h);
        let slide = (1.0 - layout::settle(t)) * theme::BAR_SLIDE;
        p.snap.save();
        p.translate(r.x, r.y + slide);
        let body = Rect::new(0.0, 0.0, r.w, r.h);
        let radius = if compact {
            theme::AUDIO_BAR_RADIUS
        } else {
            body.h / 2.0
        };
        p.glass(body, radius, theme::GLASS);
        for widget in m.bar.widgets.iter().filter(|w| w.visible) {
            draw_widget(p, widget);
        }
        p.snap.restore();
        if let Some(tip) = &m.tooltip {
            draw_tooltip(p, tip, r.y, cw);
        }
        if let Some(view) = m.orient {
            // The orientation sphere fades and slides with the controls, from the top.
            let c = orient_sphere::rect(cw, m.panel_top);
            p.snap.save();
            p.translate(0.0, -slide);
            p.glass(c, c.w / 2.0, theme::GLASS);
            orient_sphere::draw(p, c, view, m.orient_hot);
            p.snap.restore();
        }
        p.snap.pop();
    }
    if m.glyph_progress < 1.0 {
        draw_glyph(p, m, cw, h);
    }
    if !m.status.is_empty() {
        draw_status(p, m, cw, h);
    }
    if let (Some(work), Some(area)) = (&m.working, m.working_area(cw, h)) {
        draw_working(p, work, area);
    }
    if m.osd_alpha > 0.0 && !m.osd_text.is_empty() {
        draw_osd(p, m, cw, h);
    }
    if let Some(panel) = m.panel.as_ref().filter(|_| m.panel_t > 0.0) {
        draw_panel(
            p,
            panel,
            m.panel_t,
            layout::panel_rect(w, h, m.panel_top, m.panel_width(w)),
        );
    }
}

/// The cover of an audio file with its title and details: at the left of the bar in the compact
/// window, big and centred in full screen.
fn draw_audio(p: &Painter, audio: &AudioView, w: f32, h: f32) {
    let g = audio.geometry(w, h);
    let (x, y) = audio.origin(&g);
    p.snap.save();
    p.translate(x, y);
    p.audio_cover(g.cover, audio.cover.as_ref());
    let align = if g.centered {
        Align::Center
    } else {
        Align::Left
    };
    p.text(&audio.title, g.title, align, Font::TITLE, theme::TEXT);
    if let Some(r) = g.details {
        p.text(&audio.details, r, align, Font::NOTE, theme::TEXT_DIM);
    }
    p.snap.restore();
}

/// The side panel: a glass body that slides in from the right while it fades.
fn draw_panel(p: &Painter, panel: &Panel, t: f32, at: Rect) {
    let slide = (1.0 - layout::settle(t)) * theme::SETTINGS_SLIDE;
    p.snap.push_opacity(f64::from(t));
    p.glass(
        Rect::new(at.x + slide, at.y, at.w, at.h),
        theme::SETTINGS_RADIUS,
        theme::SETTINGS_BG,
    );
    p.snap.save();
    p.translate(at.x + slide, at.y);
    panel.draw(p);
    p.snap.restore();
    p.snap.pop();
}

fn draw_widget(p: &Painter, w: &Widget) {
    let r = w.rect;
    let radius = r.h / 2.0;
    match &w.kind {
        Kind::Icon(icon) => {
            let is_play = w.id == WidgetId::PlayPause;
            if is_play {
                p.medallion(r, theme::MEDALLION);
            }
            draw_hover(p, w);
            if w.pressed && w.enabled {
                p.fill_rrect(r.inflate(-1.0, -1.0), radius - 1.0, theme::PRESSED_BG);
            }
            let color = if !w.enabled {
                theme::ICON_DISABLED
            } else if w.active {
                theme::WARM
            } else {
                theme::ICON
            };
            let size = if is_play {
                theme::PLAY_ICON_SIZE
            } else {
                theme::ICON_SIZE
            };
            // The visual centre of the triangular play glyph is left of its box centre.
            let (cx, cy) = r.center();
            let dx = if *icon == Icon::Play { 1.0 } else { 0.0 };
            p.icon(*icon, cx + dx, cy, size, color);
            if w.active {
                p.fill_circle(cx, cy + 13.0, 1.6, theme::WARM);
            }
        }
        Kind::Label {
            text,
            right_aligned,
        } => {
            draw_hover(p, w);
            let color = if w.enabled && *right_aligned {
                theme::TEXT
            } else {
                theme::TEXT_DIM
            };
            if w.pressed && w.clickable {
                p.fill_rrect(r, radius, theme::PRESSED_BG);
            }
            p.text(
                text,
                r,
                if *right_aligned {
                    Align::Right
                } else {
                    Align::Left
                },
                Font::BODY,
                color,
            );
        }
        Kind::Slider(s) => {
            let expanded = if w.pressed { 1.0 } else { w.hover_t };
            draw_slider(p, r, s, w.enabled, expanded);
            if w.focused {
                p.focus(r.inflate(5.0, 8.0), 10.0);
            }
            return;
        }
    }
    if w.focused {
        p.focus(r, radius);
    }
}

/// Faint pill behind a hovered button (fades with the hover amount).
fn draw_hover(p: &Painter, w: &Widget) {
    if w.hover_t <= 0.0 || !w.enabled || shape_of(w.id) == Shape::Slider {
        return;
    }
    let r = w.rect;
    p.fill_rrect(r, r.h / 2.0, theme::HOVER_BG.faded(w.hover_t));
    p.stroke_rrect(
        r,
        r.h / 2.0,
        p.hairline,
        theme::BUTTON_BORDER.faded(w.hover_t),
    );
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn draw_slider(p: &Painter, rect: Rect, s: &Slider, enabled: bool, expanded: f32) {
    let th = lerp(s.track_h, s.track_hover_h, expanded);
    let (_, cy) = rect.center();
    let track = Rect::new(rect.x, cy - th / 2.0, rect.w, th);
    let dim = if enabled { 1.0 } else { 0.5 };
    let played_x = track.x + track.w * s.value;
    let buffered_x = track.x + track.w * s.buffered;
    for (a, b) in layout::track_segments(&s.ticks) {
        let gap = theme::CHAPTER_GAP / 2.0;
        let x0 = track.x + track.w * a + if a > 0.0 { gap } else { 0.0 };
        let x1 = track.x + track.w * b - if b < 1.0 { gap } else { 0.0 };
        if x1 <= x0 {
            continue;
        }
        p.push_clip(Rect::new(x0, track.y, x1 - x0, track.h));
        p.fill_rrect(track, th / 2.0, theme::SLIDER_REST.faded(dim));
        if buffered_x > x0 {
            p.fill_rrect(
                Rect::new(track.x, track.y, buffered_x - track.x, track.h),
                th / 2.0,
                theme::SLIDER_BUFFERED.faded(dim),
            );
        }
        if played_x > x0 {
            p.fill_rrect(
                Rect::new(track.x, track.y, played_x - track.x, track.h),
                th / 2.0,
                theme::SLIDER_PLAYED.faded(dim),
            );
        }
        p.pop();
    }
    if enabled {
        if let Some((a, b)) = s.loop_points {
            let ax = track.x + track.w * a;
            match b {
                // The repeated stretch is the track itself in the warm colour.
                Some(b) => {
                    let width = track.w * (b - a);
                    p.fill_rrect(
                        Rect::new(ax, track.y, width.max(1.0), th),
                        (width / 2.0).clamp(0.0, th / 2.0),
                        theme::WARM,
                    );
                }
                // The first point alone is a tick across the track.
                None => p.fill_rrect(
                    Rect::new(ax - 1.0, track.y - 4.0, 2.0, th + 8.0),
                    1.0,
                    theme::WARM,
                ),
            }
        }
        let knob = lerp(3.5, theme::KNOB_R, expanded);
        p.fill_circle(played_x, cy + 0.75, knob + 1.0, Color::black(0.28));
        p.fill_circle(played_x, cy, knob, theme::SLIDER_PLAYED);
    }
}

fn draw_tooltip(p: &Painter, tip: &Tooltip, bar_y: f32, w: f32) {
    let text_w = p.measure(&tip.text, Font::CAPTION);
    let g = layout::tooltip_geometry(tip.anchor_x, bar_y, w, text_w, tip.aspect, tip.with_thumb);
    p.glass(g.body, g.radius, theme::FLOATING_GLASS);
    if let Some(area) = g.image {
        let inner = (g.radius - theme::TOOLTIP_PAD)
            .min(area.w / 2.0)
            .min(area.h / 2.0);
        match &tip.thumb {
            Some(texture) => p.image(texture, area, inner),
            None => p.fill_rrect(area, inner, theme::THUMB_PLACEHOLDER),
        }
        p.stroke_rrect(area, inner, p.hairline, theme::BUTTON_BORDER);
    }
    p.text(
        &tip.text,
        g.caption,
        Align::Center,
        Font::CAPTION,
        theme::TEXT,
    );
}

fn draw_glyph(p: &Painter, m: &Model, w: f32, h: f32) {
    let pr = m.glyph_progress;
    let (cx, cy) = (w / 2.0, h / 2.0);
    let k = 0.78 + 0.32 * layout::settle(pr);
    p.snap.push_opacity(f64::from(1.0 - pr * pr));
    p.snap.save();
    p.translate(cx, cy);
    p.snap.scale(k, k);
    let d = theme::GLYPH_DIAMETER;
    p.glass(Rect::new(-d / 2.0, -d / 2.0, d, d), d / 2.0, theme::GLASS);
    let (icon, dx) = if m.glyph_playing {
        (Icon::Pause, 0.0)
    } else {
        (Icon::Play, 1.5)
    };
    p.icon(icon, dx, 0.0, theme::GLYPH_ICON_SIZE, theme::TEXT);
    p.snap.restore();
    p.snap.pop();
}

/// The subtitle of a 360 video, above the bar like mpv's own: the bottom margin of the normal
/// subtitles when the controls are hidden, the bar's strip when they are shown.
fn draw_subtitle(p: &Painter, m: &Model, w: f32, h: f32) {
    let size = (h / 22.0).clamp(16.0, 42.0);
    let font = Font {
        size,
        weight: gtk::pango::Weight::Normal,
    };
    let rest = h * 0.05;
    let strip = layout::bar_height(m.pip) + layout::bar_margin(m.pip) + theme::SUBTITLE_BAR_GAP;
    let bottom = h - (rest + (strip - rest).max(0.0) * m.controls_t);
    let line_h = (size * 1.3).round();
    let lines: Vec<&str> = m
        .subtitle
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    let width = w * 0.9;
    let shadow = Color::rgba(0.0, 0.0, 0.0, 0.9);
    for (i, line) in lines.iter().rev().enumerate() {
        let y = bottom - line_h * (i as f32 + 1.0);
        let at = |dx: f32, dy: f32| Rect::new((w - width) / 2.0 + dx, y + dy, width, line_h);
        for (dx, dy) in [(-1.5, 0.0), (1.5, 0.0), (0.0, -1.5), (0.0, 1.5)] {
            p.text(line, at(dx, dy), Align::Center, font, shadow);
        }
        p.text(line, at(0.0, 0.0), Align::Center, font, theme::TEXT);
    }
}

/// Where the message pill starts: below the header bar while that is on screen.
fn osd_top(m: &Model, w: f32, h: f32) -> f32 {
    if m.empty {
        let rows = super::empty::visible_rows((w, h), m.recent_count);
        super::empty::osd_top(h, m.header_visible, rows)
    } else if m.pip {
        // The small window has no room to spare above the picture (like Windows).
        OSD_TOP_PIP
    } else if m.header_visible {
        lerp(theme::OSD_TOP, OSD_TOP_UNDER_HEADER, m.controls_t)
    } else {
        theme::OSD_TOP
    }
}

/// The casting status: a pill like the message one, centred over the video, and below the message
/// line where that is taken (the compact windows).
fn draw_status(p: &Painter, m: &Model, w: f32, h: f32) {
    let text_w = p.measure(&m.status, Font::OSD);
    let width = layout::osd_width(text_w, w);
    let hgt = theme::OSD_PILL_H;
    let below_message = osd_top(m, w, h) + hgt + 8.0;
    let top = if m.pip || m.audio.is_some() {
        below_message
    } else {
        ((h - hgt) / 2.0).max(below_message)
    };
    let body = Rect::new((w - width) / 2.0, top, width, hgt);
    p.glass(body, hgt / 2.0, theme::FLOATING_GLASS);
    p.text(
        &m.status,
        Rect::new(
            body.x + theme::OSD_PAD_X,
            body.y,
            (width - 2.0 * theme::OSD_PAD_X).max(0.0),
            hgt,
        ),
        Align::Center,
        Font::OSD,
        theme::TEXT,
    );
}

/// The pill of the automatic translation: a turning arc and the text, centred in `area`.
fn draw_working(p: &Painter, work: &Working, area: Rect) {
    let (pad, d) = (theme::WORKING_PAD_X, theme::WORKING_SPINNER);
    let text_w = p.measure(&work.text, Font::OSD);
    let text_x = pad + d + theme::WORKING_SPINNER_GAP;
    let width = (text_x + text_w.ceil() + pad + 4.0).min(area.w);
    let body = Rect::new(
        area.x + (area.w - width) / 2.0,
        area.y,
        width,
        theme::WORKING_H,
    );
    p.snap.push_opacity(f64::from(work.opacity()));
    p.glass(body, body.h / 2.0, theme::FLOATING_GLASS);
    p.text(
        &work.text,
        Rect::new(
            body.x + text_x,
            body.y,
            (width - text_x - pad).max(0.0),
            body.h,
        ),
        Align::Center,
        Font::OSD,
        theme::TEXT,
    );
    let angle = work
        .frame_at
        .duration_since(work.shown_at)
        .as_secs_f64()
        .fract() as f32
        * 360.0;
    let (cx, cy) = (body.x + pad + d / 2.0, body.y + body.h / 2.0);
    p.snap.save();
    p.translate(cx, cy);
    p.snap.rotate(angle);
    p.spinner_arc(d / 2.0 - 2.0, theme::TEXT);
    p.snap.restore();
    p.snap.pop();
}

fn draw_osd(p: &Painter, m: &Model, w: f32, h: f32) {
    let text_w = p.measure(&m.osd_text, Font::OSD);
    let severity = m.osd_severity;
    let width = notice::pill_width(text_w, severity, w);
    let hgt = theme::OSD_PILL_H;
    let top = osd_top(m, w, h);
    let a = m.osd_alpha;
    let body = Rect::new(
        (w - width) / 2.0,
        top - 5.0 * (1.0 - layout::settle(a)),
        width,
        hgt,
    );
    p.snap.push_opacity(f64::from(a));
    p.glass(body, hgt / 2.0, theme::FLOATING_GLASS);
    let lead = severity.icon_extent();
    p.text(
        &m.osd_text,
        Rect::new(
            body.x + theme::OSD_PAD_X + lead,
            body.y,
            notice::text_width(width, severity),
            hgt,
        ),
        Align::Center,
        Font::OSD,
        theme::TEXT,
    );
    let icon = theme::OSD_ICON;
    notice::draw_icon(
        p,
        severity,
        Rect::new(
            body.x + theme::OSD_PAD_X,
            body.y + (hgt - icon) / 2.0,
            icon,
            icon,
        ),
    );
    p.snap.pop();
}

#[cfg(test)]
pub(super) mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::strings::{Key, Lang};
    use crate::ui::model::{AbLoop, BarView};
    use crate::ui::playlist::PlaylistPanel;

    /// Draws a frame of the layer (the bar with the A-B repeat, the playlist panel) over a stand-in
    /// for a video into PNG files in `dir`, to look at them. Called by `ui::render_png`, which has
    /// initialised GTK.
    pub(crate) fn render_png(dir: &str) {
        crate::strings::set_language(crate::strings::Lang::En);
        let (w, h) = (1280.0_f32, 720.0_f32);
        let widget: gtk::Widget = gtk::DrawingArea::new().upcast();
        let view = |ab_loop| BarView {
            has_media: true,
            position: 150.0,
            duration: 600.0,
            buffered: 330.0,
            volume: 80.0,
            has_previous: true,
            has_next: true,
            ab_loop,
            ..BarView::default()
        };
        let frame = |name: &str, m: &Model| {
            let snap = gtk::Snapshot::new();
            snap.append_color(
                &gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0),
                &gtk::graphene::Rect::new(0.0, 0.0, w, h),
            );
            let cache = RefCell::new(crate::ui::paint::Cache::new());
            draw(&Painter::new(&snap, &widget, &cache), m, w, h);
            let node = snap.to_node().expect("something was drawn");
            let renderer = gtk::gsk::CairoRenderer::new();
            renderer.realize(None::<&gtk::gdk::Surface>).unwrap();
            renderer
                .render_texture(&node, None)
                .save_to_png(format!("{dir}/{name}-{}x{}.png", w as i32, h as i32))
                .unwrap();
            renderer.unrealize();
        };
        let model = |ab_loop| {
            let mut m = Model {
                wanted: true,
                empty: false,
                controls_t: 1.0,
                panel_top: 47.0,
                ..Model::default()
            };
            m.sync_geometry(w, h);
            m.bar.apply_view(&view(ab_loop));
            m
        };
        frame("ab-point", &model(AbLoop::Point(120.0)));
        frame("ab-range", &model(AbLoop::Range(120.0, 300.0)));
        // The indicator of the automatic translation, with and without the controls.
        for (name, t) in [("controls", 1.0), ("no-controls", 0.0)] {
            let mut m = model(AbLoop::Off);
            m.controls_t = t;
            m.set_working(Some(crate::strings::text(Key::TranslateWorking)));
            // The fade-in is over a moment later.
            std::thread::sleep(theme::WORKING_FADE + std::time::Duration::from_millis(30));
            m.tick_working();
            frame(&format!("working-{name}"), &m);
        }
        // The longest notices, the Insta360 ones, in the languages where they are longest.
        for lang in [Lang::En, Lang::De, Lang::Ru] {
            crate::strings::set_language(lang);
            for (name, key) in [
                ("preview", Key::OsdInsta360Preview),
                ("missing-twin", Key::OsdInsta360MissingTwin),
            ] {
                let mut m = model(AbLoop::Off);
                m.osd_text =
                    crate::strings::text_with(key, &[("file", "VID_20250901_103740_10_015.insv")]);
                m.osd_alpha = 1.0;
                m.osd_severity = Severity::Warning;
                frame(&format!("osd-insta360-{name}-{}", lang.code()), &m);
            }
        }
        crate::strings::set_language(Lang::En);
        // One notice of each severity, and the icons four times larger.
        for (name, severity, key) in [
            ("info", Severity::Info, Key::ScreenshotSaved),
            ("warning", Severity::Warning, Key::OsdInsta360MissingLens),
            ("error", Severity::Error, Key::ErrorOpen),
        ] {
            let mut m = model(AbLoop::Off);
            m.osd_text = crate::strings::text(key).to_owned();
            m.osd_alpha = 1.0;
            m.osd_severity = severity;
            frame(&format!("osd-{name}"), &m);
        }
        let zoomed = |name: &str, size: f32, scale: f32, paint: &dyn Fn(&Painter)| {
            let snap = gtk::Snapshot::new();
            snap.scale(scale, scale);
            snap.append_color(
                &gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0),
                &gtk::graphene::Rect::new(0.0, 0.0, size, size),
            );
            let cache = RefCell::new(crate::ui::paint::Cache::new());
            paint(&Painter::new(&snap, &widget, &cache));
            let node = snap.to_node().expect("something was drawn");
            let renderer = gtk::gsk::CairoRenderer::new();
            renderer.realize(None::<&gtk::gdk::Surface>).unwrap();
            renderer
                .render_texture(&node, None)
                .save_to_png(format!("{dir}/{name}.png"))
                .unwrap();
            renderer.unrealize();
        };
        zoomed("notice-icons-x4", 40.0, 4.0, &|p| {
            let icon = theme::OSD_ICON;
            p.fill_rrect(Rect::new(0.0, 0.0, 40.0, 20.0), 0.0, theme::FLOATING_GLASS);
            notice::draw_icon(p, Severity::Warning, Rect::new(3.0, 3.0, icon, icon));
            notice::draw_icon(p, Severity::Error, Rect::new(23.0, 3.0, icon, icon));
        });
        // The orientation sphere at rest, turned (yaw, pitch, roll) and under the pointer.
        let d = theme::ORIENT_SIZE;
        for (name, yaw, pitch, roll, hot) in [
            ("front", 0.0, 0.0, 0.0, false),
            ("turned", 60.0, 25.0, 10.0, false),
            ("back-hot", 180.0, -30.0, 0.0, true),
        ] {
            let view = OrientView {
                yaw,
                pitch,
                roll,
                fov: 100.0,
            };
            zoomed(&format!("orient-{name}-x4"), d, 4.0, &|p| {
                let r = Rect::new(0.0, 0.0, d, d);
                p.glass(r, d / 2.0, theme::GLASS);
                orient_sphere::draw(p, r, view, hot);
            });
        }
        let mut m = model(AbLoop::Off);
        m.orient = Some(OrientView {
            yaw: 60.0,
            pitch: 25.0,
            roll: 10.0,
            fov: 100.0,
        });
        frame("orient", &m);
        let mut m = model(AbLoop::Range(120.0, 300.0));
        let names = [
            "Holiday in Lisbon.mp4",
            "Trailer (final cut).mkv",
            "A very long file name that does not fit the width of the playlist panel.mp4",
            "Concert 2024 - part 1.webm",
            "Concert 2024 - part 2.webm",
            "Interview.mov",
            "Rotated phone clip.mp4",
            "Sunset timelapse.mp4",
            "Tutorial 01.mp4",
            "Tutorial 02.mp4",
            "Tutorial 03.mp4",
            "Tutorial 04.mp4",
        ];
        let at = layout::panel_rect(w, h, m.panel_top, theme::SETTINGS_W);
        let mut panel = PlaylistPanel::new(
            at.w,
            at.h,
            names
                .iter()
                .map(|n| std::path::PathBuf::from(format!("/media/{n}")))
                .collect(),
            2,
        );
        panel.hot = Some(crate::ui::playlist::Part::File(5));
        panel.focus_part(crate::ui::playlist::Part::File(3));
        m.panel = Some(Panel::Playlist(panel));
        m.panel_open = true;
        m.panel_t = 1.0;
        m.sync_geometry(w, h);
        frame("playlist", &m);
    }

    #[test]
    fn the_working_indicator_fades_in_and_is_held_before_it_fades_out() {
        let mut m = Model::default();
        assert!(!m.set_working(None));
        assert!(m.set_working(Some("Translating")));
        assert!(
            !m.set_working(Some("Translating")),
            "same text, nothing to redraw"
        );
        // Cleared at once, it still stays for the minimum time.
        assert!(m.set_working(None));
        assert!(m.working.is_some());
        let w = m.working.as_ref().unwrap();
        assert!(w.fade_out_at.unwrap() >= w.fade_in_at + theme::WORKING_MIN_SHOW);
        // Wanted again before it is gone: it stays.
        assert!(m.set_working(Some("Translating")));
        assert!(m.working.as_ref().unwrap().fade_out_at.is_none());
    }

    #[test]
    fn the_working_indicator_sits_above_the_subtitles_and_only_in_a_full_window() {
        let mut m = Model {
            wanted: true,
            empty: false,
            ..Model::default()
        };
        let (w, h) = (1280.0, 720.0);
        let area = m.working_area(w, h).expect("room in a normal window");
        assert_eq!(area.h, theme::WORKING_H);
        assert!(area.bottom() < h - theme::WORKING_SUBTITLE_CLEARANCE);
        // Raising the controls moves it up above the bar.
        m.controls_t = 1.0;
        assert!(m.working_area(w, h).unwrap().y < area.y);
        // Not in the small window, nor in a window too low or too narrow.
        assert!(m.working_area(w, 200.0).is_none());
        assert!(m.working_area(150.0, h).is_none());
        m.pip = true;
        assert!(m.working_area(w, h).is_none());
        m.pip = false;
        m.wanted = false;
        assert!(m.working_area(w, h).is_none());
    }
}
