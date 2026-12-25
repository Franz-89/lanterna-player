//! Handling the events that come from the playback core.

use crate::app::App;
use crate::app::{
    Drag, FitAction, TIMER_MEASURE, TIMER_UPDATE, VideoFit, fit_action, forced_fit,
    video_dimensions,
};
use crate::controls::osd::Osd;
use crate::menus::menu::Aspect;
use crate::panels::settings::preferences::AbLoop;
use crate::strings::{self, Key};
use crate::theme;
use crate::video::engine::CoreEvent;
use crate::window;
use lanterna_core::media::profile::{Artwork, WindowLayout};
use lanterna_core::{EndReason, MediaInfo, MediaProfile, PlaybackState, Projection};
use std::path::{Path, PathBuf};
use std::time::Instant;
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowPos,
};

/// The words for why a `.cube` file cannot be used: the core's text, or ours when the file is not there.
fn lut_reason(reason: String) -> String {
    if reason.is_empty() {
        strings::text(Key::LogColorsLutNotFound).into()
    } else {
        reason
    }
}

impl App {
    pub fn on_core_events(&mut self) {
        for ev in self.events.drain() {
            if self.shutting_down
                && !matches!(ev, CoreEvent::ShutdownDone | CoreEvent::RecentStopped)
            {
                continue;
            }
            match ev {
                CoreEvent::State(s) => self.on_state(s),
                CoreEvent::Loaded(info, audio_width) => self.on_loaded(*info, audio_width),
                CoreEvent::TracksChanged(tracks) => {
                    log::debug!("track list changed: {} entries", tracks.len());
                    if let Some(info) = self.info.as_mut() {
                        info.tracks.clone_from(&tracks);
                        self.intro_state_changed();
                        self.speech_tracks_changed(&tracks);
                        self.refresh_gear();
                        self.sync_bar();
                        self.sync_bar_tooltip();
                        self.update_tooltip();
                    }
                }
                CoreEvent::Projection(p) => self.on_projection(*p),
                CoreEvent::Ended(reason) => self.on_ended(reason),
                CoreEvent::Error(msg) => self.on_error(&msg, Key::ErrorOpen),
                CoreEvent::AddressError(msg) => self.on_error(&msg, Key::AddressFailed),
                CoreEvent::AddressPicked(picked) => self.on_address_picked(picked),
                CoreEvent::Statistics(poll, stats) => self.on_statistics(&poll, stats.as_deref()),
                CoreEvent::ImageInfo(token, path, rows) => self.on_image_info(&token, &path, rows),
                CoreEvent::OpenNotice(text) => self.osd(Osd::warning(Osd::Message(text))),
                CoreEvent::OpenRefused(msg) => self.on_open_refused(&msg),
                CoreEvent::UnsupportedRaw(maker) => self.on_unsupported_raw(&maker),
                CoreEvent::ModelRefused(feature) => self.on_model_refused(feature.as_deref()),
                CoreEvent::Preparing(preparing) => self.on_file_preparing(preparing),
                CoreEvent::FirstFrame => self.on_first_frame(),
                CoreEvent::Ready => {
                    self.engine_ready = true;
                    if !self.opts.starts_with_media && !self.opts.measure {
                        self.refresh_recent();
                        self.schedule_integrations(400);
                        self.trigger_update_tasks(false);
                    }
                }
                CoreEvent::Failed(msg) => {
                    log::error!("engine failed: {msg}");
                    self.series_file_gone("the engine failed");
                    self.loading = false;
                    self.speech_open_refused();
                    self.osd(Osd::error(Key::ErrorEngine));
                    self.after_media_change();
                }
                CoreEvent::Insta360FullResolution { answer, stop } => {
                    crate::dialogs::ask_full_resolution(self.hwnd, answer, stop);
                }
                CoreEvent::Notice(key, severity) => {
                    self.osd(Osd::Flagged(severity, Box::new(key.into())))
                }
                CoreEvent::FilePreferences { path, prefs } => {
                    if self.info.as_ref().is_some_and(|info| info.path == path) {
                        self.file_prefs = prefs;
                    }
                }
                CoreEvent::DelayChanged { path, audio, ms } => {
                    if self.info.as_ref().is_some_and(|info| info.path == path) {
                        let delay = if audio {
                            &mut self.file_prefs.audio_delay
                        } else {
                            &mut self.file_prefs.sub_delay
                        };
                        *delay = (ms != 0).then_some(ms as f64 / 1000.0);
                        self.osd(Osd::Delay { audio, ms });
                    }
                }
                CoreEvent::LogColors { path, choice } => {
                    if self.info.as_ref().is_some_and(|info| info.path == path) {
                        self.log_colors = choice;
                    }
                }
                CoreEvent::LogColorsFailed { file, reason } => {
                    let reason = lut_reason(reason);
                    self.osd(Osd::error(Osd::Message(strings::text_with(
                        Key::LogColorsLutError,
                        &[("file", &file), ("reason", &reason)],
                    ))))
                }
                CoreEvent::LogColorsGone { file, reason } => {
                    let reason = lut_reason(reason);
                    self.osd(Osd::warning(Osd::Message(strings::text_with(
                        Key::LogColorsLutMissing,
                        &[("file", &file), ("reason", &reason)],
                    ))))
                }
                CoreEvent::Rotated {
                    path,
                    degrees,
                    effective,
                } => self.on_rotated(path, degrees, effective),
                CoreEvent::AbLoopRefused { path } => {
                    if self.info.as_ref().is_some_and(|info| info.path == path) {
                        self.ab_loop = AbLoop::Off;
                        self.sync_bar();
                    }
                }
                CoreEvent::PlaylistChanged { merged } => {
                    if merged && self.has_media {
                        self.loading = false;
                        self.speech_open_refused();
                    }
                    self.sync_playlist();
                    self.series_playlist_changed();
                    self.sync_bar();
                    self.sync_integrations();
                }
                CoreEvent::AudioDevices(list) => self.on_audio_devices(list),
                CoreEvent::Recent {
                    generation,
                    entries,
                } => self.on_recent(generation, entries),
                CoreEvent::UpdateNotice(version) => {
                    self.osd_for(Osd::UpdatedTo(version), theme::OSD_HOLD_UPDATE)
                }
                CoreEvent::UpdateCheck(outcome) => self.on_update_check(outcome),
                CoreEvent::ShutdownDone => {
                    self.closing_engine = false;
                    if !self.closing_recent {
                        self.destroy_window();
                    }
                }
                CoreEvent::RecentStopped => {
                    self.closing_recent = false;
                    if self.shutting_down && !self.closing_engine {
                        self.destroy_window();
                    }
                }
                CoreEvent::Cast(event) => self.on_cast_event(event),
                CoreEvent::RemoteReady(cancel, result) => {
                    self.on_phone_remote_ready(&cancel, result)
                }
                CoreEvent::RemoteCommands => self.on_phone_remote_commands(),
                CoreEvent::Speech(event) => self.on_speech_event(event),
                CoreEvent::TranscriptSaved(saved) => self.on_transcript_saved(saved),
                CoreEvent::SubtitleSync(event) => self.on_subtitle_sync_event(event),
                CoreEvent::Intro(event) => self.on_intro_event(event),
                CoreEvent::Edit(news) => self.on_edit_news(news),
                CoreEvent::PowerAnswer(id, answer) => self.on_power_answer(id, answer),
                CoreEvent::CredentialsCleaned => {
                    if !self.settings.credentials_cleaned {
                        self.settings.credentials_cleaned = true;
                        self.commit_settings(false);
                    }
                }
            }
        }
        self.flush();
    }

