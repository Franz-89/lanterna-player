//! The central state of the player window: what the controls know (`State`), the controls themselves (`Inner`) and how they attach to the window.

use crate::app::controller::Controller;
use crate::controls::layer::Layer;
use crate::controls::layout;
use crate::controls::layout::WidgetId;
use crate::controls::model::AbLoop;
use crate::controls::scrub::Throttle;
use crate::controls::thumb::{ThumbCache, ThumbWorker};
use crate::draw::anim::Animator;
use crate::empty_state::widget::Empty;
use crate::panels::about::licences::Licences;
use crate::theme;
use adw::prelude::*;
use gtk::{gdk, glib};
use lanterna_core::media::profile::WindowLayout;
use lanterna_core::{MediaProfile, Projection, ProjectionOverride, ViewState};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Instant;

thread_local! {
    /// The first video frame has been drawn.
    pub(crate) static FIRST_FRAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Runs when it is: the controls wait for it before drawing anything, so they never delay it.
    pub(crate) static ON_FIRST_FRAME: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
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
pub(crate) enum Drag {
    None,
    Seek,
    Volume,
}

pub(crate) struct State {
    pub(crate) anim: Animator,
    pub(crate) ticking: bool,
    /// A file is loaded, so the controls exist.
    pub(crate) wanted: bool,
    pub(crate) controls_visible: bool,
    pub(crate) last_activity: Instant,
    /// Pointer position in window coordinates while it is inside the window.
    pub(crate) mouse: Option<(f32, f32)>,
    pub(crate) cursor_hidden: bool,
    pub(crate) hot: Option<WidgetId>,
    pub(crate) pressed: Option<WidgetId>,
    pub(crate) drag: Drag,
    /// Position under the pointer while the seek bar is dragged.
    pub(crate) scrub: Option<f64>,
    /// Position the seek bar keeps showing after a release until the player catches up.
    pub(crate) seek_shown: Option<(f64, Instant)>,
    pub(crate) show_remaining: bool,
    pub(crate) last_paused: Option<bool>,
    pub(crate) last_eof: bool,
    pub(crate) last_subtitle: Option<i64>,
    /// The second subtitle that was on when the subtitles were switched off.
    pub(crate) last_secondary_subtitle: Option<i64>,
    pub(crate) folder: Option<(usize, usize)>,
    pub(crate) chapters: Vec<f64>,
    pub(crate) chapter_titles: Vec<String>,
    /// The open file, for the previews; None for a file without video.
    pub(crate) media_path: Option<std::path::PathBuf>,
    /// Title of the open file (what a screenshot is named after). An original that takes over from
    /// its preview keeps the title of the request.
    pub(crate) media_title: String,
    pub(crate) has_video: bool,
    /// The layout the controls and the window were set up for (`profile.layout` of the loaded file;
    /// Full while empty). Set when the window enters or leaves the compact player.
    pub(crate) layout: WindowLayout,
    /// What the kind of the open file allows; default while empty.
    pub(crate) profile: MediaProfile,
    pub(crate) thumb_aspect: f32,
    /// Second mpv that makes the previews, created on the first hover.
    pub(crate) thumbs: Option<ThumbWorker>,
    pub(crate) thumb_cache: ThumbCache<gdk::Texture>,
    /// Preview asked for (and waiting for the debounce), by 5 s bucket.
    pub(crate) thumb_wanted: Option<u64>,
    /// Buckets whose preview could not be made: time-only, not asked for again.
    pub(crate) thumb_failed: std::collections::HashSet<u64>,
    pub(crate) thumb_timer: Option<glib::SourceId>,
    pub(crate) tooltip_visible: bool,
    /// Rate limit of the keyframe seeks while dragging, and the trailing one.
    pub(crate) scrub_throttle: Throttle,
    pub(crate) scrub_timer: Option<glib::SourceId>,
    /// The volume slider beside the speaker: wanted open, or closing after its delay.
    pub(crate) volume_opening: lanterna_core::controls::VolumeOpening,
    pub(crate) volume_collapse_timer: Option<glib::SourceId>,
    pub(crate) popover_open: bool,
    /// Aspect ratio chosen from the menu for the open file.
    pub(crate) aspect: crate::menus::Aspect,
    /// The A-B repeat of the open file, as drawn on the seek bar.
    pub(crate) ab_loop: AbLoop,
    /// Another file was asked for and has not loaded: what needs the open file waits (the old media
    /// is still there meanwhile).
    pub(crate) loading: u32,
    /// The playlist plays in shuffled order (read back from the player).
    pub(crate) shuffled: bool,
    /// "Fill screen": the picture crops the black bars (a session setting).
    pub(crate) fill_screen: bool,
    /// Effective orientation of the open video in degrees clockwise: the file's own rotation plus
    /// the user's.
    pub(crate) rotation: u32,
    /// The video showed its first frame; before that nothing of the controls is drawn.
    pub(crate) ready: bool,
    /// Keys that are down (lower-cased keyvals), to tell auto-repeat from a new press.
    pub(crate) held: std::collections::HashSet<u32>,
    /// The control with the keyboard focus ring (Tab), if any.
    pub(crate) focus: Option<WidgetId>,
    pub(crate) wheel: lanterna_core::input::WheelSteps,
    /// Where a press on the video started, while it may still become a window drag.
    pub(crate) window_drag_from: Option<(f32, f32)>,
    /// The press became a window drag: it is not a click.
    pub(crate) window_dragged: bool,
    pub(crate) idle_timer: Option<glib::SourceId>,
    pub(crate) osd_timer: Option<glib::SourceId>,
    /// Builds the text of the last playback message in the active language.
    pub(crate) osd_render: Option<Rc<dyn Fn() -> String>>,
    /// The message on screen is "Blender is preparing this file": it goes when the preparation ends.
    pub(crate) osd_preparing: bool,
    pub(crate) click_timer: Option<glib::SourceId>,
    /// The open dialog is on screen.
    pub(crate) dialog_open: bool,
    /// The window received its close request: nothing may open from now on.
    pub(crate) closing: bool,
    /// The question about playing an Insta360 original instead of the preview that was opened.
    pub(crate) full_question: Option<crate::dialogs::ui::FullQuestion>,
    /// The statistics panel's once-a-second refresh, while that panel is open.
    pub(crate) statistics_poll: Option<crate::panels::statistics::Poll>,
    /// The picture information panel is open: cleared when it closes, so a late read is dropped.
    pub(crate) image_info_poll: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The settings or the about panel is open (or sliding in).
    pub(crate) panel_open: bool,
    /// The part of the panel the button went down on.
    pub(crate) panel_pressed: Option<crate::panels::ui::PanelPart>,
    /// Where the licence texts were found when the about panel opened.
    pub(crate) licences: Option<Licences>,
    /// Counts the files that have loaded: a gear panel or a chapter pick belongs to one of them.
    pub(crate) load_serial: u64,
    /// What the open gear panel was last built from, to rebuild it only when that changes.
    pub(crate) gear_status: Option<lanterna_core::menu::GearDeps>,
    /// The bar button the pointer rests on and the one whose tooltip is showing (it shows after
    /// `BAR_TOOLTIP_DELAY`).
    pub(crate) bar_tooltip_candidate: Option<WidgetId>,
    pub(crate) bar_tooltip_for: Option<WidgetId>,
    pub(crate) bar_tooltip_timer: Option<glib::SourceId>,
    /// The `sub-pos` (percent) the player was last told to use for the subtitles.
    pub(crate) sub_pos: i64,
    /// How the open file is drawn: a sphere (360) or flat.
    pub(crate) projection: Projection,
    /// The hint about keeping the window on top was shown (once per session).
    pub(crate) pip_hint_shown: bool,
    /// The 360 mode chosen from the menu for the open file (`None`: automatic).
    pub(crate) proj_choice: Option<ProjectionOverride>,
    /// A drag on the video that turns a 360 view.
    pub(crate) look: Option<lanterna_core::video360::look::LookDrag>,
    /// A drag that moves an enlarged picture: where the pointer was last.
    pub(crate) image_pan: Option<(f32, f32)>,
    /// A drag that turns or moves a 3D model.
    pub(crate) model_drag: Option<crate::model_mode::ModelDrag>,
    /// Whether the slideshow ran at the last state report (a change is told on screen).
    pub(crate) last_slideshow: bool,
    /// The view keeps turning after a drag was released.
    pub(crate) inertia: Option<lanterna_core::video360::look::Inertia>,
    pub(crate) inertia_t: Instant,
    pub(crate) inertia_ticking: bool,
    /// The animated return to the initial view: where it starts and ends.
    pub(crate) view_reset: Option<(ViewState, ViewState)>,
    /// The button went down on the orientation sphere (a click there resets the view).
    pub(crate) orient_pressed: bool,
    /// Scale of the touchpad pinch at the last step.
    pub(crate) pinch_last: f64,
    /// Origin of the clock of the drag samples.
    pub(crate) epoch: Instant,
    /// Makes the thumbnails of Continue watching; it lives only while the start screen shows.
    pub(crate) recent_thumbs: Option<ThumbWorker>,
    /// Size in pixels of the open video.
    pub(crate) video_size: (u32, u32),
    /// mpv's own subtitles are hidden and the layer draws them (a 360 video).
    pub(crate) sub_hidden: bool,
    /// The timer that reads the subtitles of a 360 video, while one runs.
    pub(crate) sub_poll: Option<glib::SourceId>,
    /// A read of that text is on its way.
    pub(crate) sub_read: bool,
    /// The crop mpv was told to apply (the first eye of a stereo sphere) or restore.
    pub(crate) crop: Option<(u32, u32)>,
}

pub(crate) struct Inner {
    /// The video path, told when a 360 view turns without a new frame.
    pub(crate) video: crate::video::VideoView,
    pub(crate) layer: Layer,
    pub(crate) window: adw::ApplicationWindow,
    pub(crate) header: adw::HeaderBar,
    pub(crate) overlay: gtk::Overlay,
    pub(crate) empty: Empty,
    pub(crate) controller: Rc<Controller>,
    pub(crate) menus: std::cell::OnceCell<crate::menus::ui::Menus>,
    pub(crate) s: RefCell<State>,
    /// The TVs found and the cast mode.
    pub(crate) cast: RefCell<crate::cast::CastState>,
    /// The generated and translated subtitles: what the controller of the core knows, its worker
    /// threads, and what is on screen of them.
    pub(crate) speech: RefCell<crate::speech::speech_ui::SpeechUi>,
    /// The transcript of an audio file: the controller of the core and what the window keeps for
    /// its panel.
    pub(crate) transcript: RefCell<crate::transcript::TranscriptUi>,
    /// The audio alignment of the subtitles that runs, if one does.
    pub(crate) sync: RefCell<crate::tracks::sync::SubtitleSyncUi>,
    pub(crate) screen_reader: crate::platform::screen_reader::ScreenReader,
    /// Skip button, next episode and sleep timer.
    pub(crate) series: RefCell<crate::series::Series>,
    /// The phone remote session, off until the user opens it.
    pub(crate) remote: RefCell<crate::remote::Remote>,
    /// The photo editor, while its panel is open.
    pub(crate) photo_edit: RefCell<crate::panels::photo_edit::PhotoEdit>,
    /// The conversion of files, made when its panel is first opened.
    pub(crate) convert: RefCell<crate::panels::convert::ConvertState>,
}

pub struct Controls {
    /// Held to keep the controls alive.
    #[allow(dead_code)]
    inner: Rc<Inner>,
}

thread_local! {
    /// The controls of the main thread, for `stop_previews`.
    pub(crate) static ACTIVE: RefCell<Weak<Inner>> = const { RefCell::new(Weak::new()) };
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

/// Turns the phone remote off (main thread): call when the application shuts down.
pub fn stop_remote() {
    if let Some(inner) = ACTIVE.with(|a| a.borrow().upgrade()) {
        inner.phone_remote_shutdown();
    }
}

/// Stops a batch of conversions (main thread): call when the application shuts down.
pub fn stop_convert() {
    if let Some(inner) = ACTIVE.with(|a| a.borrow().upgrade()) {
        inner.convert_shutdown();
    }
}

/// Stops the generation of subtitles and its recognizer (main thread): call when the application
/// shuts down.
pub fn stop_speech() {
    if let Some(inner) = ACTIVE.with(|a| a.borrow().upgrade()) {
        inner.cancel_subtitle_sync(false);
        inner.series.borrow_mut().session.close_intro();
        inner.speech_shutdown();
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
            screen_reader: crate::platform::screen_reader::ScreenReader::start(),
            video,
            layer: parts.layer,
            window: window.clone(),
            header: parts.header,
            overlay: parts.overlay,
            empty: parts.empty,
            controller: controller.clone(),
            menus: std::cell::OnceCell::new(),
            cast: RefCell::new(crate::cast::CastState::new()),
            speech: RefCell::new(crate::speech::speech_ui::SpeechUi::new(
                crate::speech::Dirs::resolve(),
                !controller.persists(),
            )),
            transcript: RefCell::default(),
            sync: RefCell::default(),
            series: RefCell::new(crate::series::Series::new()),
            remote: RefCell::new(crate::remote::Remote::new()),
            photo_edit: RefCell::default(),
            convert: RefCell::default(),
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
                last_secondary_subtitle: None,
                folder: None,
                chapters: Vec::new(),
                chapter_titles: Vec::new(),
                media_path: None,
                media_title: String::new(),
                has_video: false,
                layout: WindowLayout::Full,
                profile: MediaProfile::default(),
                thumb_aspect: 16.0 / 9.0,
                thumbs: None,
                thumb_cache: ThumbCache::textures(),
                thumb_wanted: None,
                thumb_failed: std::collections::HashSet::new(),
                thumb_timer: None,
                tooltip_visible: false,
                scrub_throttle: Throttle::new(theme::SCRUB_INTERVAL),
                scrub_timer: None,
                volume_opening: Default::default(),
                volume_collapse_timer: None,
                popover_open: false,
                aspect: crate::menus::Aspect::Auto,
                ab_loop: AbLoop::Off,
                loading: 0,
                shuffled: false,
                fill_screen: false,
                rotation: 0,
                ready: false,
                held: std::collections::HashSet::new(),
                focus: None,
                wheel: lanterna_core::input::WheelSteps::new(1.0),
                window_drag_from: None,
                window_dragged: false,
                idle_timer: None,
                osd_timer: None,
                osd_render: None,
                osd_preparing: false,
                click_timer: None,
                projection: Projection::flat(),
                proj_choice: None,
                pip_hint_shown: false,
                look: None,
                image_pan: None,
                model_drag: None,
                last_slideshow: false,
                inertia: None,
                inertia_t: Instant::now(),
                inertia_ticking: false,
                view_reset: None,
                orient_pressed: false,
                pinch_last: 1.0,
                epoch: Instant::now(),
                video_size: (0, 0),
                recent_thumbs: None,
                sub_hidden: false,
                sub_poll: None,
                sub_read: false,
                crop: None,
                dialog_open: false,
                closing: false,
                full_question: None,
                statistics_poll: None,
                image_info_poll: None,
                panel_open: false,
                panel_pressed: None,
                licences: None,
                load_serial: 0,
                gear_status: None,
                bar_tooltip_candidate: None,
                bar_tooltip_for: None,
                bar_tooltip_timer: None,
                sub_pos: layout::SUB_POS_DEFAULT,
            }),
        });
        let empty_shown = inner.empty.is_shown();
        inner.layer.with(|m| m.empty = empty_shown);
        ACTIVE.with(|a| *a.borrow_mut() = Rc::downgrade(&inner));
        inner.series_attach_intro();
        inner.connect();
        inner.install_menus();
        inner.install_cast();
        inner.install_remote();
        inner.install_model_mode();
        inner.install_speech();
        inner.install_transcript();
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
        window.connect_close_request({
            let weak = Rc::downgrade(&inner);
            move |_| {
                // The editor asks about what would be lost first; closing goes on when it is closed.
                let mut asking = false;
                alive(&weak, |i| {
                    asking = i.leave_editor_for(|i| {
                        // An editor with nothing to lose closes at once, still inside this request: GTK takes no
                        // second one before the first is answered.
                        let window = i.window.clone();
                        glib::idle_add_local_once(move || window.close());
                    });
                });
                // A batch under way asks before it is stopped.
                if !asking {
                    alive(&weak, |i| asking = i.convert_holds_close());
                }
                if asking {
                    return glib::Propagation::Stop;
                }
                alive(&weak, |i| {
                    i.s.borrow_mut().closing = true;
                    i.withdraw_full_question();
                });
                glib::Propagation::Proceed
            }
        });
        Controls { inner }
    }
}

pub(crate) fn alive(weak: &Weak<Inner>, f: impl FnOnce(&Rc<Inner>)) {
    if let Some(inner) = weak.upgrade() {
        f(&inner);
    }
}
