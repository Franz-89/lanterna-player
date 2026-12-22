//! Subtitle generation: starting and cancelling a run, and showing the generated track.

use super::*;

impl Shared {
    // ----- generation

    /// Subtitles can be generated for the loaded file: a local video with an audio stream of its own.
    pub(super) fn can_generate(&self) -> bool {
        if self.host.cast_active() || catalog::whisper_runtime().is_none() {
            return false;
        }
        let st = self.player.state();
        let inner = lock(&self.inner);
        let Some(media) = inner.media.as_ref() else {
            return false;
        };
        media.speech
            && media.duration > 0.0
            && inner.local
            && logic::audio_stream_index(&lc_tracks(media), st.audio_track).is_some()
    }

    pub(super) fn menu_state(&self) -> SpeechMenuState {
        let settings = self.settings();
        let target = logic::translation_target(
            &settings.subtitle_languages,
            &self.host.interface_language(),
        );
        let can_generate = self.can_generate();
        let cast = self.host.cast_active();
        let (selected, spoken) = self.translation_inputs();
        let inner = lock(&self.inner);
        let run = match inner.run.as_ref() {
            None => SpeechRunMenu::Idle,
            Some(r) => match r.phase {
                Phase::Downloading(_) => SpeechRunMenu::Downloading {
                    percent: r.percent.into(),
                },
                _ => SpeechRunMenu::Generating {
                    percent: r.percent.into(),
                },
            },
        };
        let translate_run = match inner.t_run.as_ref() {
            None => TranslateRunMenu::Idle,
            Some(r) if r.phase == TPhase::Downloading => TranslateRunMenu::Downloading {
                percent: r.percent.into(),
            },
            Some(r) => TranslateRunMenu::Translating {
                percent: r.percent.into(),
            },
        };
        let has_media = inner.media.is_some();
        drop(inner);
        let translate = if cast || !has_media {
            TranslateAvail::NoSubtitle
        } else {
            logic::translate_avail(selected.as_ref(), spoken.as_deref(), &target)
        };
        SpeechMenuState {
            run,
            language: settings.speech_language,
            can_generate,
            translate_run,
            translate_target: target,
            translate: translate.into(),
        }
    }

    pub(super) fn speech_start(&self) {
        if !self.can_generate() {
            return;
        }
        if self.deleting_notice() {
            return;
        }
        let st = self.player.state();
        let (path, duration, audio_index) = {
            let inner = lock(&self.inner);
            let Some(media) = inner.media.as_ref() else {
                return;
            };
            // The stream that plays, never another one: an external audio file cannot be recognized.
            let Some(index) = logic::audio_stream_index(&lc_tracks(media), st.audio_track) else {
                return;
            };
            (media.path.clone(), media.duration, index)
        };
        let Some(ffmpeg) = self.ffmpeg.clone().filter(|p| p.is_file()) else {
            self.error(SpeechMessage::MissingFfmpeg);
            return;
        };
        let settings = self.settings();
        let handle = Handle::new();
        let (session, config) = {
            let mut inner = lock(&self.inner);
            let session = inner.next_session;
            inner.next_session += 1;
            self.position.store(st.position.to_bits(), Ordering::SeqCst);
            let feed_run = self.feed.started();
            (
                session,
                worker::Config {
                    session,
                    events: Arc::clone(&self.events),
                    media: PathBuf::from(&path),
                    duration,
                    audio_index,
                    ffmpeg,
                    dirs: self.dirs.clone(),
                    choice: settings.speech_model,
                    turbo_rtf: settings.speech_turbo_rtf,
                    language: settings.speech_language.clone(),
                    position: Arc::clone(&self.position),
                    stop: Arc::clone(&handle.stop),
                    slot: Arc::clone(&handle.slot),
                    save_next_to_video: settings.save_subtitles_next_to_video,
                    feed: Arc::clone(&self.feed),
                    feed_run,
                },
            )
        };
        let feed_run = config.feed_run;
        // Registered before the thread starts: the first event of a quick run finds its session.
        lock(&self.inner).run = Some(Run {
            session,
            audio_index,
            phase: Phase::Preparing,
            percent: 0,
            handle,
        });
        if let Err(e) = worker::spawn(config) {
            log::warn!("speech: cannot start the thread: {e}");
            lock(&self.inner).run = None;
            self.feed.ended(feed_run);
            self.error(SpeechMessage::Failed {
                fail: SpeechFail::Unknown,
            });
            return;
        }
        self.message(SpeechMessage::Starting);
        self.menu_changed();
    }

    /// Ends the run. `notice` shows that it was stopped.
    pub(super) fn cancel_speech(&self, notice: bool) {
        let Some(run) = lock(&self.inner).run.take() else {
            return;
        };
        run.handle.cancel();
        if notice {
            let message = if matches!(run.phase, Phase::Downloading(_)) {
                SpeechMessage::DownloadCancelled
            } else {
                SpeechMessage::Stopped
            };
            self.message(message);
        }
        self.menu_changed();
    }

