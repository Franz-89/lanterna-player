//! Subtitle translation: starting, following the generation, and showing the translated track.

use super::*;

impl Shared {
    // ----- translation

    pub(super) fn translation_original(&self) -> Option<i64> {
        let st = self.player.state();
        let inner = lock(&self.inner);
        inner
            .t_track
            .as_ref()
            .filter(|t| t.id.is_some() && t.id == st.subtitle_track)?;
        match inner.t_original.as_ref()? {
            SubtitleSource::Track(id) => Some(*id),
            SubtitleSource::Generated(key) => {
                let generated = inner.track.as_ref()?;
                let stem = generated
                    .loaded
                    .as_ref()
                    .unwrap_or(&generated.srt)
                    .file_stem()?
                    .to_string_lossy();
                (stem == key.as_str()).then_some(generated.id).flatten()
            }
            SubtitleSource::Setup => None,
        }
    }

    pub(super) fn translation_inputs(&self) -> (Option<lc::Track>, Option<String>) {
        let st = self.player.state();
        let inner = lock(&self.inner);
        let selected = st.subtitle_track.and_then(|id| {
            inner
                .media
                .as_ref()?
                .tracks
                .iter()
                .find(|t| t.kind == crate::TrackKind::Subtitle && t.id == id)
                .map(lc_track)
        });
        let selected_is_translated = inner
            .t_track
            .as_ref()
            .is_some_and(|t| t.id.is_some() && t.id == st.subtitle_track);
        let selected_is_generated = inner
            .track
            .as_ref()
            .is_some_and(|t| t.id.is_some() && t.id == st.subtitle_track);
        let spoken = if selected_is_translated {
            inner.t_target.clone()
        } else if selected_is_generated {
            inner.language.clone()
        } else {
            selected.as_ref().and_then(|t| t.lang.clone())
        };
        (selected, spoken)
    }

    pub(super) fn translation_target(&self) -> String {
        logic::translation_target(
            &self.settings().subtitle_languages,
            &self.host.interface_language(),
        )
    }

    pub(super) fn translate_start(&self) {
        if self.host.cast_active() || lock(&self.inner).t_run.is_some() {
            return;
        }
        let target = self.translation_target();
        let (selected, spoken) = self.translation_inputs();
        if logic::translate_avail(selected.as_ref(), spoken.as_deref(), &target)
            != TranslateAvail::Ready
        {
            return;
        }
        // The generated track is followed as it grows; any other is read once. The tag that tells the
        // translations of a file apart is the cache entry of the generated text itself, so that another
        // spoken language or audio track makes another translation.
        let source = {
            let st = self.player.state();
            subtitle_source(&lock(&self.inner), &st)
        };
        if let Some(source) = source {
            self.translate_launch(target, source);
        }
    }

    /// Starts again on the generated text of `follow`, after the generation made more of it.
    pub(super) fn translate_follow(&self, follow: Follow) {
        let current = lock(&self.inner)
            .media
            .as_ref()
            .is_some_and(|m| m.path == follow.path);
        if self.host.cast_active() || lock(&self.inner).t_run.is_some() || !current {
            return;
        }
        let target = lock(&self.inner)
            .t_target
            .clone()
            .unwrap_or_else(|| self.translation_target());
        if follow.automatic {
            let _gate = lock(&self.auto_gate);
            match self.auto_follow() {
                FollowAction::Retry => lock(&self.inner).follow = Some(follow),
                FollowAction::Start => {
                    self.auto_start(target, SubtitleSource::Generated(follow.key))
                }
                FollowAction::Drop => {}
            }
            self.sync_working();
        } else {
            self.translate_launch(target, SubtitleSource::Generated(follow.key));
        }
    }

