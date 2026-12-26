//! Windows shell integrations driven by the playback state: the media transport controls (media
//! keys, "now playing"), the taskbar thumbnail buttons, and requests from other instances. They
//! start after the first frame so they never delay the start-up.

use std::path::{Path, PathBuf};
use std::time::Instant;

use lanterna_core::media::address;
use lanterna_core::media::now_playing::{self, ArtRequest, Facts, Status, Timeline};
use lanterna_core::media::profile::Artwork;

use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, SW_RESTORE, SetForegroundWindow, SetTimer, ShowWindow,
};

use crate::app::{App, TIMER_INTEGRATE};

use crate::app::single;
use crate::controls::thumb::ThumbWorker;
use crate::input::Command;
use crate::media_session::smtc::{MediaKey, Smtc};
use crate::platform::sleep_guard::{Hold, SleepGuard, hold_for_profile};
use crate::platform::taskbar::{self, Taskbar, ThumbState};
use crate::window;

#[derive(Default)]
pub struct Integrations {
    smtc: Option<Smtc>,
    taskbar: Option<Taskbar>,
    /// Keeps the PC (and, for video, the screen) awake while a file plays.
    sleep: Option<SleepGuard>,
    started: bool,
    button_created: bool,
    iconic_preview: bool,
    title_sent: Option<String>,
    /// When the position and length of the open file are sent again.
    timeline: Timeline,
    /// The file the controls describe (`loaded_at` of its info); `None` while nothing is open.
    file: Option<Instant>,
    /// The picture of the open file was asked for: once, also when its length still changes.
    art_asked: bool,
    /// Names the last request for a picture; one that comes back with another number is for an older file.
    art_generation: u64,
}

impl App {
    pub(crate) fn invalidate_audio_metadata(&mut self) {
        self.integrations.title_sent = None;
        self.integrations.timeline.reset();
    }

    pub(crate) fn sync_smtc_cover(&self) {
        if let Some(smtc) = &self.integrations.smtc {
            smtc.set_thumbnail(self.cover.as_ref().map(|cover| cover.path.as_path()));
        }
    }

    pub fn on_smtc_thumbnail_ready(&self) {
        if let Some(smtc) = &self.integrations.smtc {
            smtc.on_thumbnail_ready();
        }
    }

