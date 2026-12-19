//! The controls laid over the video, with the look of the Windows app: bottom bar, OSD pill, centre
//! play/pause glyph and the header bar that fades together with them.
//!
//! [`layer::Layer`] draws; this module decides: it turns controller updates into what the layer
//! shows, hit-tests the pointer against the bar, runs the fades from the frame clock (only while
//! something moves) and hides the controls and the cursor after two idle seconds of playback.

mod a11y;
mod about;
mod anim;
mod audio;
mod auto_translate_ui;
mod cast_ui;
mod commands;
mod confirm;
mod empty;
mod layer;
mod layout;
mod look;
mod menus;
mod model;
mod notice;
mod open;
mod options;
mod orient_sphere;
mod paint;
mod panel;
mod panel_ui;
mod pip;
mod playlist;
mod playlist_ui;
mod raster;
mod scrub;
mod settings;
mod shortcuts;
mod speech_ui;
mod thumb;
mod translate_ui;
mod video_ui;

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use lanterna_core::{PlaybackState, Projection, ProjectionOverride, TrackKind, ViewState};

use self::anim::{Animator, Target};
pub use self::empty::Empty;
pub use self::layer::Layer;
use self::layer::Tooltip;
use self::layout::WidgetId;
pub use self::model::AbLoop;
use self::model::BarView;
use self::notice::Severity;
use self::scrub::Throttle;
pub use self::settings::LANGUAGES;
use self::thumb::{ThumbCache, ThumbRequest, ThumbResult, ThumbWorker, bucket_of};
use crate::controller::{Controller, Update};
use crate::input::{Command, SMOOTH_PIXELS_PER_STEP, WheelSteps};
use crate::recent;
use crate::strings::Key;
use crate::{startup, strings, theme, util, window};

