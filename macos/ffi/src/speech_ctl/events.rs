//! Events of the worker threads (generation and translation) and what each does to the state.

use super::*;

impl Shared {
    // ----- events of the worker threads

    pub(super) fn on_event(&self, event: SpeechEvent) {
        match event {
            SpeechEvent::Phase { session, phase } if self.run_is(session) => {
                let announce = {
                    let mut inner = lock(&self.inner);
                    let Some(run) = inner.run.as_mut() else {
                        return;
                    };
                    let was_generating = matches!(run.phase, Phase::Generating | Phase::Waiting);
                    run.phase = phase;
                    if matches!(phase, Phase::Preparing | Phase::Downloading(_))
                        || (phase == Phase::Generating && !was_generating && run.percent == 100)
                    {
                        run.percent = 0;
                    }
                    phase == Phase::Generating && !was_generating
                };
                if announce {
                    self.message(SpeechMessage::Starting);
                }
                self.menu_changed();
            }
            SpeechEvent::Progress { session, percent } if self.run_is(session) => {
                let phase = lock(&self.inner).run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if let Some(Phase::Downloading(part)) = phase {
                    let percent = percent.into();
                    self.message(if part == Part::Engine {
                        SpeechMessage::DownloadingEngine { percent }
                    } else {
                        SpeechMessage::DownloadingModel { percent }
                    });
                }
                self.menu_changed();
            }
            SpeechEvent::Track {
                session,
                srt,
                language,
            } if self.run_is(session) => {
                let stream = lock(&self.inner).run.as_ref().map(|r| r.audio_index);
                self.show_track(srt, language, stream, true);
                // A translation that had caught up with this text goes on.
                self.generation_grew();
                self.auto_check();
            }
            SpeechEvent::Measured { session, rtf } if self.run_is(session) => {
                log::info!("speech: the turbo model runs at {rtf:.1}x real time");
                let mut settings = self.settings();
                settings.speech_turbo_rtf = Some((rtf * 10.0).round() / 10.0);
                self.update_settings(settings);
            }
            SpeechEvent::Finished { session, outcome } if self.run_is(session) => {
                lock(&self.inner).run = None;
                match outcome {
                    Outcome::Complete => self.message(SpeechMessage::Done),
                    Outcome::Failed(fail) => {
                        self.error(SpeechMessage::Failed { fail: fail.into() })
                    }
                    Outcome::Cancelled | Outcome::Declined => {}
                }
                self.menu_changed();
            }
            SpeechEvent::Ask { session, question } => {
                let current = if question.translation {
                    self.t_run_is(session)
                } else {
                    self.run_is(session)
                };
                if current {
                    let id = self.next_question.fetch_add(1, Ordering::SeqCst);
                    let (answers, text, link) = (
                        question.kind.into(),
                        question.text.clone(),
                        question.link.clone(),
                    );
                    lock(&self.questions).insert(id, question);
                    self.host.ask(id, answers, text, link);
                } else {
                    question.answer(false);
                }
            }
            SpeechEvent::Translate(event) => {
                // The decisions of the automatic translation read the state and then act on it: one at a time.
                let _gate = lock(&self.auto_gate);
                self.on_translate_event(event);
                self.sync_working();
            }
            // A late answer for an earlier load (of another file, or of this one before a reload).
            SpeechEvent::Cached { file, .. } if file != speech::file_session() => {}
            SpeechEvent::Cached {
                path,
                srt,
                language,
                audio_index,
                spoken,
                ..
            } => {
                let current = lock(&self.inner)
                    .media
                    .as_ref()
                    .is_some_and(|m| m.path == path);
                if current && !self.cache_lookup_is_current(&path, audio_index, &spoken) {
                    // The audio track or the spoken language changed while the lookup ran: look again.
                    lock(&self.inner).check_for = Some(path);
                    self.state_changed();
                } else if let Some(srt) = srt.filter(|_| current) {
                    let show = {
                        let inner = lock(&self.inner);
                        logic::shows_cached(
                            inner.run.as_ref().map(|r| r.audio_index),
                            inner.stream,
                            audio_index,
                        )
                    };
                    if show {
                        let select = self.player.state().subtitle_track.is_none()
                            && self.settings().subtitle_mode != lc::SubtitleMode::Off;
                        self.show_track(srt, language, Some(audio_index), select);
                        self.auto_check();
                    }
                }
            }
            SpeechEvent::TrackAdded { file, .. } if file != speech::file_session() => {}
            SpeechEvent::TrackAdded { path, id, .. } => {
                let again = {
                    let mut inner = lock(&self.inner);
                    let mut again = false;
                    let mut confirm = false;
                    if let Some(track) = inner.track.as_mut().filter(|t| t.path == path) {
                        track.adding = false;
                        track.id = id;
                        let added = track.in_flight.take();
                        if id.is_some() {
                            track.loaded = added;
                        }
                        again = std::mem::take(&mut track.reload) && id.is_some();
                        confirm = id.is_some() && !again;
                    } else {
                        // no track of this file
                    }
                    if confirm {
                        if let Some((language, stream)) = inner.pending.take() {
                            inner.language = language;
                            inner.stream = stream;
                        }
                    } else if id.is_none() {
                        inner.pending = None;
                    }
                    again.then(|| {
                        let (language, stream) = inner
                            .pending
                            .clone()
                            .unwrap_or_else(|| (inner.language.clone(), inner.stream));
                        inner
                            .track
                            .as_ref()
                            .map(|t| (t.srt.clone(), language, stream))
                    })
                };
                if let Some(Some((srt, language, stream))) = again {
                    self.show_track(srt, language, stream, false);
                }
                self.menu_changed();
                self.auto_check();
            }
            SpeechEvent::ModelsDeleted(result) => {
                lock(&self.inner).deleting = false;
                self.auto_engine_changed();
                match result {
                    Some(true) => self.message(SpeechMessage::Deleted),
                    Some(false) => self.error(SpeechMessage::DeleteFailed),
                    None => {}
                }
                self.host.settings_changed();
            }
            // Events of a run that is over.
            _ => {}
        }
    }

