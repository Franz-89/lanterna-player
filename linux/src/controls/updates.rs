//! What the controls do for each update of the controller: a file loaded, the state changed, a preview.

use crate::app::controller::Update;
use crate::app::state::Inner;
use crate::audio_mode;
use crate::controls::model::AbLoop;
use crate::draw::anim::Target;
use crate::i18n::Key;
use crate::platform::util;
use crate::view360::insta360::insta360_notice;
use crate::{i18n, theme};
use gtk::glib;
use lanterna_core::model3d::NoticeReason;

/// The words for why a `.cube` file cannot be used: the core's text, or ours when the file is not there.
fn lut_reason(reason: &str) -> String {
    if reason.is_empty() {
        i18n::text(Key::LogColorsLutNotFound).to_owned()
    } else {
        reason.to_owned()
    }
}
use std::rc::Rc;
use std::time::{Duration, Instant};

impl Inner {
    // ------------------------------------------------------------------ controller updates

    pub(crate) fn on_update(self: &Rc<Self>, update: &Update) {
        // What the inhibitor of the screen follows; the controller has the new state already.
        if matches!(
            update,
            Update::Loaded(_)
                | Update::State
                | Update::Ended(_)
                | Update::Failed(_)
                | Update::Error(_)
        ) {
            self.convert_playing();
        }
        match update {
            Update::Loaded(info) => {
                // Its picture is no longer on screen.
                self.leave_photo_edit();
                self.cancel_subtitle_sync(false);
                self.s.borrow_mut().last_secondary_subtitle = None;
                self.on_loaded(info);
                self.series_loaded(info);
                self.speech_loaded(info);
                self.menus_file_changed();
                self.statistics_file_changed();
                self.image_info_file_changed();
                self.shortcuts_file_changed();
            }
            Update::Statistics {
                token,
                loaded_at,
                snapshot,
            } => self.on_statistics(token, *loaded_at, snapshot.as_deref()),
            Update::ImageInfo {
                token,
                loaded_at,
                rows,
            } => self.on_image_info(token, *loaded_at, rows.as_deref()),
            Update::Edit(news) => self.on_edit_news(news),
            Update::SubtitlePrefs => {
                self.refresh_gear();
            }
            Update::SubtitleSync(event) => self.on_subtitle_sync_event(event.clone()),
            Update::Intro(event) => self.on_intro_event(event.clone()),
            Update::PreviewLoaded(info) => {
                self.series_preview_loaded(info);
                self.on_preview_loaded(info)
            }
            // A late verdict about the file that is being replaced says nothing about the next one.
            Update::SlowPlayback if self.s.borrow().loading == 0 => {
                self.osd_warning(|| i18n::text(Key::OsdInsta360Slow).to_owned())
            }
            Update::SlowPlayback => {}
            // One file of a selection: the next one is on its way, so nothing here goes.
            Update::FileSkipped => self.osd_error(|| i18n::error_open().to_owned()),
            Update::RotationNotSaved => {
                self.osd_warning(|| i18n::text(Key::RotationNotSaved).to_owned())
            }
            Update::LevelApplied => self.video.redraw(),
            Update::Projection(p) => self.on_projection(*p),
            Update::State => self.on_state(),
            Update::Ended(reason) => {
                let eof = *reason == lanterna_core::EndReason::Eof;
                // The core decides whether the next file starts (or the first, when the folder repeats).
                let end = if eof
                    && self.s.borrow().wanted
                    && self.s.borrow().loading == 0
                    && !self.cast_active()
                {
                    self.series_file_ended()
                } else {
                    crate::series::FileEnd::Continue
                };
                if end == crate::series::FileEnd::Advanced {
                    return;
                }
                self.show_cursor();
                self.show_controls();
            }
            Update::FullResolution {
                serial,
                paths,
                index,
                original,
            } => self.ask_full_resolution(*serial, paths.clone(), *index, original.clone()),
            Update::Opening => {
                self.withdraw_full_question();
                // Whoever opens a file is awake: no suspend or shut down after it.
                self.series_file_requested();
                self.cancel_subtitle_sync(false);
                // A TV playing the old file keeps playing until the new file has loaded
                // (`cast_file_loaded`), so a refused open does not drop the cast.
                // mpv would keep a forced ratio for the next file; the menu starts from "Automatico"
                // again. Reset here, before the open is queued, so a later pick is never overtaken.
                if std::mem::take(&mut self.s.borrow_mut().aspect) != crate::menus::Aspect::Auto {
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
                self.osd_error(|| i18n::error_engine().to_owned());
                // The player is gone: the playlist panel, the media path and the key commands go with
                // it, as after a file that failed to play.
                self.reset_to_empty();
            }
            // An address the player refused before starting: the same network notice as one that fails.
            Update::Error(message) if error_class(message) == ErrorClass::OpenAddress => {
                self.handle_open_refusal("an address failed to open", || {
                    i18n::text(Key::AddressFailed).to_owned()
                });
            }
            // Never started: what was playing, if anything, keeps playing.
            Update::Error(message) if error_class(message) == ErrorClass::OpenFile => {
                self.handle_open_refusal("a file failed to open", || i18n::error_open().to_owned());
            }
            Update::UnsupportedRaw(maker) => {
                let maker = maker.clone();
                self.handle_open_refusal("an unsupported RAW file was opened", move || {
                    i18n::error_unsupported_raw(&maker)
                });
            }
            // A 3D model that Lanterna cannot read: said the way any refused file is.
            Update::UnsupportedModel(feature) => {
                let feature = feature.clone();
                self.handle_open_refusal("an unsupported 3D model was opened", move || {
                    i18n::text_with(Key::ModelUnsupported, &[("feature", &feature)])
                });
            }
            Update::InvalidModel => {
                self.handle_open_refusal("a damaged 3D model was opened", || {
                    i18n::text(Key::ModelDamaged).to_owned()
                });
            }
            Update::Preparing(preparing) => self.osd_preparing(*preparing),
            // A network source started and failed: nothing plays any more.
            Update::Error(message) if error_class(message) == ErrorClass::PlayAddress => {
                self.osd_error(|| i18n::text(Key::AddressFailed).to_owned());
                self.reset_to_empty();
            }
            // Started and failed: nothing plays any more.
            Update::Error(message) if error_class(message) == ErrorClass::PlayFile => {
                self.osd_error(|| i18n::error_open().to_owned());
                self.reset_to_empty();
            }
            Update::OpenNotice(text) => {
                let text = text.clone();
                self.osd_warning(move || text.clone());
            }
            Update::Screenshot(true) => {
                self.osd(|| i18n::screenshot_saved().to_owned(), theme::OSD_HOLD)
            }
            Update::Screenshot(false) => self.osd_error(|| i18n::screenshot_failed().to_owned()),
            Update::SubtitlesLoaded(true) => {
                self.osd(|| i18n::subtitles_loaded().to_owned(), theme::OSD_HOLD)
            }
            Update::SubtitlesLoaded(false) => {
                self.osd_error(|| i18n::subtitles_failed().to_owned())
            }
            // The menu is built when it opens, so it needs no refresh here.
            Update::Tracks => {
                self.refresh_gear();
                self.speech_tracks_changed();
            }
            Update::Delay { audio, ms } => self.delay_notice(*audio, *ms),
            Update::Repeat(mode) => {
                // Repeating the folder makes the previous and next buttons usable at its ends.
                self.sync_bar();
                self.repeat_notice(*mode)
            }
            Update::AudioDeviceMissing => {
                self.osd_warning(|| i18n::output_device_missing().to_owned())
            }
            Update::Resumed(position) => {
                let position = *position;
                self.osd(move || i18n::resume(position), theme::OSD_HOLD);
            }
            Update::Recent => self.sync_recent_view(),
            Update::Rotated { degrees, effective } => self.on_rotated(*degrees, *effective),
            Update::LogColorsFailed { file, reason } => {
                let reason = lut_reason(reason);
                let text = i18n::text_with(
                    Key::LogColorsLutError,
                    &[("file", file.as_str()), ("reason", reason.as_str())],
                );
                self.osd_error(move || text.clone());
            }
            Update::LogColorsGone { file, reason } => {
                let reason = lut_reason(reason);
                let text = i18n::text_with(
                    Key::LogColorsLutMissing,
                    &[("file", file.as_str()), ("reason", reason.as_str())],
                );
                self.osd_warning(move || text.clone());
            }
            Update::AbLoopRefused => self.ab_loop_refused(),
            Update::Playlist => {
                self.sync_playlist();
                self.series_playlist_changed();
            }
            Update::Settings => self.series_settings_changed(),
            Update::Ready | Update::Error(_) => {}
        }
    }

    fn on_loaded(self: &Rc<Self>, info: &lanterna_core::MediaInfo) {
        self.close_gear();
        self.s.borrow_mut().load_serial += 1;
        self.cast_file_loaded(&info.path);
        self.video.new_file();
        // A subtitle track id belongs to its file: the CC key must not reuse the previous one.
        self.s.borrow_mut().last_subtitle = None;
        self.stop_recent_thumbs();
        // mpv would keep a forced ratio for the next file, however it was opened (the folder
        // keys do not go through `Update::Opening`): the menu starts from "Auto" again.
        if std::mem::take(&mut self.s.borrow_mut().aspect) != crate::menus::Aspect::Auto {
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
            s.media_title = crate::window::media_title(info);
            s.has_video = s.profile.seek_preview && info.video_width > 0;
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
        // The parts of a split recording are known only now.
        self.convert_hear();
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
        if info
            .model
            .as_ref()
            .is_some_and(crate::model_mode::lacks_files)
        {
            self.osd_key(Key::ModelMissingFiles, theme::OSD_HOLD);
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
            self.osd_warning(move || i18n::text_with(key, &[("names", &notice.names)]));
        }
        if let Some((key, file)) = insta360_notice(info) {
            self.osd_warning(move || match &file {
                Some(file) => i18n::text_with(key, &[("file", file)]),
                None => i18n::text(key).to_owned(),
            });
        }
        self.cast_next_loaded();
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
        self.redraw();
        self.osd_warning(|| i18n::text(Key::OsdInsta360Preview).to_owned());
    }

    /// The core reports the original's size for the preview, so the window keeps its shape; the
    /// 360 pass needs the size the preview decodes at, or it would draw every frame scaled up to
    /// the original's. mpv knows it a moment after the load: asked every 25 ms, for 1.5 s at most.
    fn watch_preview_size(self: &Rc<Self>, path: String) {
        self.ask_preview_size(path, 60);
    }

    /// One look at the size the preview decodes at, off the main loop; another one in 25 ms while
    /// mpv does not know it and `left` allows.
    fn ask_preview_size(self: &Rc<Self>, path: String, left: u32) {
        let weak = Rc::downgrade(self);
        self.controller
            .read_properties(&["video-params/w", "video-params/h"], move |values| {
                let Some(i) = weak.upgrade() else {
                    return;
                };
                let still_preview = i
                    .controller
                    .media()
                    .is_some_and(|m| m.insta360_preview && m.path == path);
                if !still_preview {
                    return;
                }
                let number = |at: usize| {
                    values
                        .get(at)
                        .and_then(|v| v.as_deref())
                        .and_then(|v| v.parse::<u32>().ok())
                        .filter(|&n| n > 0)
                };
                let (Some(w), Some(h)) = (number(0), number(1)) else {
                    if left > 1 {
                        glib::timeout_add_local_once(Duration::from_millis(25), move || {
                            if let Some(i) = weak.upgrade() {
                                i.ask_preview_size(path, left - 1);
                            }
                        });
                    }
                    return;
                };
                log::debug!("the preview decodes at {w}x{h}");
                i.s.borrow_mut().video_size = (w, h);
                i.sync_render();
                i.redraw();
            });
    }

    fn on_state(self: &Rc<Self>) {
        let st = self.controller.state();
        let (wanted, paused_changed, eof_started, eof_changed, slideshow_changed) = {
            let mut s = self.s.borrow_mut();
            let old = s.last_paused.replace(st.paused);
            let eof_started = st.eof_reached && !s.last_eof;
            let eof_changed = st.eof_reached != s.last_eof;
            s.last_eof = st.eof_reached;
            let slideshow_changed =
                std::mem::replace(&mut s.last_slideshow, st.slideshow) != st.slideshow;
            (
                s.wanted,
                old.is_some_and(|o| o != st.paused),
                eof_started,
                eof_changed,
                slideshow_changed,
            )
        };
        if paused_changed || eof_changed {
            self.series_state_changed();
        }
        if wanted && slideshow_changed {
            self.slideshow_changed(st.slideshow);
        }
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
        self.intro_state_changed();
        self.convert_sound_state(st.path.as_deref(), st.audio_track);
        self.sync_bar();
        self.sync_working();
    }

    fn handle_open_refusal(
        self: &Rc<Self>,
        reason: &'static str,
        render: impl Fn() -> String + 'static,
    ) {
        log::info!("{reason}");
        self.series_file_requested();
        self.end_loading_request();
        self.osd_error(render);
        if !self.s.borrow().wanted {
            audio_mode::leave_audio(&self.window, &self.header);
            self.set_empty(true);
        }
    }
}

/// Which notice a controller error asks for. An address is told apart first: its message also
/// starts with the file one.
#[derive(Debug, PartialEq, Eq)]
enum ErrorClass {
    OpenAddress,
    OpenFile,
    PlayAddress,
    PlayFile,
    Other,
}

fn error_class(message: &str) -> ErrorClass {
    if message.starts_with("cannot open address") {
        ErrorClass::OpenAddress
    } else if message.starts_with("cannot open") {
        ErrorClass::OpenFile
    } else if message.starts_with("cannot play network address") {
        ErrorClass::PlayAddress
    } else if message.starts_with("cannot play file") {
        ErrorClass::PlayFile
    } else {
        ErrorClass::Other
    }
}

#[cfg(test)]
mod class_tests {
    use super::*;

    #[test]
    fn an_address_that_cannot_open_gets_the_network_notice_not_the_file_one() {
        assert_eq!(
            error_class("cannot open address: x"),
            ErrorClass::OpenAddress
        );
        assert_eq!(error_class("cannot open /a/b.mp4: x"), ErrorClass::OpenFile);
        assert_eq!(
            error_class("cannot play network address: x"),
            ErrorClass::PlayAddress
        );
        assert_eq!(error_class("cannot play file: x"), ErrorClass::PlayFile);
        assert_eq!(error_class("something else"), ErrorClass::Other);
    }
}