thread_local! {
    /// The first video frame has been drawn.
    static FIRST_FRAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Runs when it is: the controls wait for it before drawing anything, so they never delay it.
    static ON_FIRST_FRAME: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// The video drew a frame. The first one lets the controls appear.
pub fn first_frame_shown() {
    if FIRST_FRAME.replace(true) {
        return;
    }
    if let Some(hook) = ON_FIRST_FRAME.take() {
        // Off this render: the frame is still being presented.
        glib::idle_add_local_once(hook);
    }
}

/// The window pieces the controls attach to.
pub struct Parts {
    pub overlay: gtk::Overlay,
    pub header: adw::HeaderBar,
    pub layer: Layer,
    pub empty: Empty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    None,
    Seek,
    Volume,
}

struct State {
    anim: Animator,
    ticking: bool,
    /// A file is loaded, so the controls exist.
    wanted: bool,
    controls_visible: bool,
    last_activity: Instant,
    /// Pointer position in window coordinates while it is inside the window.
    mouse: Option<(f32, f32)>,
    cursor_hidden: bool,
    hot: Option<WidgetId>,
    pressed: Option<WidgetId>,
    drag: Drag,
    /// Position under the pointer while the seek bar is dragged.
    scrub: Option<f64>,
    /// Position the seek bar keeps showing after a release until the player catches up.
    seek_shown: Option<(f64, Instant)>,
    show_remaining: bool,
    last_paused: Option<bool>,
    last_eof: bool,
    last_subtitle: Option<i64>,
    folder: Option<(usize, usize)>,
    chapters: Vec<f64>,
    chapter_titles: Vec<String>,
    /// The open file, for the previews; None for a file without video.
    media_path: Option<std::path::PathBuf>,
    has_video: bool,
    /// The open file is audio: the compact player window, and no video tools.
    audio: bool,
    thumb_aspect: f32,
    /// Second mpv that makes the previews, created on the first hover.
    thumbs: Option<ThumbWorker>,
    thumb_cache: ThumbCache<gdk::Texture>,
    /// Preview asked for (and waiting for the debounce), by 5 s bucket.
    thumb_wanted: Option<u64>,
    /// Buckets whose preview could not be made: time-only, not asked for again.
    thumb_failed: std::collections::HashSet<u64>,
    thumb_timer: Option<glib::SourceId>,
    tooltip_visible: bool,
    /// Rate limit of the keyframe seeks while dragging, and the trailing one.
    scrub_throttle: Throttle,
    scrub_timer: Option<glib::SourceId>,
    popover_open: bool,
    /// Aspect ratio chosen from the menu for the open file.
    aspect: crate::menu::Aspect,
    /// The A-B repeat of the open file, as drawn on the seek bar.
    ab_loop: AbLoop,
    /// Another file was asked for and has not loaded: what needs the open file waits (the old media
    /// is still there meanwhile).
    loading: u32,
    /// The playlist plays in shuffled order (read back from the player).
    shuffled: bool,
    /// "Fill screen": the picture crops the black bars (a session setting).
    fill_screen: bool,
    /// Effective orientation of the open video in degrees clockwise: the file's own rotation plus
    /// the user's.
    rotation: u32,
    /// The video showed its first frame; before that nothing of the controls is drawn.
    ready: bool,
    /// Keys that are down (lower-cased keyvals), to tell auto-repeat from a new press.
    held: std::collections::HashSet<u32>,
    /// The control with the keyboard focus ring (Tab), if any.
    focus: Option<WidgetId>,
    wheel: WheelSteps,
    /// Where a press on the video started, while it may still become a window drag.
    window_drag_from: Option<(f32, f32)>,
    /// The press became a window drag: it is not a click.
    window_dragged: bool,
    idle_timer: Option<glib::SourceId>,
    osd_timer: Option<glib::SourceId>,
    /// Builds the text of the last playback message in the active language.
    osd_render: Option<Rc<dyn Fn() -> String>>,
    click_timer: Option<glib::SourceId>,
    /// The open dialog is on screen.
    dialog_open: bool,
    /// The settings or the about panel is open (or sliding in).
    panel_open: bool,
    /// The part of the panel the button went down on.
    panel_pressed: Option<panel_ui::PanelPart>,
    /// Where the licence texts were found when the about panel opened.
    licences: Option<panel_ui::Licences>,
    /// The `sub-pos` (percent) the player was last told to use for the subtitles.
    sub_pos: i64,
    /// How the open file is drawn: a sphere (360) or flat.
    projection: Projection,
    /// The hint about keeping the window on top was shown (once per session).
    pip_hint_shown: bool,
    /// The 360 mode chosen from the menu for the open file (`None`: automatic).
    proj_choice: Option<ProjectionOverride>,
    /// A drag on the video that turns a 360 view.
    look: Option<look::LookDrag>,
    /// The view keeps turning after a drag was released.
    inertia: Option<crate::look360::Inertia>,
    inertia_t: Instant,
    inertia_ticking: bool,
    /// The animated return to the initial view: where it starts and ends.
    view_reset: Option<(ViewState, ViewState)>,
    /// The button went down on the orientation sphere (a click there resets the view).
    orient_pressed: bool,
    /// Scale of the touchpad pinch at the last step.
    pinch_last: f64,
    /// Origin of the clock of the drag samples.
    epoch: Instant,
    /// Output devices the player listed when a menu last opened, as `(name, description)`.
    audio_devices: Vec<(String, String)>,
    /// Makes the thumbnails of Continue watching; it lives only while the start screen shows.
    recent_thumbs: Option<ThumbWorker>,
    /// Size in pixels of the open video.
    video_size: (u32, u32),
    /// mpv's own subtitles are hidden and the layer draws them (a 360 video).
    sub_hidden: bool,
    /// The crop mpv was told to apply (the first eye of a stereo sphere) or restore.
    crop: Option<(u32, u32)>,
}

struct Inner {
    /// The video path, told when a 360 view turns without a new frame.
    video: crate::video::VideoView,
    layer: Layer,
    window: adw::ApplicationWindow,
    header: adw::HeaderBar,
    overlay: gtk::Overlay,
    empty: Empty,
    controller: Rc<Controller>,
    menus: std::cell::OnceCell<menus::Menus>,
    s: RefCell<State>,
    /// The TVs found and the cast mode.
    cast: RefCell<crate::cast::CastState>,
    /// What the cast worker threads report, for the main loop.
    cast_events: std::sync::Arc<crate::cast::Events>,
    /// The generated subtitles: the run, the track and what the worker threads report.
    speech: RefCell<speech_ui::SpeechUi>,
    /// The translation of subtitles: the run and the translated track.
    translate: RefCell<translate_ui::TranslateUi>,
    /// Automatic translation: the question, the option's runs and the indicator.
    auto: RefCell<auto_translate_ui::AutoUi>,
}

pub struct Controls {
    /// Held to keep the controls alive.
    #[allow(dead_code)]
    inner: Rc<Inner>,
}

thread_local! {
    /// The controls of the main thread, for `stop_previews`.
    static ACTIVE: RefCell<Weak<Inner>> = const { RefCell::new(Weak::new()) };
}

/// Stops the preview worker and waits for it (main thread): call before libmpv goes away.
pub fn stop_previews() {
    let worker = ACTIVE
        .with(|a| a.borrow().upgrade())
        .and_then(|i| i.s.borrow_mut().thumbs.take());
    drop(worker);
}

/// Stops the TV if one is playing the file (main thread): call when the application shuts down.
/// Waits a few seconds at most, one when the session is ending (`session_ending`).
pub fn stop_cast(session_ending: bool) {
    if let Some(inner) = ACTIVE.with(|a| a.borrow().upgrade()) {
        inner.cast_shutdown(session_ending);
    }
}

/// Stops the generation of subtitles and its recognizer (main thread): call when the application
/// shuts down.
pub fn stop_speech() {
    if let Some(inner) = ACTIVE.with(|a| a.borrow().upgrade()) {
        inner.speech_shutdown();
        inner.translate_shutdown();
    }
}

impl Controls {
    /// Wires the layer, the pointer and key controllers and the controller updates together.
    pub fn attach(
        window: &adw::ApplicationWindow,
        parts: Parts,
        controller: &Rc<Controller>,
        video: crate::video::VideoView,
    ) -> Controls {
        let inner = Rc::new(Inner {
            video,
            layer: parts.layer,
            window: window.clone(),
            header: parts.header,
            overlay: parts.overlay,
            empty: parts.empty,
            controller: controller.clone(),
            menus: std::cell::OnceCell::new(),
            cast: RefCell::new(crate::cast::CastState::new()),
            cast_events: crate::cast::Events::new(),
            speech: RefCell::new(speech_ui::SpeechUi::new(crate::speech::Dirs::resolve())),
            translate: RefCell::new(translate_ui::TranslateUi::new()),
            auto: RefCell::default(),
            s: RefCell::new(State {
                anim: Animator::default(),
                ticking: false,
                wanted: false,
                controls_visible: false,
                last_activity: Instant::now(),
                mouse: None,
                cursor_hidden: false,
                hot: None,
                pressed: None,
                drag: Drag::None,
                scrub: None,
                seek_shown: None,
                show_remaining: false,
                last_paused: None,
                last_eof: false,
                last_subtitle: None,
                folder: None,
                chapters: Vec::new(),
                chapter_titles: Vec::new(),
                media_path: None,
                has_video: false,
                audio: false,
                thumb_aspect: 16.0 / 9.0,
                thumbs: None,
                thumb_cache: ThumbCache::textures(),
                thumb_wanted: None,
                thumb_failed: std::collections::HashSet::new(),
                thumb_timer: None,
                tooltip_visible: false,
                scrub_throttle: Throttle::new(theme::SCRUB_INTERVAL),
                scrub_timer: None,
                popover_open: false,
                aspect: crate::menu::Aspect::Auto,
                ab_loop: AbLoop::Off,
                loading: 0,
                shuffled: false,
                fill_screen: false,
                rotation: 0,
                ready: false,
                held: std::collections::HashSet::new(),
                focus: None,
                wheel: WheelSteps::default(),
                window_drag_from: None,
                window_dragged: false,
                idle_timer: None,
                osd_timer: None,
                osd_render: None,
                click_timer: None,
                projection: Projection::flat(),
                proj_choice: None,
                pip_hint_shown: false,
                look: None,
                inertia: None,
                inertia_t: Instant::now(),
                inertia_ticking: false,
                view_reset: None,
                orient_pressed: false,
                pinch_last: 1.0,
                epoch: Instant::now(),
                video_size: (0, 0),
                audio_devices: Vec::new(),
                recent_thumbs: None,
                sub_hidden: false,
                crop: None,
                dialog_open: false,
                panel_open: false,
                panel_pressed: None,
                licences: None,
                sub_pos: layout::SUB_POS_DEFAULT,
            }),
        });
        let empty_shown = inner.empty.is_shown();
        inner.layer.with(|m| m.empty = empty_shown);
        ACTIVE.with(|a| *a.borrow_mut() = Rc::downgrade(&inner));
        inner.connect();
        inner.install_menus();
        inner.install_cast();
        inner.install_speech();
        inner.install_credentials_cleanup();
        let weak = Rc::downgrade(&inner);
        let ready = move || {
            alive(&weak, |i| {
                i.s.borrow_mut().ready = true;
                i.sync_subtitle_inset();
                i.layer.queue_draw();
            })
        };
        if FIRST_FRAME.get() {
            ready();
        } else {
            ON_FIRST_FRAME.set(Some(Box::new(ready)));
        }
        Controls { inner }
    }
}

/// Runs `f` on the controls if they are still alive.
/// A scroll in notches: a wheel notch is 1, smooth scrolling adds up in steps of
/// `SMOOTH_PIXELS_PER_STEP` pixels.
fn wheel_notches(controller: &gtk::EventControllerScroll, dy: f64) -> f64 {
    if controller.unit() == gdk::ScrollUnit::Wheel {
        dy
    } else {
        dy / SMOOTH_PIXELS_PER_STEP
    }
}

fn alive(weak: &Weak<Inner>, f: impl FnOnce(&Rc<Inner>)) {
    if let Some(inner) = weak.upgrade() {
        f(&inner);
    }
}

impl Inner {
    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        // The controller keeps the controls alive (strong reference); everything else holds weak ones.
        self.controller.subscribe({
            let inner = self.clone();
            move |_, update| inner.on_update(update)
        });
        self.window.connect_fullscreened_notify({
            let weak = weak.clone();
            move |_| {
                alive(&weak, |i| {
                    i.audio_window_changed();
                    i.sync_bar();
                    i.apply_controls();
                })
            }
        });
        self.window.connect_maximized_notify({
            let weak = weak.clone();
            move |_| {
                alive(&weak, |i| {
                    i.audio_window_changed();
                    i.sync_bar();
                    i.apply_controls();
                })
            }
        });

        // The window changed size: the panel and the bar fit it again, and the subtitles keep their
        // place above the bar (the strip is in pixels of the new height).
        // A screen reader set the seek or volume slider.
        self.layer.connect_a11y_value({
            let weak = weak.clone();
            move |id, value| {
                let mut taken = false;
                alive(&weak, |i| taken = i.a11y_value(id, value));
                taken
            }
        });
        self.layer.connect_resized({
            let weak = weak.clone();
            move || {
                alive(&weak, |i| {
                    i.audio_resized();
                    i.sync_panel_geometry();
                    i.sync_subtitle_inset();
                })
            }
        });

        thumb::set_sink({
            let weak = weak.clone();
            move |image| alive(&weak, |i| i.on_thumb(image))
        });

        // Pointer: hover, activity and the cursor. Capture phase, so the header bar and the video
        // both report to it.
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        motion.connect_enter({
            let weak = weak.clone();
            move |_, x, y| alive(&weak, |i| i.on_motion(x as f32, y as f32))
        });
        motion.connect_motion({
            let weak = weak.clone();
            move |_, x, y| alive(&weak, |i| i.on_motion(x as f32, y as f32))
        });
        motion.connect_leave({
            let weak = weak.clone();
            move |_| alive(&weak, |i| i.on_leave())
        });
        self.overlay.add_controller(motion);

        // Press, drag and release on the bar. Capture phase and claimed, so a click on a control
        // never reaches the video.
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        drag.connect_drag_begin({
            let weak = weak.clone();
            move |gesture, x, y| alive(&weak, |i| i.on_press(gesture, x as f32, y as f32))
        });
        drag.connect_drag_update({
            let weak = weak.clone();
            move |gesture, dx, dy| {
                alive(&weak, |i| {
                    if let Some((sx, sy)) = gesture.start_point() {
                        i.on_drag(gesture, sx as f32 + dx as f32, sy as f32 + dy as f32)
                    }
                })
            }
        });
        drag.connect_drag_end({
            let weak = weak.clone();
            move |gesture, dx, dy| {
                alive(&weak, |i| {
                    if let Some((sx, sy)) = gesture.start_point() {
                        i.on_release(sx as f32 + dx as f32, sy as f32 + dy as f32)
                    }
                })
            }
        });
        drag.connect_cancel({
            let weak = weak.clone();
            move |_, _| alive(&weak, |i| i.reset_press())
        });
        self.overlay.add_controller(drag);

        // A single click on the video toggles pause once the double-click time has passed.
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.connect_pressed({
            let weak = weak.clone();
            move |_, presses, _, _| {
                alive(&weak, |i| {
                    // A new press: what the last drag left behind no longer counts (the first press
                    // after a compositor move may reach only this gesture, not the drag one).
                    i.s.borrow_mut().window_dragged = false;
                    if presses >= 2 {
                        i.cancel_click();
                    }
                })
            }
        });
        click.connect_released({
            let weak = weak.clone();
            move |_, presses, x, y| alive(&weak, |i| i.on_video_click(presses, x, y))
        });
        self.overlay.add_controller(click);

        // Every shortcut goes through the input map. Capture phase: the window sees the keys first,
        // and hands Tab, Space and Enter back to the button of the empty state.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, keycode, state| {
                let mut result = glib::Propagation::Proceed;
                alive(&weak, |i| result = i.on_key(key, keycode, state));
                result
            }
        });
        keys.connect_key_released({
            let weak = weak.clone();
            move |_, _, keycode, _| alive(&weak, |i| i.on_key_released(keycode))
        });
        self.window.add_controller(keys);
        self.window.connect_is_active_notify({
            let weak = weak.clone();
            move |_| alive(&weak, |i| i.forget_held_keys())
        });

        // The wheel is the volume; a touchpad's smooth scrolling adds up to steps.
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
        scroll.connect_scroll({
            let weak = weak.clone();
            move |controller, _, dy| {
                // Ctrl+wheel zooms a 360 video; the plain wheel stays the volume.
                if controller
                    .current_event_state()
                    .contains(gdk::ModifierType::CONTROL_MASK)
                {
                    let mut used = false;
                    alive(&weak, |i| {
                        if i.is_360() {
                            used = true;
                            // Scrolling up (negative) zooms in.
                            i.activity();
                            i.zoom_steps(-wheel_notches(controller, dy));
                        }
                    });
                    return if used {
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    };
                }
                let delta = if controller.unit() == gdk::ScrollUnit::Wheel {
                    dy
                } else {
                    dy / SMOOTH_PIXELS_PER_STEP
                };
                alive(&weak, |i| i.on_wheel(delta));
                glib::Propagation::Stop
            }
        });
        scroll.connect_scroll_end({
            let weak = weak.clone();
            move |_| alive(&weak, |i| i.on_wheel_end())
        });
        self.overlay.add_controller(scroll);

        // A touchpad pinch zooms a 360 video.
        let pinch = gtk::GestureZoom::new();
        pinch.connect_begin({
            let weak = weak.clone();
            move |_, _| alive(&weak, |i| i.s.borrow_mut().pinch_last = 1.0)
        });
        pinch.connect_scale_changed({
            let weak = weak.clone();
            move |_, scale| alive(&weak, |i| i.on_pinch(scale))
        });
        self.overlay.add_controller(pinch);

        // The button of the empty state, and files dropped on the window.
        self.empty.set_on_open({
            let weak = weak.clone();
            move || alive(&weak, |i| i.open_dialog())
        });
        self.empty.set_on_open_recent({
            let weak = weak.clone();
            move |entry| {
                alive(&weak, |i| {
                    let resume = recent::resume_position(&entry);
                    i.controller.open_recent(entry.path.clone(), resume);
                })
            }
        });
        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop.set_types(&[gdk::FileList::static_type(), gio::File::static_type()]);
        drop.connect_drop({
            let weak = weak.clone();
            move |_, value, _, _| {
                let (paths, count) = open::dropped_paths(value);
                let picked = open::files_to_open(&paths);
                let accepted = !picked.is_empty();
                alive(&weak, |i| {
                    if accepted {
                        i.controller.open_paths(picked);
                    } else if count > 0 {
                        // Something was dropped but it cannot be opened: a remote file, or only folders.
                        i.osd_error(|| strings::error_open().to_owned())
                    }
                });
                accepted
            }
        });
        self.overlay.add_controller(drop);
    }

    // ------------------------------------------------------------------ opening and the empty state

    /// The open dialog, modal to the window; the chosen file opens through the controller.
    fn open_dialog(self: &Rc<Self>) {
        if std::mem::replace(&mut self.s.borrow_mut().dialog_open, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        open::dialog().open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            alive(&weak, |i| {
                i.s.borrow_mut().dialog_open = false;
                match result.map(|file| file.path()) {
                    Ok(Some(path)) => i.controller.open(path),
                    // A file that is not on this computer's disk (sftp://, trash://): nothing to play.
                    Ok(None) => i.osd_error(|| strings::error_open().to_owned()),
                    // Cancelled.
                    Err(_) => {}
                }
            })
        });
    }

    /// Shows or hides the empty state (the window shows the lantern while nothing is open).
    fn set_empty(self: &Rc<Self>, shown: bool) {
        self.empty.set_shown(shown);
        self.layer.with(|m| m.empty = shown);
        if shown {
            self.window.set_title(Some(window::APP_TITLE));
            self.controller.refresh_recent();
            self.sync_recent_view();
        }
        // Before the first video frame the layer stays undrawn (it would delay that frame), unless
        // the empty state is what is waiting to be seen.
        if shown || self.s.borrow().ready || self.is_audio() {
            self.layer.queue_draw();
        }
    }

    /// The file could not be played: back to the empty state, as when the app starts.
    fn reset_to_empty(self: &Rc<Self>) {
        // The playlist lists the files of the media that is gone: it does not stay over the empty screen.
        if self
            .layer
            .read(|m| matches!(m.panel, Some(panel::Panel::Playlist(_))))
        {
            self.close_panel();
        }
        self.leave_audio();
        self.forget_projection();
        self.cancel_click();
        self.hide_tooltip();
        {
            let mut s = self.s.borrow_mut();
            s.wanted = false;
            s.controls_visible = false;
            s.anim.cancel(Target::Controls);
            s.media_path = None;
            s.folder = None;
            s.ab_loop = AbLoop::Off;
            s.loading = 0;
            s.shuffled = false;
            s.chapters.clear();
            s.chapter_titles.clear();
            s.scrub = None;
            s.seek_shown = None;
            s.thumb_wanted = None;
            if let Some(worker) = &s.thumbs {
                worker.cancel();
            }
        }
        self.layer.with(|m| {
            m.wanted = false;
            m.controls_t = 0.0;
        });
        self.apply_controls();
        self.sync_subtitle_inset();
        self.show_cursor();
        self.sync_bar();
        self.set_empty(true);
    }

    // ------------------------------------------------------------------ model -> layer

    fn bar_view(&self) -> BarView {
        let st = self.controller.state();
        let position = self.shown_position(&st);
        // While casting the bar shows the TV: its position, state and volume.
        let tv = self.cast_bar_overrides();
        let (cast_available, casting) = self.cast_bar_flags();
        let s = self.s.borrow();
        BarView {
            has_media: s.wanted,
            position,
            duration: tv.as_ref().and_then(|t| t.duration).unwrap_or(st.duration),
            buffered: if casting { 0.0 } else { st.buffered },
            paused: tv.as_ref().map_or(st.paused, |t| t.paused),
            volume: tv.as_ref().map_or(st.volume, |t| t.volume),
            muted: tv.as_ref().map_or(st.muted, |t| t.muted),
            has_previous: self.can_step_file(false),
            has_next: self.can_step_file(true),
            subtitles_on: st.subtitle_track.is_some(),
            cast_available,
            casting,
            fullscreen: self.window.is_fullscreen(),
            show_remaining: s.show_remaining,
            chapters: s.chapters.clone(),
            // The marks are the local file's: the bar shows the TV while casting.
            ab_loop: if casting { AbLoop::Off } else { s.ab_loop },
        }
    }

    /// The position the bar shows: the pointer while scrubbing, then the target until the player
    /// has caught up (or 1.2 s have passed).
    fn shown_position(&self, st: &PlaybackState) -> f64 {
        let tv = self.cast_bar_overrides().map(|t| t.position);
        let mut s = self.s.borrow_mut();
        if let Some(t) = s.scrub {
            return t;
        }
        if let Some(position) = tv {
            return position;
        }
        if let Some((t, at)) = s.seek_shown {
            if at.elapsed() < theme::SEEK_SETTLE && (st.position - t).abs() > 0.75 {
                return t;
            }
            s.seek_shown = None;
        }
        st.position
    }

    fn sync_bar(&self) {
        let view = self.bar_view();
        let status = self.cast_status_text();
        let changed = self.layer.with(|m| {
            let status_changed = m.status != status;
            if status_changed {
                m.status = status;
            }
            m.bar.apply_view(&view) || status_changed
        });
        if changed {
            self.redraw();
        }
    }

    /// Redraws the layer, only when something of it is on screen.
    fn redraw(&self) {
        let shown = self.layer.read(|m| {
            (m.wanted && m.controls_t > 0.0)
                || m.osd_alpha > 0.0
                || m.glyph_progress < 1.0
                || m.panel_t > 0.0
                || !m.status.is_empty()
                || m.working.is_some()
        });
        let empty = self.layer.read(|m| m.empty);
        if shown && (empty || self.s.borrow().ready || self.is_audio()) {
            self.layer.queue_draw();
        }
    }

    /// Header opacity and input follow the controls; without a file the header stays as it is.
    fn apply_controls(&self) {
        let (wanted, t) = self.layer.read(|m| (m.wanted, m.controls_t));
        let visible = self.s.borrow().controls_visible;
        self.header
            .set_opacity(if wanted { f64::from(t) } else { 1.0 });
        self.header.set_can_target(!wanted || visible);
        let header_visible = !self.window.is_fullscreen() && !crate::window::is_pip();
        self.layer.with(|m| m.header_visible = header_visible);
        self.sync_panel_geometry();
    }

    // ------------------------------------------------------------------ animation

    fn animate(self: &Rc<Self>, target: Target, to: f32, dur: Duration) {
        let from = self.layer.read(|m| match target {
            Target::Controls => m.controls_t,
            Target::Osd => m.osd_alpha,
            Target::Glyph => m.glyph_progress,
            Target::Panel => m.panel_t,
            Target::ViewReset => 0.0,
            Target::Hover(id) => m.bar.widget(id).map_or(0.0, |w| w.hover_t),
        });
        {
            let mut s = self.s.borrow_mut();
            s.anim.start(target, from, to, dur, Instant::now());
            if !s.anim.is_active() || s.ticking {
                return;
            }
            s.ticking = true;
        }
        let weak = Rc::downgrade(self);
        self.layer
            .add_tick_callback(move |_, _| match weak.upgrade() {
                Some(inner) => inner.tick(),
                None => glib::ControlFlow::Break,
            });
    }

    fn tick(&self) -> glib::ControlFlow {
        let (values, active) = {
            let mut s = self.s.borrow_mut();
            let values = s.anim.tick(Instant::now());
            let active = s.anim.is_active();
            if !active {
                s.ticking = false;
            }
            (values, active)
        };
        let mut controls = false;
        let mut panel = false;
        let mut reset = None;
        self.layer.with(|m| {
            for (target, v) in values {
                match target {
                    Target::ViewReset => reset = Some(v),
                    Target::Controls => {
                        m.controls_t = v;
                        controls = true;
                    }
                    Target::Osd => m.osd_alpha = v,
                    Target::Glyph => m.glyph_progress = v,
                    Target::Panel => {
                        m.panel_t = v;
                        panel = true;
                    }
                    Target::Hover(id) => {
                        if let Some(w) = m.bar.widget_mut(id) {
                            w.hover_t = v;
                        }
                    }
                }
            }
        });
        if let Some(t) = reset {
            self.apply_view_reset(t);
        }
        if controls {
            self.apply_controls();
            self.sync_subtitle_inset();
        }
        if panel {
            self.sync_panel_geometry();
            // Gone for good once it has slid out.
            if !self.s.borrow().panel_open {
                self.layer.with(|m| {
                    if m.panel_t <= 0.0 {
                        m.panel = None;
                    }
                });
            }
        }
        self.layer.queue_draw();
        if active {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    }

    // ------------------------------------------------------------------ controller updates

    fn on_update(self: &Rc<Self>, update: &Update) {
        match update {
            Update::Loaded(info) => {
                self.on_loaded(info);
                self.speech_loaded(info);
                self.translate_loaded(info);
                self.auto_loaded();
                self.auto_check();
                self.menus_file_changed();
            }
            Update::PreviewLoaded(info) => self.on_preview_loaded(info),
            // A late verdict about the file that is being replaced says nothing about the next one.
            Update::SlowPlayback if self.s.borrow().loading == 0 => {
                self.osd_warning(|| strings::text(Key::OsdInsta360Slow).to_owned())
            }
            Update::SlowPlayback => {}
            Update::LevelApplied => self.video.redraw(),
            Update::Projection(p) => self.on_projection(*p),
            Update::State => self.on_state(),
            Update::Ended(reason) => {
                // Repeating the folder: the last file is followed by the first.
                if *reason == lanterna_core::EndReason::Eof
                    && self.controller.repeat() == lanterna_core::Repeat::Folder
                    && self.s.borrow().wanted
                    && self.can_step_file(true)
                {
                    // The loop belongs to the file that ended; the next one is on its way.
                    self.clear_ab_loop();
                    self.begin_loading();
                    self.controller.next_in_folder_playing();
                    return;
                }
                self.show_cursor();
                self.show_controls();
            }
            Update::Opening => {
                self.speech_opening();
                // A TV playing the old file stops; the new one plays here.
                self.cast_leave_for_new_file();
                // mpv would keep a forced ratio for the next file; the menu starts from "Automatico"
                // again. Reset here, before the open is queued, so a later pick is never overtaken.
                if std::mem::take(&mut self.s.borrow_mut().aspect) != crate::menu::Aspect::Auto {
                    self.controller.set_aspect_override(None);
                }
                self.stop_recent_thumbs();
                // A loop belongs to the file that is going away.
                self.clear_ab_loop();
                self.begin_loading();
                self.set_empty(false)
            }
            // One request came to nothing; another may still be on its way.
            Update::NotOpened => self.end_loading_request(),
            Update::Failed(_) => {
                self.s.borrow_mut().loading = 0;
                self.osd_error(|| strings::error_engine().to_owned());
                window::leave_audio(&self.window, &self.header);
                self.set_empty(true);
            }
            // Never started: what was playing, if anything, keeps playing.
            Update::Error(message) if message.starts_with("cannot open") => {
                self.end_loading_request();
                self.osd_error(|| strings::error_open().to_owned());
                if !self.s.borrow().wanted {
                    // The window may have been made the audio one for a file that did not open.
                    window::leave_audio(&self.window, &self.header);
                    self.set_empty(true);
                }
            }
            // Started and failed: nothing plays any more.
            Update::Error(message) if message.starts_with("cannot play file") => {
                self.osd_error(|| strings::error_open().to_owned());
                self.reset_to_empty();
            }
            Update::Screenshot(true) => {
                self.osd(|| strings::screenshot_saved().to_owned(), theme::OSD_HOLD)
            }
            Update::Screenshot(false) => self.osd_error(|| strings::screenshot_failed().to_owned()),
            Update::SubtitlesLoaded(true) => {
                self.osd(|| strings::subtitles_loaded().to_owned(), theme::OSD_HOLD)
            }
            Update::SubtitlesLoaded(false) => {
                self.osd_error(|| strings::subtitles_failed().to_owned())
            }
            // A menu that is open keeps what it shows; the next one starts from the new list.
            Update::Tracks if !self.s.borrow().popover_open => self.refresh_menu(),
            Update::Tracks => {}
            Update::Delay { audio, ms } => self.delay_notice(*audio, *ms),
            Update::Repeat(mode) => {
                // Repeating the folder makes the previous and next buttons usable at its ends.
                self.sync_bar();
                self.repeat_notice(*mode)
            }
            Update::AudioDeviceMissing => {
                self.osd_warning(|| strings::output_device_missing().to_owned())
            }
            Update::Resumed(position) => {
                let position = *position;
                self.osd(move || strings::resume(position), theme::OSD_HOLD);
            }
            Update::Recent => self.sync_recent_view(),
            Update::Rotated { degrees, effective } => self.on_rotated(*degrees, *effective),
            Update::AbLoopRefused => self.ab_loop_refused(),
            Update::Playlist => self.sync_playlist(),
            Update::Ready | Update::Error(_) | Update::Settings => {}
        }
    }

    /// Shows the files to continue on the start screen, and asks for their thumbnails while it is
    /// on screen.
    pub(super) fn sync_recent_view(self: &Rc<Self>) {
        let entries = recent::continue_entries(&self.controller.recent_entries());
        self.layer.with(|m| m.recent_count = entries.len());
        self.empty.set_recent(entries);
        if self.empty.is_shown() {
            let missing = self.empty.missing_images();
            if !missing.is_empty() {
                let mut s = self.s.borrow_mut();
                let worker = s.recent_thumbs.get_or_insert_with(|| {
                    ThumbWorker::spawn(
                        startup::libmpv_path(),
                        lanterna_core::default_dirs().data_dir.join("thumbnails"),
                    )
                });
                worker.request_recent(missing);
            }
        }
        self.layer.queue_draw();
    }

    /// Nothing on the start screen needs the thumbnail maker once a file opens: it goes, with its
    /// second mpv.
    fn stop_recent_thumbs(&self) {
        let worker = self.s.borrow_mut().recent_thumbs.take();
        if let Some(worker) = worker {
            worker.cancel_recent();
        }
    }

    fn on_loaded(self: &Rc<Self>, info: &lanterna_core::MediaInfo) {
        self.cast_file_loaded(&info.path);
        self.video.new_file();
        self.stop_recent_thumbs();
        // mpv would keep a forced ratio for the next file, however it was opened (the folder
        // keys do not go through `Update::Opening`): the menu starts from "Auto" again.
        if std::mem::take(&mut self.s.borrow_mut().aspect) != crate::menu::Aspect::Auto {
            self.controller.set_aspect_override(None);
        }
        {
            // The new file starts with no loop (mpv drops the loop of the old one) and shows the
            // rotation it has, the file's own plus the one remembered for it.
            let mut s = self.s.borrow_mut();
            s.video_size = (info.video_width, info.video_height);
            s.rotation = info.video_rotation;
            s.ab_loop = AbLoop::Off;
            s.loading = 0;
            // A seek target of the previous file means nothing here.
            s.seek_shown = None;
        }
        self.sync_media_kind(info);
        self.refit_pip();
        self.on_media_projection(info.projection);
        // The new file starts with the player's own subtitle place: say where they belong again.
        self.forget_subtitle_inset();
        let folder = self.controller.player().and_then(|p| p.folder_position());
        let first = {
            let mut s = self.s.borrow_mut();
            let first = !s.wanted;
            s.wanted = true;
            s.folder = folder;
            s.chapters = info.chapters.iter().map(|c| c.start).collect();
            s.chapter_titles = info.chapters.iter().map(|c| c.title.clone()).collect();
            s.media_path = Some(std::path::PathBuf::from(&info.path));
            s.has_video = info.kind == lanterna_core::MediaKind::Video && info.video_width > 0;
            let (shown_w, shown_h) = util::rotated_size(s.video_size, s.rotation);
            if shown_w > 0 && shown_h > 0 {
                s.thumb_aspect = shown_w as f32 / shown_h as f32;
            }
            s.thumb_cache.clear();
            s.thumb_failed.clear();
            s.thumb_wanted = None;
            if let Some(worker) = &s.thumbs {
                worker.cancel();
            }
            s.last_paused = Some(self.controller.state().paused);
            s.last_eof = false;
            s.last_activity = Instant::now();
            first
        };
        self.sync_playlist();
        if first || !self.s.borrow().controls_visible {
            // The video appears now: no fade, and no flash of a header that was fully visible.
            {
                let mut s = self.s.borrow_mut();
                s.controls_visible = true;
                s.anim.cancel(Target::Controls);
            }
            self.layer.with(|m| {
                m.wanted = true;
                m.controls_t = 1.0;
            });
            self.apply_controls();
        }
        self.hide_tooltip();
        self.set_empty(false);
        self.sync_bar();
        self.sync_subtitle_inset();
        self.redraw();
        self.schedule_idle();
        self.request_cover(info);
        if let Some((key, file)) = insta360_notice(info) {
            self.osd_warning(move || match &file {
                Some(file) => strings::text_with(key, &[("file", file)]),
                None => strings::text(key).to_owned(),
            });
        }
    }

    /// The open Insta360 file now plays as its low-resolution LRV preview, from the same place.
    /// The session is the same file's (A-B loop, delays, rotation, view, seek-bar thumbnails of
    /// the original): only the projection, the chapters and the track list are taken from the
    /// preview, which is what mpv now plays.
    fn on_preview_loaded(self: &Rc<Self>, info: &lanterna_core::MediaInfo) {
        {
            let mut s = self.s.borrow_mut();
            s.projection = info.projection;
            s.chapters = info.chapters.iter().map(|c| c.start).collect();
            s.chapter_titles = info.chapters.iter().map(|c| c.title.clone()).collect();
        }
        self.watch_preview_size(info.path.clone());
        self.sync_orient();
        self.sync_render();
        if !self.s.borrow().popover_open {
            self.refresh_menu();
        }
        self.redraw();
        self.osd_warning(|| strings::text(Key::OsdInsta360Preview).to_owned());
    }

    /// The core reports the original's size for the preview, so the window keeps its shape; the
    /// 360 pass needs the size the preview decodes at, or it would draw every frame scaled up to
    /// the original's. mpv knows it a moment after the load: asked every 25 ms, for 1.5 s at most.
    fn watch_preview_size(self: &Rc<Self>, path: String) {
        let weak = Rc::downgrade(self);
        let mut polls = 0;
        glib::timeout_add_local(Duration::from_millis(25), move || {
            let Some(i) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            polls += 1;
            let still_preview = i
                .controller
                .media()
                .is_some_and(|m| m.insta360_preview && m.path == path);
            if !still_preview || polls > 60 {
                return glib::ControlFlow::Break;
            }
            let read = |name: &str| {
                i.controller
                    .player()
                    .and_then(|p| p.mpv_property(name).ok())
                    .and_then(|v| v.parse::<u32>().ok())
                    .filter(|&n| n > 0)
            };
            let (Some(w), Some(h)) = (read("video-params/w"), read("video-params/h")) else {
                return glib::ControlFlow::Continue;
            };
            log::debug!("the preview decodes at {w}x{h}");
            i.s.borrow_mut().video_size = (w, h);
            i.sync_render();
            i.redraw();
            glib::ControlFlow::Break
        });
    }

    fn on_state(self: &Rc<Self>) {
        let st = self.controller.state();
        let (wanted, paused_changed, eof_started) = {
            let mut s = self.s.borrow_mut();
            let old = s.last_paused.replace(st.paused);
            let eof_started = st.eof_reached && !s.last_eof;
            s.last_eof = st.eof_reached;
            (s.wanted, old.is_some_and(|o| o != st.paused), eof_started)
        };
        if wanted && paused_changed {
            if !st.eof_reached && !self.cast_active() {
                self.pop_glyph(!st.paused);
            }
            if st.paused {
                self.show_cursor();
                self.show_controls();
            } else {
                self.s.borrow_mut().last_activity = Instant::now();
            }
            self.schedule_idle();
        }
        if wanted && eof_started {
            self.show_cursor();
            self.show_controls();
        }
        self.speech_state();
        self.translate_state();
        self.sync_bar();
        self.sync_working();
    }

    // ------------------------------------------------------------------ OSD and glyph

    /// Shows a playback message. `render` builds the text in the active language and is kept, so a
    /// language switch while the message is visible renders it again (see `refresh_osd`).
    fn osd(self: &Rc<Self>, render: impl Fn() -> String + 'static, hold: Duration) {
        self.osd_as(Severity::Info, render, hold);
    }

    /// Shows a warning: something works, but degraded or only in part. It carries its icon and
    /// stays as long as problems do.
    fn osd_warning(self: &Rc<Self>, render: impl Fn() -> String + 'static) {
        self.osd_as(Severity::Warning, render, Severity::Warning.hold());
    }

    /// Shows an error: an action failed. It carries its icon and stays as long as problems do.
    fn osd_error(self: &Rc<Self>, render: impl Fn() -> String + 'static) {
        self.osd_as(Severity::Error, render, Severity::Error.hold());
    }

    /// Like [`Inner::osd`], with the severity that picks the icon beside the text.
    fn osd_as(
        self: &Rc<Self>,
        severity: Severity,
        render: impl Fn() -> String + 'static,
        hold: Duration,
    ) {
        self.layer.with(|m| {
            m.osd_text = render();
            m.osd_severity = severity;
        });
        self.s.borrow_mut().osd_render = Some(Rc::new(render));
        self.animate(Target::Osd, 1.0, theme::OSD_FADE_IN);
        self.layer.queue_draw();
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(theme::OSD_FADE_IN + hold, move || {
            alive(&weak, |i| {
                i.s.borrow_mut().osd_timer = None;
                i.animate(Target::Osd, 0.0, theme::OSD_FADE_OUT);
            })
        });
        if let Some(old) = self.s.borrow_mut().osd_timer.replace(id) {
            old.remove();
        }
    }

    /// Renders the visible message again after the interface language changed.
    pub(super) fn refresh_osd(self: &Rc<Self>) {
        let render = self.s.borrow().osd_render.clone();
        if let Some(render) = render {
            self.layer.with(|m| m.osd_text = render());
        }
        // The status line speaks the language too.
        self.sync_bar();
    }

    fn pop_glyph(self: &Rc<Self>, playing: bool) {
        // The audio window has no picture to flash it over.
        if self.is_audio() {
            return;
        }
        self.layer.with(|m| {
            m.glyph_playing = playing;
            m.glyph_progress = 0.0;
        });
        self.s.borrow_mut().anim.cancel(Target::Glyph);
        self.animate(Target::Glyph, 1.0, theme::GLYPH_ANIM);
        self.layer.queue_draw();
    }

    // ------------------------------------------------------------------ visibility

    fn show_controls(self: &Rc<Self>) {
        let (wanted, visible) = {
            let s = self.s.borrow();
            (s.wanted, s.controls_visible)
        };
        if !wanted {
            return;
        }
        if !visible {
            self.s.borrow_mut().controls_visible = true;
            self.apply_controls();
            self.animate(Target::Controls, 1.0, theme::FADE_IN);
        }
        self.schedule_idle();
    }

    fn hide_controls(self: &Rc<Self>) {
        if !self.s.borrow().controls_visible {
            return;
        }
        self.s.borrow_mut().controls_visible = false;
        // Space and Enter must not reach a control that can no longer be seen.
        self.focus_clear();
        self.set_hot(None);
        self.apply_controls();
        self.animate(Target::Controls, 0.0, theme::FADE_OUT);
    }

    fn show_cursor(&self) {
        let hidden = std::mem::replace(&mut self.s.borrow_mut().cursor_hidden, false);
        if hidden {
            self.overlay.set_cursor(None::<&gdk::Cursor>);
        }
    }

    fn hide_cursor(&self) {
        let hide = {
            let mut s = self.s.borrow_mut();
            let hide = s.mouse.is_some() && !s.cursor_hidden;
            if hide {
                s.cursor_hidden = true;
            }
            hide
        };
        if hide {
            self.overlay.set_cursor_from_name(Some("none"));
        }
    }

    /// Any user activity: the cursor and the controls come back and the idle countdown restarts.
    fn activity(self: &Rc<Self>) {
        self.s.borrow_mut().last_activity = Instant::now();
        self.show_cursor();
        self.show_controls();
        self.schedule_idle();
    }

    fn can_auto_hide(&self) -> bool {
        let st = self.controller.state();
        let s = self.s.borrow();
        // The audio window keeps its controls and the cursor: they are the player.
        s.controls_visible
            && s.wanted
            && !s.audio
            && !st.paused
            && !st.eof_reached
            && !s.popover_open
            && !s.panel_open
    }

    /// The bar in layer coordinates, within the room the side panel leaves.
    fn bar_rect(&self) -> layout::Rect {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        self.layer.read(|m| m.bar_rect(w, h))
    }

    fn pointer_on_controls(&self) -> bool {
        let Some((x, y)) = self.s.borrow().mouse else {
            return false;
        };
        let bar = self.bar_rect();
        bar.contains(x, y) || (self.header.is_visible() && y < self.header.height() as f32)
    }

    fn schedule_idle(self: &Rc<Self>) {
        let wait = if self.can_auto_hide() {
            let idle = self.s.borrow().last_activity.elapsed();
            Some(
                theme::HIDE_AFTER
                    .saturating_sub(idle)
                    .max(Duration::from_millis(30)),
            )
        } else {
            None
        };
        let old = self.s.borrow_mut().idle_timer.take();
        if let Some(old) = old {
            old.remove();
        }
        if let Some(wait) = wait {
            self.arm_idle(wait);
        }
    }

    fn arm_idle(self: &Rc<Self>, wait: Duration) {
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(wait, move || alive(&weak, |i| i.on_idle()));
        self.s.borrow_mut().idle_timer = Some(id);
    }

    fn on_idle(self: &Rc<Self>) {
        self.s.borrow_mut().idle_timer = None;
        if !self.can_auto_hide() {
            return;
        }
        let (busy, idle) = {
            let s = self.s.borrow();
            (
                s.drag != Drag::None || s.pressed.is_some(),
                s.last_activity.elapsed(),
            )
        };
        let busy = busy || self.pointer_on_controls();
        if busy || idle < theme::HIDE_AFTER {
            // A pointer resting on the controls keeps them; check again later.
            let wait = if busy {
                Duration::from_millis(500)
            } else {
                theme::HIDE_AFTER
                    .saturating_sub(idle)
                    .max(Duration::from_millis(30))
            };
            self.arm_idle(wait);
            return;
        }
        self.hide_controls();
        self.hide_cursor();
    }

    // ------------------------------------------------------------------ pointer

    /// Window coordinates to bar coordinates.
    fn to_bar(&self, x: f32, y: f32) -> (f32, f32) {
        let bar = self.bar_rect();
        (x - bar.x, y - bar.y)
    }

    fn hit(&self, x: f32, y: f32) -> Option<WidgetId> {
        if !self.s.borrow().controls_visible {
            return None;
        }
        let (bx, by) = self.to_bar(x, y);
        self.layer.read(|m| m.bar.hit(bx, by))
    }

    fn set_hot(self: &Rc<Self>, hot: Option<WidgetId>) {
        let old = std::mem::replace(&mut self.s.borrow_mut().hot, hot);
        if old == hot {
            return;
        }
        if let Some(id) = old {
            self.animate(Target::Hover(id), 0.0, theme::HOVER_ANIM);
        }
        if let Some(id) = hot {
            self.animate(Target::Hover(id), 1.0, theme::HOVER_ANIM);
        }
        self.update_tooltip();
    }

    fn on_motion(self: &Rc<Self>, x: f32, y: f32) {
        let moved = {
            let mut s = self.s.borrow_mut();
            let moved = s.mouse != Some((x, y));
            s.mouse = Some((x, y));
            moved
        };
        if !moved {
            return;
        }
        self.activity();
        // Over the open panel nothing of the bar is hot.
        let on_panel = self.panel_hover(x, y);
        let hot = if on_panel { None } else { self.hit(x, y) };
        self.set_hot(hot);
        self.set_orient_hot(!on_panel && self.orient_hit(x, y));
        self.update_tooltip();
    }

    fn on_leave(self: &Rc<Self>) {
        self.s.borrow_mut().mouse = None;
        self.set_orient_hot(false);
        self.panel_hover_clear();
        if self.s.borrow().pressed.is_none() {
            self.set_hot(None);
        }
        self.update_tooltip();
        self.schedule_idle();
    }

    fn on_press(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) {
        if self.panel_press(gesture, x, y) {
            self.activity();
            return;
        }
        // Judged as the bar was before this press brought it back: a press on a bar that is hidden
        // or still fading in acts on the video, not on an invisible control.
        let (bx, by) = self.to_bar(x, y);
        let (id, in_bar) = {
            let s = self.s.borrow();
            let solid = s.wanted && s.controls_visible && self.layer.read(|m| m.controls_t >= 0.5);
            let bar = self.bar_rect();
            (
                if solid {
                    self.layer.read(|m| m.bar.hit(bx, by))
                } else {
                    None
                },
                solid && bar.contains(x, y),
            )
        };
        self.activity();
        self.focus_clear();
        let on_header = self.on_header(f64::from(x), f64::from(y));
        {
            let mut s = self.s.borrow_mut();
            s.window_dragged = false;
            // From the video itself, never from a control or the header (which moves the window on its
            // own) and never in full screen.
            // A 360 video looks around instead, in full screen too.
            let can_drag = !self.window.is_fullscreen() || s.projection.is_360();
            let from_video = s.wanted && id.is_none() && !in_bar && !on_header && can_drag;
            s.window_drag_from = from_video.then_some((x, y));
        }
        if id.is_none() && !in_bar && !on_header && self.orient_hit(x, y) {
            // The orientation sphere: a click there resets the view; it never starts a drag.
            {
                let mut s = self.s.borrow_mut();
                s.window_drag_from = None;
                s.orient_pressed = true;
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            self.cancel_click();
            return;
        }
        let Some(id) = id else {
            if in_bar {
                // Padding or a disabled control: the press stays on the bar (no pause, no full screen).
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.cancel_click();
            }
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        self.cancel_click();
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(id) {
                w.pressed = true;
            }
        });
        {
            let mut s = self.s.borrow_mut();
            s.pressed = Some(id);
            s.drag = match id {
                WidgetId::Seek => Drag::Seek,
                WidgetId::Volume => Drag::Volume,
                _ => Drag::None,
            };
        }
        self.drag_to(x);
        self.update_tooltip();
        self.layer.queue_draw();
    }

    fn on_drag(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) {
        self.s.borrow_mut().mouse = Some((x, y));
        self.activity();
        if self.s.borrow().look.is_some() {
            self.look_move(x, y);
            return;
        }
        self.maybe_move_window(gesture, x, y);
        let (pressed, drag) = {
            let s = self.s.borrow();
            (s.pressed, s.drag)
        };
        if drag != Drag::None {
            self.drag_to(x);
            self.update_tooltip();
        } else if let Some(id) = pressed {
            // A button shows as pressed only while the pointer is still over it.
            let over = self.hit(x, y) == Some(id);
            self.layer.with(|m| {
                if let Some(w) = m.bar.widget_mut(id) {
                    w.pressed = over;
                }
            });
            self.layer.queue_draw();
        }
    }

    /// The gesture was cancelled: forget the press, the drag and the scrub position.
    fn reset_press(self: &Rc<Self>) {
        self.panel_cancel();
        self.end_look(false);
        {
            let mut s = self.s.borrow_mut();
            s.window_drag_from = None;
            s.orient_pressed = false;
        }
        let casting = self.cast_active();
        let pressed = {
            let mut s = self.s.borrow_mut();
            // A cancelled seek drag leaves the player at a keyframe: finish it at the last position.
            if s.drag == Drag::Seek
                && !casting
                && let Some(t) = s.scrub
            {
                s.seek_shown = Some((t, Instant::now()));
                self.controller.seek_exact(t);
            }
            s.drag = Drag::None;
            s.scrub = None;
            s.scrub_throttle.reset();
            if let Some(timer) = s.scrub_timer.take() {
                timer.remove();
            }
            s.pressed.take()
        };
        if let Some(id) = pressed {
            self.layer.with(|m| {
                if let Some(w) = m.bar.widget_mut(id) {
                    w.pressed = false;
                }
            });
        }
        self.sync_bar();
        self.schedule_idle();
        self.layer.queue_draw();
    }

    fn on_release(self: &Rc<Self>, x: f32, y: f32) {
        self.s.borrow_mut().window_drag_from = None;
        if self.panel_release(x, y) {
            self.activity();
            return;
        }
        if std::mem::take(&mut self.s.borrow_mut().orient_pressed) {
            if self.orient_hit(x, y) {
                self.reset_view();
            }
            self.activity();
            return;
        }
        if self.end_look(true) {
            self.activity();
            return;
        }
        let (pressed, drag) = {
            let s = self.s.borrow();
            (s.pressed, s.drag)
        };
        let Some(id) = pressed else { return };
        if drag != Drag::None {
            self.drag_to(x);
        }
        let activate = drag == Drag::None && self.hit(x, y) == Some(id);
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(id) {
                w.pressed = false;
            }
        });
        let casting = self.cast_active();
        let cast_seek = {
            let mut s = self.s.borrow_mut();
            s.pressed = None;
            s.drag = Drag::None;
            let scrub = s.scrub.take();
            if let Some(t) = scrub.filter(|_| !casting) {
                s.seek_shown = Some((t, Instant::now()));
                // The drag only asked for keyframes: the final position is the exact one.
                if drag == Drag::Seek {
                    self.controller.seek_exact(t);
                }
            }
            s.scrub_throttle.reset();
            if let Some(timer) = s.scrub_timer.take() {
                timer.remove();
            }
            scrub.filter(|_| casting && drag == Drag::Seek)
        };
        if let Some(t) = cast_seek {
            self.cast_seek_to(t);
        }
        if drag == Drag::Seek {
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(
                theme::SEEK_SETTLE + Duration::from_millis(50),
                move || alive(&weak, |i| i.sync_bar()),
            );
        }
        self.activity();
        if activate {
            self.activate(id);
        }
        self.sync_bar();
        let hot = self.hit(x, y);
        self.set_hot(hot);
        self.layer.queue_draw();
    }

    /// Moves the dragged slider to the pointer.
    fn drag_to(self: &Rc<Self>, x: f32) {
        let drag = self.s.borrow().drag;
        let id = match drag {
            Drag::Seek => WidgetId::Seek,
            Drag::Volume => WidgetId::Volume,
            Drag::None => return,
        };
        let (bx, _) = self.to_bar(x, 0.0);
        let Some(rect) = self.layer.read(|m| m.bar.widget(id).map(|w| w.rect)) else {
            return;
        };
        let frac = f64::from(layout::fraction_at(rect, bx));
        match drag {
            Drag::Seek => {
                let duration = self.view_duration();
                if duration <= 0.0 {
                    return;
                }
                let t = frac * duration;
                self.s.borrow_mut().scrub = Some(t);
                // The TV jumps once, when the knob is released.
                if !self.cast_active() {
                    self.scrub_seek(t);
                }
            }
            Drag::Volume if self.cast_active() => self.cast_set_volume((frac * 100.0).round()),
            Drag::Volume => {
                let v = (frac * 100.0).round();
                // Like Windows, dragging the slider does not unmute: only the keys and the wheel do.
                self.controller.set_volume(v);
                self.osd(move || strings::volume(v), theme::OSD_HOLD);
            }
            Drag::None => {}
        }
        self.sync_bar();
    }

    /// A keyframe seek while dragging, at most one per `SCRUB_INTERVAL`; the newest target that
    /// was held back goes out when the interval ends.
    fn scrub_seek(self: &Rc<Self>, t: f64) {
        let now = Instant::now();
        let (allowed, wait, pending) = {
            let mut s = self.s.borrow_mut();
            let allowed = s.scrub_throttle.allow(now);
            (
                allowed,
                s.scrub_throttle.remaining(now),
                s.scrub_timer.is_some(),
            )
        };
        if allowed {
            self.controller.seek_scrub(t);
        } else if !pending {
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local_once(wait, move || {
                alive(&weak, |i| {
                    let target = {
                        let mut s = i.s.borrow_mut();
                        s.scrub_timer = None;
                        if s.drag == Drag::Seek { s.scrub } else { None }
                    };
                    if let Some(t) = target {
                        i.s.borrow_mut().scrub_throttle.allow(Instant::now());
                        i.controller.seek_scrub(t);
                    }
                })
            });
            self.s.borrow_mut().scrub_timer = Some(id);
        }
    }

    // ------------------------------------------------------------------ seek tooltip

    /// Shows, moves or hides the tooltip of the seek bar: time and chapter under the pointer, and
    /// the preview of that moment once the second mpv has made it.
    fn update_tooltip(self: &Rc<Self>) {
        let (over, mouse_x) = {
            let s = self.s.borrow();
            let over = s.controls_visible
                && s.mouse.is_some()
                && (s.drag == Drag::Seek
                    || (s.drag == Drag::None
                        && s.pressed.is_none()
                        && s.hot == Some(WidgetId::Seek)));
            (over, s.mouse.map_or(0.0, |m| m.0))
        };
        let duration = self.controller.state().duration;
        let seek = self.layer.read(|m| {
            m.bar
                .widget(WidgetId::Seek)
                .filter(|w| w.enabled)
                .map(|w| w.rect)
        });
        let Some(seek) = seek.filter(|_| over && duration > 0.0) else {
            self.hide_tooltip();
            return;
        };
        let (bx, _) = self.to_bar(mouse_x, 0.0);
        let secs = f64::from(layout::fraction_at(seek, bx)) * duration;
        let bucket = bucket_of(secs);
        let (text, with_thumb, aspect, cached) = {
            let mut s = self.s.borrow_mut();
            let mut text = util::fmt_time(secs);
            if let Some((i, _)) = s
                .chapters
                .iter()
                .enumerate()
                .rev()
                .find(|(_, start)| **start <= secs + 0.001)
                && let Some(title) = s.chapter_titles.get(i)
                && !title.is_empty()
            {
                text = format!("{text}  \u{b7}  {}", strings::chapter(i, title));
            }
            let with_thumb = s.has_video
                && s.media_path.is_some()
                && !s.thumb_failed.contains(&bucket)
                && !s.thumbs.as_ref().is_some_and(ThumbWorker::unavailable);
            let cached = if with_thumb {
                s.thumb_cache.get(bucket)
            } else {
                None
            };
            s.tooltip_visible = true;
            (text, with_thumb, s.thumb_aspect, cached)
        };
        let has_cached = cached.is_some();
        self.layer.with(|m| {
            // Until the new picture arrives the old one stays, as on Windows.
            let thumb = cached
                .or_else(|| m.tooltip.as_ref().and_then(|t| t.thumb.clone()))
                .filter(|_| with_thumb);
            m.tooltip = Some(Tooltip {
                text,
                anchor_x: mouse_x,
                with_thumb,
                thumb,
                aspect,
            });
        });
        if with_thumb && !has_cached {
            self.want_thumb(bucket);
        } else if with_thumb {
            self.drop_thumb_request();
        }
        self.layer.queue_draw();
    }

    fn hide_tooltip(self: &Rc<Self>) {
        let was = {
            let mut s = self.s.borrow_mut();
            s.thumb_wanted = None;
            if let Some(timer) = s.thumb_timer.take() {
                timer.remove();
            }
            std::mem::replace(&mut s.tooltip_visible, false)
        };
        if !was {
            return;
        }
        if let Some(worker) = &self.s.borrow().thumbs {
            worker.cancel();
        }
        self.layer.with(|m| m.tooltip = None);
        self.layer.queue_draw();
    }

    /// Asks for the preview of `bucket` once the pointer has rested for `THUMB_DEBOUNCE`.
    fn want_thumb(self: &Rc<Self>, bucket: u64) {
        if self.s.borrow().thumb_wanted == Some(bucket) {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            s.thumb_wanted = Some(bucket);
            if let Some(timer) = s.thumb_timer.take() {
                timer.remove();
            }
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(theme::THUMB_DEBOUNCE, move || {
            alive(&weak, |i| i.request_thumb(bucket))
        });
        self.s.borrow_mut().thumb_timer = Some(id);
    }

    /// The preview needed is in the cache: nothing to wait for.
    fn drop_thumb_request(&self) {
        let mut s = self.s.borrow_mut();
        s.thumb_wanted = None;
        if let Some(timer) = s.thumb_timer.take() {
            timer.remove();
        }
    }

    fn request_thumb(self: &Rc<Self>, bucket: u64) {
        let mut s = self.s.borrow_mut();
        s.thumb_timer = None;
        let Some(path) = s.media_path.clone() else {
            return;
        };
        let worker = s.thumbs.get_or_insert_with(|| {
            ThumbWorker::spawn(
                startup::libmpv_path(),
                lanterna_core::default_dirs().data_dir.join("thumbnails"),
            )
        });
        worker.request(ThumbRequest {
            path,
            bucket,
            cover: false,
        });
    }

    /// A preview arrived from the worker.
    fn on_thumb(self: &Rc<Self>, result: ThumbResult) {
        let image = match result {
            ThumbResult::Ready(image) => image,
            ThumbResult::Cover { path, image } => {
                self.on_cover(path, image);
                return;
            }
            ThumbResult::Recent {
                path,
                position,
                image,
            } => {
                self.empty
                    .set_recent_images(vec![(path, position, image.texture())]);
                return;
            }
            ThumbResult::Failed { path, bucket } => {
                let retry_view = {
                    let mut s = self.s.borrow_mut();
                    if s.media_path.as_deref() != Some(path.as_path()) {
                        return;
                    }
                    if s.thumb_failed.len() > 256 {
                        s.thumb_failed.clear();
                    }
                    s.thumb_failed.insert(bucket);
                    if s.thumb_wanted == Some(bucket) {
                        s.thumb_wanted = None;
                    }
                    s.tooltip_visible
                };
                if retry_view {
                    self.update_tooltip();
                }
                return;
            }
        };
        let current = {
            let s = self.s.borrow();
            s.media_path.as_deref() == Some(image.path.as_path())
        };
        if !current {
            return;
        }
        let texture = image.texture();
        let aspect = image.width as f32 / image.height.max(1) as f32;
        let wanted = {
            let mut s = self.s.borrow_mut();
            s.thumb_cache.insert(image.bucket, texture.clone());
            s.thumb_aspect = aspect;
            s.thumb_wanted == Some(image.bucket)
        };
        if wanted {
            self.s.borrow_mut().thumb_wanted = None;
            self.layer.with(|m| {
                if let Some(t) = m.tooltip.as_mut() {
                    t.thumb = Some(texture);
                    t.aspect = aspect;
                }
            });
            self.layer.queue_draw();
        }
    }

    fn activate(self: &Rc<Self>, id: WidgetId) {
        match id {
            WidgetId::PlayPause => self.toggle_pause_or_cast(),
            // While casting, the new file ends the cast when it loads (`cast_file_loaded`); at the
            // edge of the folder nothing opens and the cast goes on.
            WidgetId::Previous => self.controller.previous_in_folder(),
            WidgetId::Next => self.controller.next_in_folder(),
            WidgetId::Cast => self.cast_button_pressed(),
            WidgetId::Mute if self.cast_command(Command::ToggleMute) => {}
            WidgetId::Mute => {
                self.controller.toggle_mute();
                let muted = self.controller.state().muted;
                self.osd(
                    move || {
                        if muted {
                            strings::muted().to_owned()
                        } else {
                            strings::unmuted().to_owned()
                        }
                    },
                    theme::OSD_HOLD,
                );
            }
            WidgetId::Subtitles => self.toggle_subtitles(),
            WidgetId::Fullscreen => {
                if self.window.is_fullscreen() {
                    self.window.unfullscreen();
                } else {
                    self.window.fullscreen();
                }
            }
            WidgetId::Total => {
                {
                    let mut s = self.s.borrow_mut();
                    s.show_remaining = !s.show_remaining;
                }
                self.sync_bar();
            }
            WidgetId::Restore => self.leave_pip(),
            WidgetId::Close => self.window.close(),
            WidgetId::Elapsed | WidgetId::Seek | WidgetId::Volume => {}
        }
    }

    /// A screen reader set the value of a slider (seconds for the seek bar, percent for the
    /// volume): the same as dragging it there, except that a volume above zero unmutes, as the
    /// keys do. Returns whether the value was taken.
    fn a11y_value(self: &Rc<Self>, id: WidgetId, value: f64) -> bool {
        if !self.s.borrow().wanted || !value.is_finite() {
            return false;
        }
        match id {
            WidgetId::Seek => {
                let duration = self.view_duration();
                if duration <= 0.0 {
                    return false;
                }
                let t = value.clamp(0.0, duration);
                if self.cast_active() {
                    self.cast_seek_to(t);
                } else {
                    self.controller.seek_absolute(t);
                    self.s.borrow_mut().seek_shown = Some((t, Instant::now()));
                }
            }
            WidgetId::Volume if self.cast_active() => self.cast_set_volume(value.clamp(0.0, 100.0)),
            WidgetId::Volume => {
                let v = value.clamp(0.0, 100.0).round();
                self.controller.set_volume(v);
                // Like the keys and the wheel: a volume above zero unmutes.
                if v > 0.0 && self.controller.state().muted {
                    self.controller.set_muted(false);
                }
                self.osd(move || strings::volume(v), theme::OSD_HOLD);
            }
            _ => return false,
        }
        self.sync_bar();
        true
    }

    /// Subtitles off when on; otherwise the last track used, or the first one.
    fn toggle_subtitles(self: &Rc<Self>) {
        let tracks: Vec<_> = self
            .controller
            .tracks()
            .into_iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .collect();
        if tracks.is_empty() {
            self.osd(|| strings::no_subtitles().to_owned(), theme::OSD_HOLD);
            return;
        }
        self.auto_user_chose_subtitle();
        if let Some(current) = self.controller.state().subtitle_track {
            self.s.borrow_mut().last_subtitle = Some(current);
            self.controller.select_subtitle(None);
            self.cast_tracks_changed();
            self.osd(|| strings::subtitles_off().to_owned(), theme::OSD_HOLD);
            return;
        }
        let last = self.s.borrow().last_subtitle;
        let track = last
            .and_then(|id| tracks.iter().find(|t| t.id == id))
            .unwrap_or(&tracks[0]);
        self.controller.select_subtitle(Some(track.id));
        self.cast_tracks_changed();
        self.osd(track_osd(strings::subtitle_track, track), theme::OSD_HOLD);
    }

    // ------------------------------------------------------------------ the video

    /// The point (overlay coordinates) is on the header bar.
    fn on_header(&self, x: f64, y: f64) -> bool {
        self.overlay
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .is_some_and(|w| {
                w == *self.header.upcast_ref::<gtk::Widget>() || w.is_ancestor(&self.header)
            })
    }

    /// A press on the video that moved past the drag threshold hands the window to the compositor
    /// to move; the press is then not a click.
    fn maybe_move_window(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) {
        let Some((fx, fy)) = self.s.borrow().window_drag_from else {
            return;
        };
        let threshold = gtk::Settings::default()
            .map_or(8, |s| s.gtk_dnd_drag_threshold())
            .max(1) as f32;
        if (x - fx).hypot(y - fy) < threshold {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            s.window_drag_from = None;
            s.window_dragged = true;
        }
        self.cancel_click();
        if self.drag_looks_around() {
            // 360 video: the drag turns the view, starting from the point of the press.
            self.begin_look((fx, fy));
            self.look_move(x, y);
            return;
        }
        if self.window.is_fullscreen() {
            return;
        }
        let Some(toplevel) = self
            .window
            .surface()
            .and_then(|s| s.downcast::<gdk::Toplevel>().ok())
        else {
            return;
        };
        let Some(device) = gesture.device() else {
            return;
        };
        let time = gesture
            .last_event(gesture.current_sequence().as_ref())
            .map_or(gdk::CURRENT_TIME, |e| e.time());
        let at = gtk::graphene::Point::new(fx, fy);
        let at = self.overlay.compute_point(&self.window, &at).unwrap_or(at);
        let (sx, sy) = (f64::from(at.x()), f64::from(at.y()));
        toplevel.begin_move(&device, gdk::BUTTON_PRIMARY as i32, sx, sy, time);
    }

    fn cancel_click(&self) {
        if let Some(id) = self.s.borrow_mut().click_timer.take() {
            id.remove();
        }
    }

    /// First click of a possible double click on the video: pause once the double-click time passed.
    fn on_video_click(self: &Rc<Self>, presses: i32, x: f64, y: f64) {
        // In the audio window a click on the cover or the texts is not a pause, as on Windows.
        if presses != 1
            || !self.s.borrow().wanted
            || self.s.borrow().audio
            || self.s.borrow().window_dragged
        {
            return;
        }
        if self.on_header(x, y) {
            return;
        }
        self.cancel_click();
        let delay =
            gtk::Settings::default().map_or(400, |s| s.gtk_double_click_time().max(0) as u64);
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(delay + 30), move || {
            alive(&weak, |i| {
                i.s.borrow_mut().click_timer = None;
                i.toggle_pause_or_cast();
            })
        });
        self.s.borrow_mut().click_timer = Some(id);
    }
}