    pub(super) fn cache_lookup_is_current(
        &self,
        path: &str,
        audio_index: u32,
        spoken: &Option<String>,
    ) -> bool {
        let st = self.player.state();
        let tracks = lock(&self.inner)
            .media
            .as_ref()
            .map(lc_tracks)
            .unwrap_or_default();
        st.path.as_deref() == Some(path)
            && logic::audio_stream_index(&tracks, st.audio_track) == Some(audio_index)
            && self.settings().speech_language == *spoken
    }

    pub(super) fn on_translate_event(&self, event: TranslateEvent) {
        // Late translation events (a cached track, the readiness of the engine) are not tied to a session:
        // after the window closed they would still start work on the player.
        if lock(&self.inner).auto.shutting_down {
            return;
        }
        match event {
            TranslateEvent::Source {
                session,
                file,
                source,
            } if self.t_run_is(session) => {
                if file != speech::file_session() {
                    self.cancel_translate(false);
                    return;
                }
                let pending = lock(&self.inner)
                    .t_pending
                    .take()
                    .filter(|c| c.session == session);
                match (source, pending) {
                    (Ok((source, tag)), Some(config)) => self.translate_spawn(translate::Config {
                        source: Source::Track(source),
                        source_tag: tag,
                        ..config
                    }),
                    (Err(why), _) => {
                        log::warn!("translate: {why}");
                        lock(&self.inner).t_run = None;
                        self.auto_finished(session, TOutcome::Failed(TFail::Source), false);
                        self.error(SpeechMessage::TranslateSourceFailed);
                        self.menu_changed();
                    }
                    _ => {}
                }
            }
            TranslateEvent::Phase { session, phase } if self.t_run_is(session) => {
                // The state is released before `auto_downloaded`, which locks it again.
                let downloaded = {
                    let mut inner = lock(&self.inner);
                    inner.t_run.as_mut().is_some_and(|run| {
                        if phase == TPhase::Preparing || phase == TPhase::Downloading {
                            run.percent = 0;
                        }
                        let downloaded =
                            run.phase == TPhase::Downloading && phase != TPhase::Downloading;
                        run.phase = phase;
                        downloaded
                    })
                };
                if downloaded {
                    self.auto_downloaded();
                }
                self.auto_phase(session, phase);
                self.menu_changed();
            }
            TranslateEvent::Progress { session, percent } if self.t_run_is(session) => {
                let phase = lock(&self.inner).t_run.as_mut().map(|run| {
                    run.percent = percent;
                    run.phase
                });
                if phase == Some(TPhase::Downloading) {
                    self.message(SpeechMessage::TranslateDownloading {
                        percent: percent.into(),
                    });
                }
                self.menu_changed();
            }
            TranslateEvent::Track { session, srt } if self.t_run_is(session) => {
                let select = self.auto_track_produced(session);
                self.translate_show_track(srt, select);
            }
            TranslateEvent::Finished { session, outcome } if self.t_run_is(session) => {
                let automatic = lock(&self.inner).auto.session == Some(session);
                let setup_only = self.auto_finished(session, outcome, false);
                let run = lock(&self.inner).t_run.take();
                let generated = run.and_then(|r| {
                    r.generated.map(|key| Follow {
                        automatic,
                        path: r.path,
                        key,
                    })
                });
                match outcome {
                    TOutcome::Complete if setup_only => self.check(),
                    TOutcome::Complete => self.message(SpeechMessage::TranslateDone),
                    // Caught up with generated text that is not growing: starts again when it does.
                    TOutcome::UpTo => lock(&self.inner).follow = generated,
                    TOutcome::Failed(fail) => self.error(failure_message(fail)),
                    TOutcome::Cancelled | TOutcome::Declined => {}
                }
                self.menu_changed();
            }
            TranslateEvent::TrackAdded { file, .. } if file != speech::file_session() => {}
            TranslateEvent::TrackAdded { path, id, .. } => {
                let again = {
                    let mut inner = lock(&self.inner);
                    match inner.t_track.as_mut().filter(|t| t.path == path) {
                        Some(track) => {
                            track.adding = false;
                            track.id = id;
                            let added = track.in_flight.take();
                            if id.is_some() {
                                track.loaded = added;
                            }
                            (std::mem::take(&mut track.reload) && id.is_some())
                                .then(|| track.srt.clone())
                        }
                        None => None,
                    }
                };
                if let Some(srt) = again {
                    self.translate_show_track(srt, false);
                }
                self.auto_track_added(id);
                self.menu_changed();
                self.check();
            }
            TranslateEvent::Readiness { request, missing } => self.auto_readiness(request, missing),
            TranslateEvent::Covered { session, ranges } => self.auto_covered(session, ranges),
            TranslateEvent::Cached {
                request,
                path,
                target,
                srt,
                complete,
            } => self.auto_cached(request, path, target, srt, complete),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
