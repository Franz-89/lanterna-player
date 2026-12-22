//! Starting, cancelling and loading the generation of subtitles for the open file.

use super::*;

impl Inner {
    pub(crate) fn speech_start(self: &Rc<Self>) {
        if !self.can_generate_subtitles() {
            return;
        }
        if self.speech_deleting_notice() {
            return;
        }
        let Some(info) = self.controller.media() else {
            return;
        };
        let st = self.controller.state();
        // The stream that plays, never another one: an external audio file cannot be recognized.
        let Some(audio_index) =
            logic::audio_stream_index(&self.controller.tracks(), st.audio_track)
        else {
            return;
        };
        let Some(ffmpeg) = crate::cast::find_ffmpeg() else {
            self.osd_error(|| i18n::text(Key::SpeechErrorFfmpeg).to_string());
            return;
        };
        let settings = self.controller.settings();
        let save_next_to_video = self.save_next_to_video(
            Path::new(&info.path),
            settings.save_subtitles_next_to_video,
            true,
        );
        let handle = Handle::new();
        let (session, config) = {
            let mut speech = self.speech.borrow_mut();
            let session = speech.next_session;
            speech.next_session += 1;
            speech
                .position
                .store(st.position.to_bits(), Ordering::SeqCst);
            let feed_run = speech.feed.started();
            let config = worker::Config {
                session,
                events: Arc::clone(&speech.events),
                media: PathBuf::from(&info.path),
                duration: info.duration,
                audio_index,
                ffmpeg,
                dirs: speech.dirs.clone(),
                choice: settings.speech_model,
                turbo_rtf: settings.speech_turbo_rtf,
                language: settings.speech_language.clone(),
                position: Arc::clone(&speech.position),
                stop: Arc::clone(&handle.stop),
                slot: Arc::clone(&handle.slot),
                save_next_to_video,
                feed: Arc::clone(&speech.feed),
                feed_run,
            };
            (session, config)
        };
        let feed_run = config.feed_run;
        if let Err(e) = worker::spawn(config) {
            log::warn!("speech: cannot start the thread: {e}");
            self.speech.borrow().feed.ended(feed_run);
            self.osd_error(|| i18n::text(Key::SpeechErrorUnknown).to_string());
            return;
        }
        self.speech.borrow_mut().run = Some(Run {
            session,
            audio_index,
            phase: Phase::Preparing,
            percent: 0,
            handle,
        });
        self.osd(
            || i18n::text(Key::OsdSpeechStarting).to_string(),
            theme::OSD_HOLD,
        );
    }

    /// Ends the run. `notice` shows that it was stopped.
    pub(crate) fn speech_cancel(self: &Rc<Self>, notice: bool) {
        let Some(run) = self.speech.borrow_mut().run.take() else {
            return;
        };
        run.handle.cancel();
        if notice {
            let key = if matches!(run.phase, Phase::Downloading(_)) {
                Key::OsdSpeechDownloadCancelled
            } else {
                Key::OsdSpeechStopped
            };
            self.osd(move || i18n::text(key).to_string(), theme::OSD_HOLD);
        }
    }

    /// A file was loaded: a run belongs to the file it started on; and generated subtitles from
    /// an earlier run are looked up once the audio track is known.
    pub(crate) fn speech_loaded(self: &Rc<Self>, info: &MediaInfo) {
        speech::file_changed();
        // A run belongs to the load it started on, a reload of the same path included.
        self.speech_cancel(false);
        {
            let mut speech = self.speech.borrow_mut();
            // A file that was just loaded has none of the tracks that were added to the one before (or to an
            // earlier load of this one): the track is added again when the next chunk arrives or the cache is found.
            if speech.track.as_ref().is_some_and(|t| t.path != info.path) {
                speech.language = None;
                speech.stream = None;
            }
            speech.pending = None;
            // The first audio track of a load is not a switch.
            speech.audio_id = None;
            speech.audio = None;
            speech.track = None;
            speech.local = logic::is_local_file(&info.path);
            // Whether the folder of the cache exists is looked at by the thread that looks for the cache, not here.
            let lookup = speech.run.is_none()
                && self.controller.persists()
                && lanterna_core::MediaProfile::for_info(info).speech
                && logic::has_audio(&info.tracks)
                && speech.local;
            speech.check_for = lookup.then(|| info.path.clone());
        }
        // No lookup yet: the playback state seen now may still be the one of the file before. The
        // state that follows the load carries its own path and audio track.
    }

    /// The lookup made for `audio_index` and `spoken` still matches the playback.
    pub(crate) fn cache_lookup_is_current(
        &self,
        path: &str,
        audio_index: u32,
        spoken: &Option<String>,
    ) -> bool {
        let st = self.controller.state();
        st.path.as_deref() == Some(path)
            && logic::audio_stream_index(&self.controller.tracks(), st.audio_track)
                == Some(audio_index)
            && self.controller.settings().speech_language == *spoken
    }

    /// A file is about to be opened: whatever was started for the one before is stale.
    /// A reload of the same path counts too, and so does an open that fails: the runs end and the
    /// track states start over, so no swap whose answer is now discarded leaves one stuck.
    pub(crate) fn speech_opening(self: &Rc<Self>) {
        speech::file_changed();
        self.auto_file_loading();
        self.speech_cancel(false);
        self.translate_cancel_keeping_follow();
        if let Some(track) = self.speech.borrow_mut().track.as_mut() {
            track.reset_swap();
        }
        self.translate_forget_swap();
    }
}