    pub(crate) fn schedule_integrations(&mut self, delay_ms: u32) {
        if self.integrations.started {
            return;
        }
        // SAFETY: plain timer call on our own window.
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_INTEGRATE, delay_ms, None);
        }
    }

    pub fn on_integrate_timer(&mut self) {
        // SAFETY: plain timer call.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                Some(self.hwnd),
                TIMER_INTEGRATE,
            );
        }
        if self.integrations.started || self.shutting_down {
            return;
        }
        self.integrations.started = true;
        match Smtc::new(self.hwnd) {
            Ok(s) => self.integrations.smtc = Some(s),
            Err(e) => log::warn!("media transport controls unavailable: {e}"),
        }
        self.create_taskbar();
        self.sync_integrations();
    }

    /// The shell created the taskbar button of our window.
    pub fn on_taskbar_button_created(&mut self) {
        self.integrations.button_created = true;
        if self.integrations.started {
            // A new taskbar button (Explorer restarted) has no thumbnail buttons: build the whole
            // toolbar again instead of reusing the one registered for the old button.
            self.integrations.taskbar = None;
            self.create_taskbar();
            self.sync_integrations();
        }
    }

    fn create_taskbar(&mut self) {
        if self.integrations.taskbar.is_some() || !self.integrations.button_created {
            return;
        }
        match Taskbar::new(self.hwnd, window::dpi_of(self.hwnd)) {
            Ok(t) => self.integrations.taskbar = Some(t),
            Err(e) => log::warn!("taskbar buttons unavailable: {e}"),
        }
    }

    /// The taskbar buttons get icons of the size of the monitor the window is on.
    pub(crate) fn taskbar_dpi_changed(&mut self, dpi: u32) {
        if let Some(taskbar) = self.integrations.taskbar.as_mut() {
            taskbar.set_dpi(dpi);
        }
    }

    pub(crate) fn media_preview_allowed(&self) -> bool {
        self.info.as_ref().is_none_or(|info| {
            lanterna_core::media::address::parse(&info.path).is_err()
                || (self.st.address_preview && self.st.path.as_ref() == Some(&info.path))
        })
    }

    /// What the playback wants kept awake.
    fn wanted_hold(&self) -> Option<Hold> {
        hold_for_profile(
            self.has_media,
            self.profile,
            self.st.paused,
            self.st.eof_reached,
            self.st.picture_in_motion(),
        )
    }

    /// Whether a picture moves in the window or a file is cast to a TV.
    pub(crate) fn plays_video(&self) -> bool {
        self.cast.mode.is_casting() || self.wanted_hold() == Some(Hold::Display)
    }

    /// Mirrors the playback state to the shell. Cheap when nothing changed.
    pub(crate) fn sync_integrations(&mut self) {
        self.convert_playing();
        let iconic = !self.media_preview_allowed();
        if self.integrations.iconic_preview != iconic {
            taskbar::set_iconic_preview(self.hwnd, iconic);
            self.integrations.iconic_preview = iconic;
        }
        if !self.integrations.started {
            return;
        }
        let (can_previous, can_next) = (self.can_step_file(false), self.can_step_file(true));
        let facts = Facts {
            has_media: self.has_media,
            profile: self.profile,
            paused: self.st.paused,
            ended: self.st.eof_reached,
            position: self.st.position,
            duration: self.st.duration,
            speed: self.st.speed,
            can_previous,
            can_next,
        };
        let controls = facts.controls();
        let playing = controls.status == Status::Playing;
        let want = self.wanted_hold();
        if self.integrations.sleep.as_ref().map(SleepGuard::hold) != want {
            self.integrations.sleep = want.map(SleepGuard::new);
        }
        if let Some(t) = self.integrations.taskbar.as_mut() {
            t.update(ThumbState {
                playing,
                has_media: self.has_media && self.profile.play_pause,
                can_previous,
                can_next,
            });
            t.set_progress(taskbar::progress_for(
                self.has_media && self.profile.timeline,
                self.st.paused,
                self.st.eof_reached,
                self.st.position,
                if iconic || !self.profile.timeline {
                    0.0
                } else {
                    self.st.duration
                },
            ));
        }
        self.begin_file_if_new();
        self.request_media_art();
        let Some(smtc) = self.integrations.smtc.as_mut() else {
            return;
        };
        smtc.set_status(controls.status);
        smtc.set_can_play(controls.can_play);
        smtc.set_rate(self.st.speed);
        smtc.set_neighbours(controls.can_previous, controls.can_next);
        if self.integrations.title_sent.as_deref() != Some(self.title.as_str())
            && let Some(info) = &self.info
        {
            smtc.set_metadata(
                self.profile.session,
                &self.title,
                now_playing::clean_tag(info.artist.as_deref()).as_deref(),
                now_playing::clean_tag(info.album.as_deref()).as_deref(),
            );
            self.integrations.title_sent = Some(self.title.clone());
            if let Some(cover) = &self.cover {
                smtc.set_thumbnail(Some(&cover.path));
            }
        }
        let timeline = &mut self.integrations.timeline;
        if !self.has_media {
            if timeline.is_sent() {
                smtc.set_timeline(0.0, 0.0);
                timeline.reset();
            }
            return;
        }
        if timeline.due(Instant::now(), &facts) {
            if !self.profile.timeline {
                // A picture has no time: nothing of the previous file stays.
                smtc.set_timeline(0.0, 0.0);
            } else if self.st.duration > 0.0 {
                smtc.set_timeline(self.st.position, self.st.duration);
            }
        }
    }

    /// Another file is open: what was sent for the previous one is forgotten, and its picture goes.
    fn begin_file_if_new(&mut self) {
        let file = self.info.as_ref().map(|info| info.loaded_at);
        if self.integrations.file == file {
            return;
        }
        self.integrations.file = file;
        self.integrations.title_sent = None;
        self.integrations.timeline.reset();
        self.integrations.art_asked = false;
        self.integrations.art_generation += 1;
        // A cover is applied by its own path (`sync_smtc_cover`) and wins for music.
        if self.profile.artwork != Artwork::Cover
            && let Some(smtc) = &self.integrations.smtc
        {
            smtc.set_thumbnail(None);
        }
    }

    /// Asks for the picture of a video or a 3D model: made by the thumbnail worker, off the UI thread.
    fn request_media_art(&mut self) {
        if self.integrations.art_asked || self.integrations.smtc.is_none() {
            return;
        }
        let Some(info) = &self.info else {
            return;
        };
        let known = self.st.path.as_ref() == Some(&info.path) && self.st.duration > 0.0;
        let request = now_playing::art_request(
            &self.profile,
            if known {
                self.st.duration
            } else {
                info.duration
            },
            info.video_width > 0 && info.video_height > 0,
            address::from_path(Path::new(&info.path)).is_some(),
            self.media_preview_allowed(),
        );
        let Some(ArtRequest::Frame { secs }) = request else {
            return;
        };
        let path = PathBuf::from(&info.path);
        self.integrations.art_asked = true;
        self.integrations.art_generation += 1;
        let generation = self.integrations.art_generation;
        self.thumb_worker().request_art(generation, path, secs);
    }

    /// The thumbnail worker finished a picture for the media controls.
    pub(crate) fn on_media_art_ready(&mut self) {
        let Some((generation, picture)) = self.thumbs.as_ref().and_then(ThumbWorker::take_art)
        else {
            return;
        };
        if generation == self.integrations.art_generation
            && self.profile.artwork != Artwork::Cover
            && let Some(smtc) = &self.integrations.smtc
        {
            smtc.set_thumbnail(Some(&picture));
        }
    }

    /// A button of the taskbar thumbnail toolbar was clicked.
    pub fn on_thumb_button(&mut self, id: u32) {
        match id {
            taskbar::BUTTON_PREVIOUS => self.execute(Command::PreviousFile),
            taskbar::BUTTON_PLAY_PAUSE => self.execute(Command::TogglePause),
            taskbar::BUTTON_NEXT => self.execute(Command::NextFile),
            _ => {}
        }
        self.flush();
    }

    /// A media key or the "now playing" flyout asked for something.
    pub fn on_media_key(&mut self, key: MediaKey) {
        if !self.has_media || self.cast_media_key(key) {
            return;
        }
        match key {
            MediaKey::Play if self.profile.play_pause => {
                self.engine.run("play", |p| p.set_paused(false))
            }
            MediaKey::Pause if self.profile.play_pause => {
                self.engine.run("pause", |p| p.set_paused(true))
            }
            MediaKey::Stop if self.profile.play_pause => {
                self.engine.run("stop", |p| p.set_paused(true))
            }
            MediaKey::Next => self.execute(Command::NextFile),
            MediaKey::Previous => self.execute(Command::PreviousFile),
            MediaKey::Seek(secs) if self.profile.timeline => {
                self.engine
                    .run_keyed("seek", move |p| p.seek_absolute(secs));
            }
            MediaKey::Play | MediaKey::Pause | MediaKey::Stop | MediaKey::Seek(_) => {}
        }
        self.flush();
    }

    /// Another instance handed over a selection (or only asked us to come forward).
    pub fn on_external_requests(&mut self) {
        let requests = single::take_pending();
        if requests.is_empty() {
            return;
        }
        // SAFETY: plain window calls on our own window; the other process allowed the foreground change.
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
        // Explorer sends one request per selected file: the engine joins those that arrive together.
        for request in requests.into_iter().filter(|r| !r.files.is_empty()) {
            self.open_external_paths(request.files);
        }
        self.activity();
        self.flush();
    }
}