    /// The generation added text: a translation that had caught up with it goes on.
    pub(super) fn generation_grew(&self) {
        let (follow, key) = {
            let inner = lock(&self.inner);
            let key = inner.track.as_ref().and_then(|t| {
                t.loaded
                    .as_ref()
                    .unwrap_or(&t.srt)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
            });
            (inner.follow.clone(), key)
        };
        let Some(follow) = follow else { return };
        if lock(&self.inner).t_run.is_none() && key.as_deref() == Some(follow.key.as_str()) {
            lock(&self.inner).follow = None;
            self.translate_follow(follow);
        }
    }

    /// The user asks for a translation: the question about automatic translation is moot.
    pub(super) fn translate_launch(&self, target: String, source: SubtitleSource) {
        self.auto_manual_start();
        self.translate_begin(target, source, false, true);
    }

    /// Starts a translation; the caller has already checked the engine. `silent`: the run must not ask
    /// anything (an automatic run that finds something missing ends instead). `announce`: shows the
    /// starting message; the automatic translation has its own indicator. Returns the session of the
    /// run if it is under way.
    pub(super) fn translate_begin(
        &self,
        target: String,
        source: SubtitleSource,
        silent: bool,
        announce: bool,
    ) -> Option<u64> {
        if self.deleting_notice() {
            return None;
        }
        let settings = self.settings();
        let choice = settings.translation_choice;
        let setup_only = source == SubtitleSource::Setup;
        let (path, duration) = match lock(&self.inner).media.as_ref() {
            Some(media) => (media.path.clone(), media.duration),
            None if setup_only => (String::new(), 0.0),
            None => return None,
        };
        let ffmpeg = self.ffmpeg.clone().unwrap_or_default();
        let target_name = lang::english_name(&target)?;
        let handle = Handle::new();
        let st = self.player.state();
        let save_next_to_video = settings.save_subtitles_next_to_video;
        let (session, config) = {
            let mut inner = lock(&self.inner);
            let session = inner.t_next;
            inner.t_next += 1;
            self.t_position
                .store(st.position.to_bits(), Ordering::SeqCst);
            (
                session,
                translate::Config {
                    session,
                    silent,
                    setup_only,
                    events: Arc::clone(&self.events),
                    media: PathBuf::from(&path),
                    duration,
                    ffmpeg,
                    dirs: self.dirs.clone(),
                    choice,
                    capacity: models::capacity(),
                    source: Source::Generated { key: String::new() },
                    source_tag: String::new(),
                    target: target.clone(),
                    target_name: target_name.to_string(),
                    position: Arc::clone(&self.t_position),
                    stop: Arc::clone(&handle.stop),
                    slot: Arc::clone(&handle.slot),
                    save_next_to_video,
                    feed: Arc::clone(&self.feed),
                },
            )
        };
        let replaced = {
            let mut inner = lock(&self.inner);
            if !setup_only {
                inner.t_target = Some(target);
                inner.t_original = Some(source.clone());
                inner.follow = None;
            }
            // The latest start wins. A run still registered (or ended, its last event not handled yet) is
            // stopped, so two starts at once leave one live run and no start is lost.
            inner.t_run.replace(TRun {
                session,
                path,
                phase: TPhase::Preparing,
                percent: 0,
                handle,
                generated: match &source {
                    SubtitleSource::Generated(key) => Some(key.clone()),
                    _ => None,
                },
            })
        };
        if let Some(old) = replaced {
            old.handle.cancel();
        }
        if announce {
            self.message(SpeechMessage::TranslateStarting);
        }
        self.menu_changed();
        match source {
            SubtitleSource::Generated(key) => self.translate_spawn(translate::Config {
                source: Source::Generated { key: key.clone() },
                source_tag: key,
                ..config
            }),
            SubtitleSource::Track(id) => self.translate_resolve_source(config, id),
            SubtitleSource::Setup => self.translate_spawn(config),
        }
        lock(&self.inner)
            .t_run
            .as_ref()
            .filter(|r| r.session == session)
            .map(|r| r.session)
    }