    pub(super) fn run_is(&self, session: u64) -> bool {
        lock(&self.inner)
            .run
            .as_ref()
            .is_some_and(|r| r.session == session)
    }

    pub(super) fn deleting_notice(&self) -> bool {
        if !lock(&self.inner).deleting {
            return false;
        }
        self.host
            .message(SpeechMessage::DeleteBusy, SpeechSeverity::Warning);
        true
    }

    /// The viewer switched from the audio stream `left` to `now`. Generated subtitles that say what
    /// the audio said move to the new audio: the run starts again on it. Any other subtitles stay,
    /// and so does the run that makes them.
    pub(super) fn audio_switched(&self, left: u32, now: u32) {
        let st = self.player.state();
        let (follows, running_on_now) = {
            let inner = lock(&self.inner);
            let Some(media) = inner.media.as_ref() else {
                return;
            };
            let left_language = media
                .tracks
                .iter()
                .filter(|t| t.kind == crate::TrackKind::Audio && !t.external)
                .nth(left as usize)
                .and_then(|t| t.lang.clone());
            let shown_is_generated = inner
                .track
                .as_ref()
                .and_then(|t| t.id)
                .is_some_and(|id| Some(id) == st.subtitle_track);
            let (stream, language) = logic::generated_source(
                inner.run.as_ref().map(|r| r.audio_index),
                inner.stream,
                inner.language.as_deref(),
            );
            (
                logic::follows_audio(
                    shown_is_generated,
                    stream,
                    language.as_deref(),
                    left,
                    left_language.as_deref(),
                ),
                inner.run.as_ref().is_some_and(|r| r.audio_index == now),
            )
        };
        if !follows || running_on_now || !self.can_generate() {
            return;
        }
        log::info!("speech: the generated subtitles follow the audio from stream {left} to {now}");
        self.cancel_speech(false);
        // What is saved for the new audio shows at once, also while the run gets its engine ready.
        {
            let mut inner = lock(&self.inner);
            inner.check_for = inner.media.as_ref().map(|m| m.path.clone());
        }
        self.speech_start();
        self.state_changed();
    }

    /// Adds the generated subtitles to the file as a track, or replaces the track after it grew.
    pub(super) fn show_track(
        &self,
        srt: PathBuf,
        language: Option<String>,
        stream: Option<u32>,
        select: bool,
    ) {
        let title = self.host.track_title(false, language.clone());
        let Some(path) = lock(&self.inner).media.as_ref().map(|m| m.path.clone()) else {
            return;
        };
        let mut remove: Vec<String> = Vec::new();
        let select = {
            let mut inner = lock(&self.inner);
            inner.pending = Some((language, stream));
            let select = select
                && !inner
                    .track
                    .as_ref()
                    .is_some_and(|t| t.path == path && t.loaded.is_some());
            if let Some(track) = inner.track.as_mut().filter(|t| t.path == path) {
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
                inner.track = Some(TrackState {
                    path: path.clone(),
                    srt: srt.clone(),
                    in_flight: Some(srt.clone()),
                    adding: true,
                    ..TrackState::default()
                });
            }
            select
        };
        self.spawn_swap(remove, srt, title, select, None, move |file, id| {
            SpeechEvent::TrackAdded { path, file, id }
        });
    }

    /// Runs a track swap on a thread of its own (one at a time) and reports the answer as an event.
    pub(super) fn spawn_swap(
        &self,
        mut remove: Vec<String>,
        srt: PathBuf,
        title: String,
        select: bool,
        takeover: Option<Arc<AtomicBool>>,
        answer: impl FnOnce(u64, Option<i64>) -> SpeechEvent + Send + 'static,
    ) {
        let Some(me) = self.me.upgrade() else {
            return;
        };
        let file_session = speech::file_session();
        // The answer is also needed when the thread cannot start: the track must not stay "adding".
        let answer = Arc::new(Mutex::new(Some(answer)));
        let thread_answer = Arc::clone(&answer);
        let spawned = std::thread::Builder::new()
            .name("lanterna-speech-swap".into())
            .spawn(move || {
                let Some(answer) = lock(&thread_answer).take() else {
                    return;
                };
                let _one_at_a_time = lock(&me.swap);
                if speech::file_session() != file_session {
                    return;
                }
                let file = srt.to_string_lossy().into_owned();
                remove.push(file.clone());
                // A choice made by the user while this swap waited keeps the track from being selected.
                let select = select && !takeover.is_some_and(|flag| flag.load(Ordering::SeqCst));
                let added = me
                    .player
                    .replace_external_subtitle(&remove, &file, &title, select);
                let id = added.as_ref().ok().copied().flatten();
                if let Err(e) = &added {
                    log::warn!("speech: cannot add the subtitles: {e}");
                }
                me.events.push(answer(file_session, id));
            });
        if let Err(e) = spawned {
            log::warn!("speech: cannot start the track swap: {e}");
            if let Some(answer) = lock(&answer).take() {
                self.events.push(answer(file_session, None));
            }
        }
    }
}