/// Renders a message about a track (`make` wraps the label) and keeps what it needs to render it
/// again in another language.
fn track_osd(
    make: fn(&str) -> String,
    track: &lanterna_core::Track,
) -> impl Fn() -> String + 'static {
    let (title, lang, id) = (track.title.clone(), track.lang.clone(), track.id);
    move || make(&strings::track_label(title.as_deref(), lang.as_deref(), id))
}

/// What to tell about an Insta360 file that just loaded: it plays as its low-resolution preview,
/// or the other file of its pair is missing or cannot be used (named in the text).
fn insta360_notice(info: &lanterna_core::MediaInfo) -> Option<(Key, Option<String>)> {
    if info.insta360_preview {
        return Some((Key::OsdInsta360Preview, None));
    }
    if !info.insta360_missing_twin {
        return info
            .insta360_missing_lens
            .then_some((Key::OsdInsta360MissingLens, None));
    }
    let twin = lanterna_core::insta360::twin_of(std::path::Path::new(&info.path))?;
    let name = twin.file_name()?.to_string_lossy().into_owned();
    Some((Key::OsdInsta360MissingTwin, Some(name)))
}

#[cfg(test)]
mod insta360_tests {
    use super::*;

    fn info(path: &str, preview: bool, missing_twin: bool) -> lanterna_core::MediaInfo {
        lanterna_core::MediaInfo {
            path: path.into(),
            duration: 3.0,
            title: None,
            kind: lanterna_core::MediaKind::Video,
            artist: None,
            album: None,
            video_width: 1920,
            video_height: 960,
            video_rotation: 0,
            tracks: Vec::new(),
            chapters: Vec::new(),
            resume_position: None,
            projection: Projection::flat(),
            insta360_missing_twin: missing_twin,
            insta360_missing_lens: false,
            insta360_preview: preview,
            loaded_at: Instant::now(),
        }
    }