    /// An external or embedded track: ask the player which stream it is, then start.
    pub(super) fn translate_resolve_source(&self, config: translate::Config, id: i64) {
        let session = config.session;
        let path = config.media.to_string_lossy().into_owned();
        let file_session = speech::file_session();
        lock(&self.inner).t_pending = Some(config);
        let Some(me) = self.me.upgrade() else {
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("lanterna-translate-source".into())
            .spawn(move || {
                let found = if speech::file_session() != file_session
                    || me.player.mpv_property("path").ok().as_deref() != Some(path.as_str())
                {
                    Err("the file changed".to_string())
                } else {
                    resolve_track_source(&me.player, id)
                };
                me.events
                    .push(SpeechEvent::Translate(TranslateEvent::Source {
                        session,
                        file: file_session,
                        source: found,
                    }));
            });
        if let Err(e) = spawned {
            log::warn!("translate: cannot start the source lookup: {e}");
        }
    }

    pub(super) fn translate_spawn(&self, config: translate::Config) {
        let session = config.session;
        if let Err(e) = translate::spawn(config) {
            log::warn!("translate: cannot start the thread: {e}");
            lock(&self.inner).t_run = None;
            self.auto_finished(session, TOutcome::Failed(TFail::Unknown), false);
            self.error(SpeechMessage::TranslateUnknown);
            self.menu_changed();
        }
    }

    pub(super) fn cancel_translate(&self, notice: bool) {
        let run = {
            let mut inner = lock(&self.inner);
            inner.t_pending = None;
            inner.follow = None;
            inner.t_run.take()
        };
        let Some(run) = run else { return };
        run.handle.cancel();
        // Stopping a translation by hand is a choice about the subtitles of this file.
        if notice
            && lock(&self.inner)
                .media
                .as_ref()
                .is_some_and(|m| m.path == run.path)
        {
            self.auto_user_choice(true);
        }
        self.auto_finished(run.session, TOutcome::Cancelled, notice);
        if notice {
            let message = if run.phase == TPhase::Downloading {
                SpeechMessage::DownloadCancelled
            } else {
                SpeechMessage::TranslateStopped
            };
            self.message(message);
        }
        self.menu_changed();
        self.sync_working();
    }

    /// Ends the run for a file that is being opened or loaded; a translation waiting for the
    /// generated text to grow stays (it only goes on for the same file).
    pub(super) fn cancel_translate_keeping_follow(&self) {
        let follow = lock(&self.inner).follow.take();
        self.cancel_translate(false);
        lock(&self.inner).follow = follow;
    }

    pub(super) fn t_run_is(&self, session: u64) -> bool {
        lock(&self.inner)
            .t_run
            .as_ref()
            .is_some_and(|r| r.session == session)
    }

    pub(super) fn translate_show_track(&self, srt: PathBuf, select: bool) {
        let Some(path) = lock(&self.inner).media.as_ref().map(|m| m.path.clone()) else {
            return;
        };
        let mut remove: Vec<String> = Vec::new();
        // The host is asked before the state is locked.
        let target = lock(&self.inner).t_target.clone();
        let title = self.host.track_title(true, target);
        let select = {
            let mut inner = lock(&self.inner);
            let select = select
                && !inner
                    .t_track
                    .as_ref()
                    .is_some_and(|t| t.path == path && t.loaded.is_some());
            if let Some(track) = inner.t_track.as_mut().filter(|t| t.path == path) {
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
                inner.t_track = Some(TrackState {
                    path: path.clone(),
                    srt: srt.clone(),
                    in_flight: Some(srt.clone()),
                    adding: true,
                    ..TrackState::default()
                });
            }
            select
        };
        let takeover = {
            let inner = lock(&self.inner);
            let automatic_or_none = match inner.t_run.as_ref() {
                None => true,
                Some(run) => inner.auto.session == Some(run.session),
            };
            (select && automatic_or_none).then(|| Arc::clone(&inner.auto.took_over))
        };
        self.spawn_swap(remove, srt, title, select, takeover, move |file, id| {
            SpeechEvent::Translate(TranslateEvent::TrackAdded { path, file, id })
        });
    }
}
