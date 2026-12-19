//! What the generation reports: progress, the finished track and the audio track that changed.

use super::*;

impl Inner {
    /// The playback state changed: the recognizer follows the position; the generated subtitles
    /// follow another audio track when it is chosen (see [`Self::speech_audio_switched`]); a pending
    /// cache lookup starts once the audio track is known.
    pub(crate) fn speech_state(self: &Rc<Self>) {
        let st = self.controller.state();
        {
            let speech = self.speech.borrow();
            if speech.run.is_some() {
                speech
                    .position
                    .store(st.position.to_bits(), Ordering::SeqCst);
            }
        }
        // Called for every change of the playback state: the stream is looked up only when the
        // audio track changes, and again while the track list does not know the track yet.
        if let Some(aid) = st.audio_track
            && self.speech.borrow().audio_id != Some(aid)
        {
            let tracks = self.controller.tracks();
            if tracks
                .iter()
                .any(|t| t.id == aid && t.kind == TrackKind::Audio)
            {
                self.speech.borrow_mut().audio_id = Some(aid);
                // An external audio file has no stream of the file: the last one stays the one left.
                if let Some(now) = logic::audio_stream_index(&tracks, Some(aid)) {
                    let left = self.speech.borrow_mut().audio.replace(now);
                    if let Some(left) = left.filter(|l| *l != now) {
                        self.speech_audio_switched(left, now);
                    }
                }
            }
        }
        if self.speech.borrow().check_for.is_none() {
            return;
        }
        // The state of this load: it names the file, and its audio track is the one chosen for it.
        let current = st.path.is_some()
            && self
                .controller
                .media()
                .is_some_and(|i| st.path.as_deref() == Some(i.path.as_str()));
        if self.speech.borrow().check_for.is_some() && st.audio_track.is_some() && current {
            // The lookup waits for a stream of the file: an external audio file, or a track list
            // not known yet, keeps it pending.
            let Some(index) = logic::audio_stream_index(&self.controller.tracks(), st.audio_track)
            else {
                return;
            };
            let Some(path) = self.speech.borrow_mut().check_for.take() else {
                return;
            };
            let Some(info) = self.controller.media() else {
                return;
            };
            if path != info.path {
                return;
            }
            let (events, dirs) = {
                let speech = self.speech.borrow();
                (Arc::clone(&speech.events), speech.dirs.clone())
            };
            let language = self.controller.settings().speech_language;
            let file = speech::file_session();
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
                        language.as_deref(),
                    );
                });
            if let Err(e) = spawned {
                log::warn!("speech: cannot look for generated subtitles: {e}");
            }
        }
    }

    /// The viewer switched from the audio stream `left` to `now`. Generated subtitles that say what
    /// the audio said move to the new audio: the run starts again on it, which shows what is saved
    /// for that audio at once and goes on from there. Any other subtitles stay, and so does the run
    /// that makes them: nothing is stopped.
    fn speech_audio_switched(self: &Rc<Self>, left: u32, now: u32) {
        let tracks = self.controller.tracks();
        let left_language = tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio && !t.external)
            .nth(left as usize)
            .and_then(|t| t.lang.clone());
        let shown = self.controller.state().subtitle_track;
        let shown_is_generated = self.speech_track_id().is_some_and(|id| Some(id) == shown);
        let follows = {
            let speech = self.speech.borrow();
            // A run that already moved to another stream (a quick second switch) feeds the
            // generated track shown: the subtitles are those of its stream, whatever is on screen
            // until its first text arrives.
            let (stream, language) = logic::generated_source(
                speech.run.as_ref().map(|r| r.audio_index),
                speech.stream,
                speech.language.as_deref(),
            );
            logic::follows_audio(
                shown_is_generated,
                stream,
                language.as_deref(),
                left,
                left_language.as_deref(),
            )
        };
        if !follows {
            return;
        }
        let running_on_now = self
            .speech
            .borrow()
            .run
            .as_ref()
            .is_some_and(|r| r.audio_index == now);
        if running_on_now || !self.can_generate_subtitles() {
            return;
        }
        log::info!("speech: the generated subtitles follow the audio from stream {left} to {now}");
        self.speech_cancel(false);
        // What is saved for the new audio shows at once, also while the run gets its engine and
        // model ready (or when it is declined).
        let path = self.controller.media().map(|i| i.path);
        self.speech.borrow_mut().check_for = path;
        self.speech_start();
        self.speech_state();
    }

    /// Adds the generated subtitles to the file as a track, or replaces the track after it grew. mpv's own
    /// `sub-reload` drops the selection and the title of the track, so the track is removed and added again
    /// (see `Player::replace_external_subtitle`); it stays selected only if it was, and subtitles that were turned off stay off.
    /// The job does nothing when another file has been loaded by the time it runs.
    pub(crate) fn speech_show_track(
        self: &Rc<Self>,
        srt: PathBuf,
        language: Option<String>,
        stream: Option<u32>,
        select: bool,
    ) {
        let title = self.speech.borrow_mut().shown_entry(language, stream);
        let Some(info) = self.controller.media() else {
            return;
        };
        if self.controller.player().is_none() {
            return;
        }
        let path = info.path;
        let mut remove: Vec<String> = Vec::new();
        let (title, events) = {
            let mut speech = self.speech.borrow_mut();
            // Only the first time the track goes into the player is it selected for the viewer; when it grows later,
            // the choice made meanwhile (another track, or none) stays.
            let select = select
                && !speech
                    .track
                    .as_ref()
                    .is_some_and(|t| t.path == path && t.loaded.is_some());
            if let Some(track) = speech.track.as_mut().filter(|t| t.path == path) {
                track.srt = srt.clone();
                if track.adding {
                    track.reload = true;
                    return;
                }
                remove.extend(
                    track
                        .loaded
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned()),
                );
                track.adding = true;
                track.in_flight = Some(srt.clone());
            } else {
                speech.track = Some(GenTrack {
                    path: path.clone(),
                    srt: srt.clone(),
                    loaded: None,
                    in_flight: Some(srt.clone()),
                    id: None,
                    adding: true,
                    reload: false,
                });
            }
            (title, (Arc::clone(&speech.events), select))
        };
        let (events, select) = events;
        let file_session = speech::file_session();
        // On the player's command queue, after any file load queued before it, so a swap never
        // interleaves with an open or another track command.
        self.controller
            .on_player("generated subtitles", move |player| {
                if speech::file_session() != file_session {
                    return;
                }
                let file = srt.to_string_lossy().into_owned();
                remove.push(file.clone());
                let added = player.replace_external_subtitle(&remove, &file, &title, select);
                let id = added.as_ref().ok().copied().flatten();
                if let Err(e) = &added {
                    log::warn!("speech: cannot add the generated subtitles: {e}");
                }
                events.push(SpeechEvent::TrackAdded {
                    path,
                    file: file_session,
                    id,
                });
            });
    }
}