    fn on_state(&mut self, mut s: PlaybackState) {
        self.track_recent_progress(&s);
        // While the volume slider is dragged it shows the pointer, not the player.
        if self.drag == Drag::Volume {
            s.volume = self.st.volume;
        }
        let old = std::mem::replace(&mut self.st, s);
        if self.ab_loop != AbLoop::Off && old.path != self.st.path {
            // A new file is starting (playlist jump, auto-advance, open): the loop belongs to the old one.
            self.ab_loop = AbLoop::Off;
        }
        if old.audio_track != self.st.audio_track || old.path != self.st.path {
            self.convert_hear();
        }
        if old.audio_track != self.st.audio_track || old.subtitle_track != self.st.subtitle_track {
            log::debug!(
                "selected tracks: audio {:?}, subtitle {:?}",
                self.st.audio_track,
                self.st.subtitle_track
            );
        }
        if let Some(id) = self.st.subtitle_track {
            self.last_subtitle_track = Some(id);
        }
        // The pause the timer asked for arrived, or the user resumed a file that was already paused.
        if self.st.paused || old.paused {
            self.series.sleep_stopped = false;
        }
        if self.has_media && old.slideshow != self.st.slideshow {
            self.osd(if self.st.slideshow {
                Key::OsdSlideshowStarted
            } else {
                Key::OsdSlideshowStopped
            });
        }
        if self.has_media && old.paused != self.st.paused {
            if self.profile.play_pause && !self.st.eof_reached && !self.cast_active() {
                self.pop_glyph(!self.st.paused);
            }
            if self.profile.play_pause && self.st.paused {
                self.show_cursor();
                self.show_controls();
            } else {
                self.last_activity = Instant::now();
            }
            if self.series.next_shown && self.series_prompts_allowed() {
                let now = self.series_now_ms();
                self.tick_next(now);
            }
            self.schedule_idle();
        }
        if self.st.eof_reached && !old.eof_reached {
            self.show_cursor();
            self.show_controls();
        }
        self.intro_state_changed();
        self.speech_state();
        self.sync_integrations();
        if let Some((target, until)) = self.seek_shown
            && ((self.st.position - target).abs() < 1.0 || Instant::now() > until)
        {
            self.seek_shown = None;
        }
        self.sync_bar();
    }