    #[test]
    fn the_notice_names_the_missing_file_of_a_pair_or_tells_of_the_preview() {
        let pair = "/clips/VID_20250901_103740_00_015.insv";
        assert_eq!(insta360_notice(&info(pair, false, false)), None);
        assert_eq!(
            insta360_notice(&info(pair, false, true)),
            Some((
                Key::OsdInsta360MissingTwin,
                Some("VID_20250901_103740_10_015.insv".into())
            ))
        );
        assert_eq!(
            insta360_notice(&info(pair, true, true)),
            Some((Key::OsdInsta360Preview, None))
        );
        // No pair name to give: nothing is said.
        assert_eq!(
            insta360_notice(&info("/clips/holiday.insv", false, true)),
            None
        );
        // One file whose second lens cannot be used; the missing file of a pair is told first.
        let mut lens = info("/clips/VID_20250901_103740_00_016.insv", false, false);
        lens.insta360_missing_lens = true;
        assert_eq!(
            insta360_notice(&lens),
            Some((Key::OsdInsta360MissingLens, None))
        );
        lens.insta360_missing_twin = true;
        assert_eq!(
            insta360_notice(&lens),
            Some((
                Key::OsdInsta360MissingTwin,
                Some("VID_20250901_103740_10_016.insv".into())
            ))
        );
    }
}

#[cfg(test)]
mod render_png_tests {
    /// Draws the start screen, the settings panel, the shortcuts panel, the playlist panel, the
    /// bar with an A-B repeat and the Insta360 and DJI samples as 360 views into PNG files, to look at
    /// them: needs a display, so it only runs on request
    /// (`cargo test -- --ignored render_png`, in the GNOME session). GTK can be initialised on one
    /// thread only, so all the renders run in this one test. The files go to `LANTERNA_PANEL_PNG`
    /// (a folder, default `/tmp`).
    #[test]
    #[ignore = "needs a display; writes PNG files"]
    fn render_png() {
        gtk::init().expect("a display");
        let dir = std::env::var("LANTERNA_PANEL_PNG").unwrap_or_else(|_| "/tmp".into());
        super::shortcuts::tests::render_png(&dir);
        super::empty::tests::render_png(&dir);
        super::layer::tests::render_png(&dir);
        crate::video::render_sphere_png(&dir);
    }
}
