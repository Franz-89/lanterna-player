//! The playback as Swift reports it: opening, loading, track and state changes, and the settings helpers.

use super::*;

impl Shared {
    pub(super) fn settings(&self) -> lc::Settings {
        self.host.settings().into_core()
    }

    pub(super) fn update_settings(&self, settings: lc::Settings) {
        self.host.update_settings(Settings::from(settings));
    }

    pub(super) fn message(&self, message: SpeechMessage) {
        self.host.message(message, SpeechSeverity::Info);
    }

    pub(super) fn error(&self, message: SpeechMessage) {
        self.host.message(message, SpeechSeverity::Error);
    }

    pub(super) fn menu_changed(&self) {
        self.host.menu_changed();
    }

    // ----- the playback

    pub(super) fn opening(&self) {
        speech::file_changed();
        self.auto_opening();
        self.cancel_speech(false);
        self.cancel_translate_keeping_follow();
        let mut inner = lock(&self.inner);
        if let Some(track) = inner.track.as_mut() {
            track.reset_swap();
        }
        if let Some(track) = inner.t_track.as_mut() {
            track.reset_swap();
        }
    }

    pub(super) fn loaded(&self, media: SpeechMedia) {
        speech::file_changed();
        self.cancel_speech(false);
        self.cancel_translate_keeping_follow();
        {
            let mut inner = lock(&self.inner);
            let path = media.path.clone();
            if inner.track.as_ref().is_some_and(|t| t.path != path) {
                inner.language = None;
                inner.stream = None;
            }
            inner.pending = None;
            // The first audio track of a load is not a switch.
            inner.audio_id = None;
            inner.audio = None;
            inner.track = None;
            inner.local = logic::is_local_file(&path);
            let lookup = inner.run.is_none()
                && media.speech
                && logic::has_audio(&lc_tracks(&media))
                && inner.local;
            inner.check_for = lookup.then(|| path.clone());
            // The translation: the tracks of the earlier file are gone.
            if inner.t_track.as_ref().is_some_and(|t| t.path != path) {
                inner.t_target = None;
            }
            inner.t_track = None;
            inner.t_original = None;
            if inner
                .follow
                .as_ref()
                .is_some_and(|f| f.automatic || f.path != path)
            {
                inner.follow = None;
            }
            inner.media = Some(media);
        }
        self.auto_loaded();
        self.menu_changed();
        // No lookup yet: the state seen now may still be the one of the file before. The state that
        // follows the load carries its own path and audio track.
    }

    pub(super) fn state_changed(&self) {
        let st = self.player.state();
        {
            let inner = lock(&self.inner);
            if inner.run.is_some() {
                self.position.store(st.position.to_bits(), Ordering::SeqCst);
            }
            if inner.t_run.is_some() {
                self.t_position
                    .store(st.position.to_bits(), Ordering::SeqCst);
            }
        }
        let Some(aid) = st.audio_track else { return };
        // Called for every change of the playback state (several a second): the track list is copied
        // only when the audio track changed or a cache lookup waits for it.
        let (new_audio, waiting) = {
            let inner = lock(&self.inner);
            (inner.audio_id != Some(aid), inner.check_for.is_some())
        };
        if !new_audio && !waiting {
            return;
        }
        let tracks = {
            let inner = lock(&self.inner);
            inner.media.as_ref().map(lc_tracks).unwrap_or_default()
        };
        // The stream is looked up only when the audio track changes, and again while the track list
        // does not know the track yet.
        if new_audio
            && tracks
                .iter()
                .any(|t| t.id == aid && t.kind == lc::TrackKind::Audio)
        {
            let now = logic::audio_stream_index(&tracks, Some(aid));
            let (left, switched) = {
                let mut inner = lock(&self.inner);
                inner.audio_id = Some(aid);
                let left = inner.audio;
                if let Some(now) = now {
                    inner.audio = Some(now);
                }
                (left, now)
            };
            if let (Some(left), Some(now)) = (left, switched)
                && left != now
            {
                self.audio_switched(left, now);
                return;
            }
        }
        // A pending cache lookup starts once the audio track is known.
        let (check, current) = {
            let inner = lock(&self.inner);
            let current = inner
                .media
                .as_ref()
                .is_some_and(|m| st.path.as_deref() == Some(m.path.as_str()));
            (inner.check_for.is_some(), current)
        };
        if check && current {
            let Some(index) = logic::audio_stream_index(&tracks, Some(aid)) else {
                return;
            };
            let path = {
                let mut inner = lock(&self.inner);
                let Some(path) = inner.check_for.take() else {
                    return;
                };
                if inner.media.as_ref().is_none_or(|m| m.path != path) {
                    return;
                }
                path
            };
            let spoken = self.settings().speech_language;
            let file = speech::file_session();
            let (events, dirs) = (Arc::clone(&self.events), self.dirs.clone());
            let spawned = std::thread::Builder::new()
                .name("lanterna-speech-cache".into())
                .spawn(move || {
                    worker::check_cache(
                        &events,
                        &dirs,
                        Path::new(&path),
                        &path,
                        file,
                        index,
                        spoken.as_deref(),
                    );
                });
            if let Err(e) = spawned {
                log::warn!("speech: cannot look for generated subtitles: {e}");
            }
        }
    }
}
