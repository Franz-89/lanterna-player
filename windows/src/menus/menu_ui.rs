//! The context menu on the application side: building its state, anchoring it and running the
//! chosen action.

use lanterna_core::panels::transcript::Part;
use lanterna_core::transcript::controller::Input;
use lanterna_core::{Track, TrackKind};
use windows::Win32::Foundation::{LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{EndMenu, PostMessageW};

use crate::app::{App, WM_FILE_PICKED, WM_MENU_REQUEST};
use crate::controls::osd::Osd;

use crate::dialogs::{self, PickKind};
use crate::draw::widgets::WidgetId;
use crate::empty_state::empty::recent_name;
use crate::input::Command;
use crate::menus::menu::{
    self, Action, Anchor, ChapterItem, Entry, MenuFacts, MenuKind, MenuState, RecentItem, TrackItem,
};
use crate::platform::util::Rect;
use crate::strings;
use crate::window;
use std::time::Instant;

/// True when `tracks` holds a track of this kind with this id.
fn track_listed(tracks: &[Track], kind: TrackKind, id: i64) -> bool {
    tracks.iter().any(|t| t.kind == kind && t.id == id)
}

/// Computes the client-pixel anchor point `(x, y)` above the whole bar and the whole-bar
/// exclusion rectangle so `TrackPopupMenuEx` with `TPM_BOTTOMALIGN` never overlaps the progress row.
pub(crate) fn bar_menu_anchor_rect(
    bar: Rect,
    widget: Rect,
    scale: f32,
    align_right: bool,
) -> (i32, i32, Rect) {
    let x = if align_right {
        bar.x + widget.right() * scale
    } else {
        bar.x + widget.x * scale
    };
    (x.round() as i32, bar.y.round() as i32, bar)
}

impl App {
    fn post_menu_request(&mut self, anchor: Anchor) {
        self.pending_menu = Some(anchor);
        self.show_cursor();
        // SAFETY: posting to our own window; the menu runs from the message loop, outside any borrow.
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_MENU_REQUEST, WPARAM(0), LPARAM(0));
        }
    }

    /// Menu at a screen position (right click).
    pub fn request_menu_at(&mut self, screen: (i32, i32)) {
        if self.gear_open {
            self.close_settings();
        }
        self.post_menu_request(Anchor {
            x: screen.0,
            y: screen.1,
            avoid: None,
            align_right: false,
            kind: MenuKind::Context,
        });
    }

    /// A choice of the transcript panel, above its button.
    pub(crate) fn request_panel_menu(&mut self, part: Part, kind: MenuKind) {
        let Some(r) = self.ui.as_ref().and_then(|u| u.transcript_part_px(part)) else {
            return;
        };
        let mut tl = POINT {
            x: r.x.round() as i32,
            y: r.y.round() as i32,
        };
        let mut br = POINT {
            x: r.right().round() as i32,
            y: r.bottom().round() as i32,
        };
        // SAFETY: valid points for the conversion.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut tl);
            let _ = ClientToScreen(self.hwnd, &mut br);
        }
        self.post_menu_request(Anchor {
            x: tl.x,
            y: tl.y,
            avoid: Some(RECT {
                left: tl.x,
                top: tl.y,
                right: br.x,
                bottom: br.y,
            }),
            align_right: false,
            kind,
        });
    }

    /// Takes a menu of the transcript panel off the screen, or out of the queue.
    pub(crate) fn close_panel_menu(&mut self) {
        if self.pending_menu.is_some_and(|a| a.kind.of_panel()) {
            self.pending_menu = None;
        }
        if std::mem::take(&mut self.transcript.menu_open) {
            // SAFETY: ends the menu of this thread, the only one that shows menus.
            unsafe {
                let _ = EndMenu();
            }
        }
    }

    /// Menu opening above the whole bar, horizontally aligned to `id`.
    pub(crate) fn request_menu_from_button(&mut self, id: WidgetId) {
        let Some(ui) = self.ui.as_ref() else { return };
        let Some(w) = ui.bar.widget(id) else { return };
        let bar = ui.bar_rect_px();
        let (kind, align_right) = match id {
            WidgetId::Cast => (MenuKind::Cast, true),
            _ => (MenuKind::Context, true),
        };
        let (ax, ay, excl) = bar_menu_anchor_rect(bar, w.rect, self.scale, align_right);
        let mut anchor_pt = POINT { x: ax, y: ay };
        let mut tl = POINT {
            x: excl.x.round() as i32,
            y: excl.y.round() as i32,
        };
        let mut br = POINT {
            x: excl.right().round() as i32,
            y: excl.bottom().round() as i32,
        };
        // SAFETY: valid points for the conversion.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut anchor_pt);
            let _ = ClientToScreen(self.hwnd, &mut tl);
            let _ = ClientToScreen(self.hwnd, &mut br);
        }
        let avoid = RECT {
            left: tl.x,
            top: tl.y,
            right: br.x,
            bottom: br.y,
        };
        self.post_menu_request(Anchor {
            x: anchor_pt.x,
            y: anchor_pt.y,
            avoid: Some(avoid),
            align_right,
            kind,
        });
    }

    /// Menu from the keyboard (menu key, Shift+F10): at the middle of the window.
    pub(crate) fn request_menu_at_keyboard_spot(&mut self) {
        let (w, h) = self.client();
        let mut p = POINT { x: w / 2, y: h / 2 };
        // SAFETY: valid point for the conversion.
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut p);
        }
        self.request_menu_at((p.x, p.y));
    }

    pub(crate) fn track_items(&self, kind: TrackKind) -> Vec<TrackItem> {
        let Some(info) = self.info.as_ref() else {
            return Vec::new();
        };
        info.tracks
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| TrackItem {
                id: t.id,
                label: strings::track_label(t.title.as_deref(), t.lang.as_deref(), t.id),
            })
            .collect()
    }

    fn track_for_notice(&self, kind: TrackKind, id: i64) -> Option<Track> {
        self.info
            .as_ref()?
            .tracks
            .iter()
            .find(|t| t.kind == kind && t.id == id)
            .cloned()
    }

    fn chapter_menu_items(&self) -> Vec<ChapterItem> {
        self.info.as_ref().map_or_else(Vec::new, |info| {
            info.chapters
                .iter()
                .map(|c| ChapterItem {
                    title: c.title.clone(),
                    start: c.start,
                })
                .collect()
        })
    }

    /// What decides which entries can be used.
    fn menu_facts(&self) -> MenuFacts {
        let tracks = self.info.as_ref().map_or(&[][..], |info| &info.tracks);
        MenuFacts {
            has_media: self.has_media,
            loading: self.loading,
            profile: self.profile_now(),
            is_360: self.is_360(),
            can_level: self.projection.can_level(),
            pip: self.win.is_pip(),
            casting: self.cast_active(),
            transcript_open: self.win.panel_height.is_some(),
            // Windows offers to cast an address too, so nothing here depends on it.
            address: false,
            playlist_count: self.folder.map_or(0, |(_, count)| count),
            has_previous: self.can_step_file(false),
            has_next: self.can_step_file(true),
            slideshow: self.st.slideshow,
            can_motion: self.motion_offered(),
            model: self.model_state(),
            can_repeat_ab: self.can_repeat_ab(),
            chapter_count: self.info.as_ref().map_or(0, |info| info.chapters.len()),
            audio_count: tracks.iter().filter(|t| t.kind == TrackKind::Audio).count(),
            passthrough: self.passthrough_active(),
            muted: self.st.muted,
            convert: lanterna_core::convert::available(),
        }
    }

    /// The part of the state the gear panel shows; it is read at every state report while the panel is open.
    pub(crate) fn gear_menu_state(&self) -> MenuState {
        MenuState {
            facts: self.menu_facts(),
            audio: self.track_items(TrackKind::Audio),
            audio_current: self.st.audio_track,
            subtitles: self.track_items(TrackKind::Subtitle),
            subtitle_current: self.st.subtitle_track,
            secondary: self.secondary_menu_state(),
            speed: self.st.speed,
            projection: self.proj_choice,
            rotation: self.file_prefs.rotation.unwrap_or_default(),
            sleep: self.sleep_menu_state(),
            slideshow_interval_secs: self.settings.slideshow_interval_secs,
            chapters: self.chapter_menu_items(),
            chapter_current: self.current_chapter_index(self.playback_view().position),
            ..MenuState::default()
        }
    }

    pub(crate) fn menu_state(&self) -> MenuState {
        MenuState {
            audio_delay: self.file_prefs.audio_delay.unwrap_or_default(),
            subtitle_delay: self.file_prefs.sub_delay.unwrap_or_default(),
            subtitle_sync: self.subtitle_sync_menu_state(),
            motion: self.st.motion,
            image_view: self.image_view_state(),
            aspect: self.aspect,
            level_horizon: self.settings.level_horizon,
            topmost: self.topmost,
            remote_on: self.remote.control.is_some(),
            cast: self.cast_menu_state(),
            sub_style: self.sub_style_menu_state(),
            log_colors: self.log_colors.clone(),
            subtitle_size: self.settings.subtitle_scale,
            subtitle_background: self.settings.subtitle_background,
            repeat: self.repeat,
            ab_loop: self.ab_loop,
            shuffled: self.shuffled,
            fill_screen: self.fill_screen,
            audio_devices: self.audio_devices(),
            audio_device: self
                .settings
                .audio_device
                .clone()
                .filter(|name| name != "auto"),
            clearer_dialogue: self.settings.clearer_dialogue,
            recent: self
                .recent
                .entries
                .iter()
                .map(|entry| RecentItem {
                    path: entry.path.clone(),
                    title: recent_name(&entry.path),
                })
                .collect(),
            remember_recent: self.settings.remember_recent,
            speech: self.speech_menu_state(),
            translate: self.translate_menu_state(),
            intro: self.intro_menu_state(),
            ..self.gear_menu_state()
        }
    }

    /// Hands the pending menu to the window procedure, which runs it outside the state borrow.
    pub fn take_menu(&mut self) -> Option<(Vec<Entry>, Anchor)> {
        self.menu_open = false;
        let anchor = self.pending_menu?;
        if self.shutting_down {
            self.pending_menu = None;
            return None;
        }
        if anchor.kind == MenuKind::Context {
            self.refresh_recent();
            self.check_remembered_device();
        }
        let anchor = self.pending_menu.take()?;
        let entries = match anchor.kind {
            MenuKind::Cast => menu::build_cast(&self.cast_menu_state()),
            MenuKind::SpokenLanguage => {
                menu::build_spoken_languages(self.settings.speech_language.as_deref())
            }
            MenuKind::TranscriptLanguage => {
                let controller = self.transcript.controller();
                menu::build_transcript_languages(&controller.target(), controller.audio_language())
            }
            MenuKind::Context => {
                self.search_before_menu(false);
                self.subtitle_sync.menu_file = self.info.as_ref().map(|info| info.loaded_at);
                menu::build(&self.menu_state())
            }
        };
        if entries.is_empty() {
            return None;
        }
        self.menu_open = true;
        self.transcript.menu_open = anchor.kind.of_panel();
        Some((entries, anchor))
    }

    pub fn menu_closed(&mut self, action: Option<Action>) {
        self.menu_open = false;
        self.transcript.menu_open = false;
        self.sync_volume_expand();
        self.sync_bar_tooltip();
        self.activity();
        if let Some(a) = action {
            self.on_menu_action(a);
        }
        self.flush();
    }

    /// True when the current file has a track of this kind and id. The menu runs a modal loop in which the
    /// playlist can move on, so an id picked from the menu may belong to the previous file.
    fn has_track(&self, kind: TrackKind, id: i64) -> bool {
        self.info
            .as_ref()
            .is_some_and(|info| track_listed(&info.tracks, kind, id))
    }

    pub(crate) fn on_menu_action(&mut self, action: Action) {
        match action {
            Action::Audio(id) if !self.has_track(TrackKind::Audio, id) => {}
            Action::Subtitle(Some(id)) if !self.has_track(TrackKind::Subtitle, id) => {}
            Action::Audio(id) => {
                self.cancel_subtitle_sync(false);
                self.st.audio_track = Some(id);
                self.run_track_choice("audio track", move |p| p.select_audio(id));
                self.cast_tracks_changed();
                self.osd(Osd::AudioTrack(self.track_for_notice(TrackKind::Audio, id)));
            }
            Action::Subtitle(id) => {
                let track = id.and_then(|id| self.track_for_notice(TrackKind::Subtitle, id));
                self.set_subtitle_track(track);
            }
            Action::Chapter(index) => {
                // The file can change while the menu is open: only a chapter of the file it was built for counts.
                let built_for = self.subtitle_sync.menu_file;
                if !self.cast_active()
                    && let Some(info) = self.info.as_ref()
                    && built_for == Some(info.loaded_at)
                    && let Some(c) = info.chapters.get(index)
                {
                    let (start, title, load) = (c.start, c.title.clone(), info.loaded_at);
                    self.recent_user_seeked();
                    self.engine
                        .run("seek chapter", move |p| p.seek_loaded_file(load, start));
                    self.scrub = None;
                    self.seek_shown = Some((start, Instant::now() + crate::theme::SEEK_SETTLE));
                    self.sync_bar();
                    self.osd(Osd::Chapter(index, title));
                }
            }
            Action::LoadSubtitles => {
                dialogs::pick_file(self.hwnd, WM_FILE_PICKED, PickKind::Subtitles)
            }
            Action::SecondarySubtitle(id) if self.subtitle_menu_is_current() => {
                self.last_secondary_subtitle_track = None;
                self.select_secondary(id);
            }
            Action::SecondaryDelay(step) if self.subtitle_menu_is_current() => {
                self.change_secondary_delay(step)
            }
            Action::SecondaryPosition(position) if self.subtitle_menu_is_current() => {
                self.change_secondary_position(position)
            }
            Action::ShowOriginalSubtitle(original)
                if self.subtitle_menu_is_current()
                    && self.secondary_menu_state().original == Some(original) =>
            {
                self.select_secondary(
                    (self.st.secondary_subtitle_track != Some(original)).then_some(original),
                );
            }
            Action::SubtitleSync if self.subtitle_menu_is_current() => self.toggle_subtitle_sync(),
            Action::UndoSubtitleSync if self.subtitle_menu_is_current() => {
                self.undo_subtitle_sync()
            }
            Action::SecondarySubtitle(_)
            | Action::SecondaryDelay(_)
            | Action::SecondaryPosition(_)
            | Action::ShowOriginalSubtitle(_)
            | Action::SubtitleSync
            | Action::UndoSubtitleSync => {}
            Action::DelayValue => {}
            Action::SubtitleDelay(ms) => self.change_delay(false, Some(ms)),
            Action::ResetSubtitleDelay => self.change_delay(false, None),
            Action::ResetAudioDelay => self.change_delay(true, None),
            Action::SubtitleSize(size) => {
                self.settings.subtitle_scale = size;
                self.commit_settings(true);
            }
            Action::ToggleSubtitleBackground => {
                self.settings.subtitle_background = !self.settings.subtitle_background;
                self.commit_settings(true);
            }
            Action::ToggleKeepSubStyle => self.toggle_keep_sub_style(),
            Action::SpeechToggle => self.speech_toggle(crate::speech::Input::ToggleGeneration),
            Action::TranslateToggle => self.speech_toggle(crate::speech::Input::ToggleTranslation),
            Action::ToggleTranscript => self.toggle_audio_panel(),
            Action::SpokenLanguage(language) => self.speech_set_language(language),
            Action::TranscriptLanguage(code) => self.transcript_ask(Input::Translate(code)),
            Action::Repeat(mode) => self.set_repeat(mode),
            Action::PreviousFile => self.execute(Command::PreviousFile),
            Action::NextFile => self.execute(Command::NextFile),
            Action::ToggleSlideshow => self.execute(Command::ToggleSlideshow),
            Action::ToggleMotion => self.execute(Command::ToggleMotion),
            Action::SlideshowInterval(secs) => {
                if self.settings.slideshow_interval_secs != secs {
                    self.settings.slideshow_interval_secs = secs;
                    self.commit_settings(true);
                }
            }
            Action::ImageFit => self.reset_image_view(),
            Action::ImageActualSize => self.set_image_actual_size(),
            Action::ImageZoomIn => self.zoom_image_by_key(1),
            Action::ImageZoomOut => self.zoom_image_by_key(-1),
            Action::SleepSetting(setting) => self.set_sleep_timer(setting),
            Action::SleepAction(action) => self.set_sleep_action(action),
            Action::MarkIntroStart => self.mark_intro_start(),
            Action::MarkIntroEnd => self.mark_intro_end(),
            Action::ClearIntro => self.clear_intro(),
            Action::RepeatAb => self.execute(Command::RepeatAb),
            Action::ToggleShuffle => self.toggle_shuffle(),
            Action::OpenPlaylist => self.open_playlist(),
            Action::OutputDevice(name) => self.set_audio_device(name),
            Action::ToggleClearerDialogue => self.toggle_clearer_dialogue(),
            Action::Speed(v) => self.set_speed(v),
            Action::Aspect(a) if self.profile.aspect => {
                self.aspect = a;
                let ratio = a.ratio();
                self.engine
                    .run("aspect ratio", move |p| p.set_aspect_override(ratio));
                if self.win.is_pip() {
                    crate::pip::window::refit_pip(self.hwnd, self.display_aspect());
                }
                self.osd(Osd::Aspect(a));
            }
            Action::Aspect(_) => {}
            Action::ToggleFillScreen => self.execute(Command::ToggleFillScreen),
            Action::Rotate(degrees) => self.rotate_video(degrees),
            Action::LogColors(choice) => self.set_log_colors(choice),
            Action::LoadLut => {
                self.lut_target = self.info.as_ref().map(|info| info.loaded_at);
                dialogs::pick_file(self.hwnd, WM_FILE_PICKED, PickKind::Lut)
            }
            Action::Projection(choice) => self.set_projection_choice(choice),
            Action::ResetView => self.execute(Command::ResetView),
            Action::ToggleLevelHorizon => {
                self.settings.level_horizon = !self.settings.level_horizon;
                self.commit_settings(true);
            }
            Action::ToggleTopmost => {
                self.topmost = !self.topmost;
                window::set_topmost(self.hwnd, self.topmost);
            }
            Action::TogglePip => self.execute(Command::TogglePip),
            Action::OpenFile => self.execute(Command::OpenFile),
            Action::OpenAddress => self.execute(Command::OpenAddress),
            Action::ShowStatistics => self.execute(Command::ShowStatistics),
            Action::ShowImageInfo => self.execute(Command::ShowImageInfo),
            Action::EditPicture => self.execute(Command::EditPicture),
            Action::ModelResetView => self.execute(Command::ModelResetView),
            Action::ToggleTurntable => self.execute(Command::ToggleTurntable),
            Action::ToggleWireframe => self.execute(Command::ToggleWireframe),
            Action::ToggleModelLayer(layer) => self.execute(Command::ToggleModelLayer(layer)),
            Action::PhoneRemote => self.open_phone_remote(),
            Action::VolumePassthrough => {}
            Action::OpenRecent(path) if self.settings.remember_recent => self.open_path(path),
            Action::OpenRecent(_) => {}
            Action::ClearRecent => self.clear_recent(),
            Action::Convert => self.open_convert(),
            Action::OpenSettings => self.execute(Command::OpenSettings),
            Action::Screenshot => self.execute(Command::Screenshot),
            Action::OpenAbout => self.open_about(),
            Action::CastTo(_) | Action::CastStop | Action::CastSearch => {
                self.cast_menu_action(action)
            }
        }
    }
}

#[cfg(test)]
mod tests;