    fn on_loaded(&mut self, info: MediaInfo, audio_width: Option<u32>) {
        if self.gear_open {
            self.close_settings();
        }
        self.leave_photo_edit();
        self.cancel_subtitle_sync(false);
        // The same recording now plays as its low-resolution preview: nothing of the session changes.
        if info.insta360_preview && self.info.as_ref().is_some_and(|i| i.path == info.path) {
            self.cast_file_loaded(&info.path);
            self.projection = info.projection;
            self.info = Some(info);
            self.intro_closed();
            self.series_rebuild_skip();
            self.osd(Osd::warning(Key::OsdInsta360Preview));
            return;
        }
        self.ab_loop = AbLoop::Off;
        self.last_subtitle_track = None;
        self.last_secondary_subtitle_track = None;
        self.file_prefs = lanterna_core::FilePrefs::default();
        self.log_colors = Default::default();
        self.read_file_preferences(info.path.clone());
        self.recent_loaded(&info);
        self.cast_file_loaded(&info.path);
        self.speech_loaded(&info);
        self.has_media = true;
        // The parts of a split recording are known only now.
        self.convert_hear();
        self.loading = false;
        self.title = info
            .title
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| lanterna_core::media::address::display_name(Path::new(&info.path)));
        self.sync_playlist();
        self.seek_shown = None;
        self.scrub = None;
        self.thumb_wanted = None;
        self.thumb_shown_for = None;
        let profile = MediaProfile::for_info(&info);
        let compact = profile.layout == WindowLayout::Compact;
        let covers = profile.artwork == Artwork::Cover;
        let own_picture = profile.image_pipeline;
        let was_compact = self.win.is_compact();
        let was_own_picture = self.profile.image_pipeline;
        let center_on_monitor = !compact && std::mem::take(&mut self.center_first_video);
        if self.profile.artwork == Artwork::Cover || covers {
            self.clear_cover();
            self.invalidate_audio_metadata();
        } else if let Some(w) = &self.thumbs {
            w.cancel();
        }
        let (vw, vh) = video_dimensions(&info);
        let resumed = info.resume_position;
        let projection = info.projection;
        self.projection = projection;
        if projection.is_360() {
            self.fill_screen = false;
        }
        self.proj_choice = None;
        self.end_look(false);
        self.end_image_pan();
        self.cancel_view_motion();
        let cover_path = (covers && lanterna_core::media::address::parse(&info.path).is_err())
            .then(|| PathBuf::from(&info.path));
        let insta360_notice = insta360_notice(&info);
        // The shortcuts panel lists what acts on the open kind of file: it closes when that changes.
        let model_changed = (self.profile.keys == lanterna_core::media::profile::KeyScope::Model)
            != (profile.keys == lanterna_core::media::profile::KeyScope::Model);
        self.profile = profile;
        self.info = Some(info);
        if model_changed && self.shortcuts_open {
            self.close_settings();
        }
        self.sync_hdr_screen();
        self.image_info_loaded();
        self.subtitle_sync.prefs = Default::default();
        self.read_subtitle_preferences();
        self.series_loaded();
        self.set_layout(profile.layout, audio_width);
        // A picture closes the panel of the player; one audio file after another keeps it.
        if !compact {
            self.close_audio_panel();
        }
        self.sync_bar_set();
        self.sync_model_mode(was_compact);
        self.sync_orient();
        if self.aspect != Aspect::Auto {
            // mpv would keep the forced ratio for the next file; the menu starts from "Automatico" again.
            self.aspect = Aspect::Auto;
            self.engine
                .run("aspect ratio", |p| p.set_aspect_override(None));
        }
        self.set_window_title();
        self.with_ui(|ui| {
            ui.set_thumb_aspect(vw, vh);
            ui.set_thumb(None)
        });
        if compact {
            self.sync_audio_labels();
            if let Some(path) = cover_path {
                self.request_cover(path);
            }
            if !self.opts.measure {
                self.check_remembered_device();
                self.schedule_integrations(150);
            }
        } else if vw > 0 && vh > 0 {
            let from_compact = forced_fit(self.video_fit_pending.take(), was_compact);
            let fit = VideoFit {
                size: (vw, vh),
                center_on_monitor,
                forced: from_compact,
            };
            let should_fit = lanterna_core::common::window_fit::should_fit_window(
                own_picture,
                was_own_picture,
                from_compact,
                self.settings.window_size,
                self.win.user_shaped,
            );
            match fit_action(should_fit, self.can_fit_video()) {
                FitAction::Apply => self.apply_video_fit(fit),
                FitAction::Defer => self.video_fit_pending = Some(fit),
                FitAction::Drop => {}
            }
        }
        if self.win.is_pip() {
            crate::pip::window::refit_pip(self.hwnd, self.display_aspect());
        }
        if let Some(pos) = resumed {
            self.osd(Osd::Resume(pos));
        }
        if self.profile.view360 && projection.is_unsupported() {
            self.osd(Osd::warning(Key::Osd360Unsupported));
        }
        if let Some(message) = insta360_notice {
            self.osd(message);
        }
        self.after_media_change();
        self.cast_next_loaded();
        self.activity();
    }

    fn on_ended(&mut self, reason: EndReason) {
        if reason == EndReason::Eof {
            let end = if self.has_media && !self.loading && !self.cast_active() {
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
    }

    /// An open request was refused while a file plays: that file keeps its title, controls and state;
    /// only the request is over, and the error is shown. With nothing playing, the empty state returns.
    fn on_open_refused(&mut self, msg: &str) {
        log::warn!("open refused: {msg}");
        self.refuse_open(Osd::error(Key::ErrorOpen));
    }

    /// The first picture of the session is on screen.
    pub(crate) fn on_first_frame(&mut self) {
        if self.opts.measure {
            // SAFETY: plain timer call.
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_MEASURE, 300, None);
            }
        } else {
            self.touch_first_recent();
            self.check_remembered_device();
            self.schedule_integrations(150);
            // SAFETY: plain timer call.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_UPDATE);
            }
            self.trigger_update_tasks(true);
        }
    }

    fn on_model_refused(&mut self, feature: Option<&str>) {
        log::warn!("3D model refused: {feature:?}");
        let text = match feature {
            Some(feature) => strings::text_with(Key::ModelUnsupported, &[("feature", feature)]),
            None => strings::text(Key::ModelDamaged).to_string(),
        };
        self.refuse_open(Osd::error(Osd::Message(text)));
    }

    /// A Blender file is made ready in the background: the notice stays until it is, however long Blender
    /// takes, and goes when the file opened, failed or was given up for another.
    fn on_file_preparing(&mut self, preparing: bool) {
        if preparing {
            self.osd_for(
                Key::ModelBlenderPreparing,
                lanterna_core::model3d::PREPARING_HOLD,
            );
        } else if matches!(
            self.osd_message,
            Some(Osd::Text(Key::ModelBlenderPreparing))
        ) {
            self.on_osd_timer();
        }
    }

    fn on_unsupported_raw(&mut self, maker: &str) {
        log::warn!("unsupported RAW format ({maker})");
        self.refuse_open(Osd::error(Osd::UnsupportedRaw(maker.to_string())));
    }

    fn refuse_open(&mut self, notice: Osd) {
        self.end_countdown_cancelled("a file failed to open");
        self.loading = false;
        self.speech_open_refused();
        self.osd(notice);
        self.after_media_change();
        if self.has_media {
            self.show_controls();
        }
    }

    fn on_error(&mut self, msg: &str, notice: Key) {
        self.leave_photo_edit();
        self.cancel_subtitle_sync(false);
        self.subtitle_sync.prefs = Default::default();
        self.record_recent_progress();
        log::warn!("playback error: {msg}");
        self.series_file_gone("the file failed or was closed");
        self.speech_closed();
        self.intro_closed();
        self.video_fit_pending = None;
        self.has_media = false;
        self.loading = false;
        self.info = None;
        self.last_subtitle_track = None;
        self.last_secondary_subtitle_track = None;
        self.ab_loop = AbLoop::Off;
        if self.playlist_open || self.info_panel_open() || self.gear_open {
            self.close_settings();
        }
        // The shortcuts of a 3D model do not fit the empty window.
        if self.shortcuts_open
            && self.profile.keys == lanterna_core::media::profile::KeyScope::Model
        {
            self.close_settings();
        }
        self.file_prefs = lanterna_core::FilePrefs::default();
        self.log_colors = Default::default();
        self.profile = MediaProfile::default();
        if self.win.is_compact() {
            self.clear_cover();
            self.set_layout(WindowLayout::Full, None);
            if !self.win.fullscreen
                && window::normal(self.hwnd)
                && let Some(g) = &self.settings.window
            {
                // SAFETY: restoring the framed placement of our own window.
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        g.x,
                        g.y,
                        g.width as i32,
                        g.height as i32,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                }
            }
        }
        self.sync_bar_set();
        self.sync_model_mode(false);
        self.projection = Projection::flat();
        self.end_look(false);
        self.cancel_view_motion();
        self.sync_orient();
        self.folder = self.engine.folder_position();
        self.title.clear();
        self.st = PlaybackState {
            volume: self.st.volume,
            muted: self.st.muted,
            speed: 1.0,
            ..PlaybackState::default()
        };
        self.set_window_title();
        self.osd(Osd::error(notice));
        self.after_media_change();
        self.check_remembered_device();
        if !self.opts.measure {
            self.trigger_update_tasks(false);
            if !self.update_checked {
                // SAFETY: plain timer call on our own window.
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_UPDATE, 10_000, None);
                }
            }
        }
    }

    /// Re-evaluates everything that depends on whether a file is loaded.
    fn after_media_change(&mut self) {
        let empty = self.empty_visible();
        if empty {
            self.refresh_recent();
            self.sync_recent_view();
        }
        if !self.controls_wanted() {
            self.hide_controls();
            self.show_cursor();
        }
        let title = self.title.clone();
        self.with_ui(|ui| {
            ui.set_empty_visible(empty)?;
            ui.set_title(&title)
        });
        self.dirty_empty = true;
        self.sync_bar();
        self.sync_integrations();
    }
}

/// What to tell about an Insta360 file that just loaded: it plays as its low-resolution preview, or
/// the other half of the recording is not on disk.
fn insta360_notice(info: &MediaInfo) -> Option<Osd> {
    if info.insta360_preview {
        return Some(Osd::warning(Key::OsdInsta360Preview));
    }
    if !info.insta360_missing_twin {
        return info
            .insta360_missing_lens
            .then(|| Osd::warning(Key::OsdInsta360MissingLens));
    }
    // The other file of the pair: missing, or there but unusable.
    let twin = lanterna_core::video360::insta360::twin_of(Path::new(&info.path))?;
    let name = twin.file_name()?.to_string_lossy().into_owned();
    Some(Osd::warning(Osd::Message(strings::text_with(
        Key::OsdInsta360MissingTwin,
        &[("file", &name)],
    ))))
}

#[cfg(test)]
mod tests;
