//! Starting a translation: following the source track, resolving it and spawning the run.

use super::*;
use std::path::Path;

impl Inner {
    pub(crate) fn translate_start(self: &Rc<Self>) {
        if self.cast_active() || self.translate.borrow().run.is_some() {
            return;
        }
        let target = self.translation_target();
        if self.translate_avail(&target) != TranslateAvail::Ready {
            return;
        }
        // The generated track is followed as it grows; any other is read once. The tag that tells the
        // translations of a file apart is the cache key of the generated entry itself, so that another
        // spoken language or audio track makes another translation.
        let Some(source) = self.subtitle_source() else {
            return;
        };
        self.auto_manual_start();
        self.translate_launch(target, source, Launch::plain(true));
    }

    /// The subtitles shown, as a translation reads them: the generated ones by their cache entry,
    /// any other track by its id.
    pub(crate) fn subtitle_source(&self) -> Option<SubtitleSource> {
        if self.selected_is_generated() {
            self.speech_track_key().map(SubtitleSource::Generated)
        } else {
            self.controller
                .state()
                .subtitle_track
                .map(SubtitleSource::Track)
        }
    }

    /// The translated track is in the player, or on its way there.
    pub(crate) fn translation_present(&self) -> bool {
        self.translate
            .borrow()
            .track
            .as_ref()
            .is_some_and(|t| t.adding || t.id.is_some())
    }

    pub(crate) fn translated_id(&self) -> Option<i64> {
        self.translate.borrow().track.as_ref()?.id
    }

    /// The id of the track the selected translation was made from, when the player still lists it.
    pub(crate) fn translation_original(&self) -> Option<i64> {
        if !self.selected_is_translated() {
            return None;
        }
        let original = self.translate.borrow().track.as_ref()?.original.clone()?;
        match original {
            SubtitleSource::Track(id) => Some(id),
            SubtitleSource::Generated(key) if self.speech_track_key().as_ref() == Some(&key) => {
                self.speech_track_id()
            }
            _ => None,
        }
    }

    pub(crate) fn translate_take_after_hardware(&self) -> Option<(String, SubtitleSource, Launch)> {
        self.translate.borrow_mut().take_after_hardware()
    }

    pub(crate) fn translate_session(&self) -> Option<u64> {
        self.translate.borrow().run.as_ref().map(|r| r.session)
    }

    /// Starts again on the generated text of `follow`, after the generation made more of it.
    fn translate_follow(self: &Rc<Self>, follow: Follow) {
        let current = self
            .controller
            .media()
            .is_some_and(|i| i.path == follow.path);
        if self.cast_active() || self.translate.borrow().run.is_some() || !current {
            return;
        }
        let target = self
            .translate
            .borrow()
            .target
            .clone()
            .unwrap_or_else(|| self.translation_target());
        if follow.automatic {
            match self.auto_follow() {
                FollowAction::Retry => self.translate.borrow_mut().follow = Some(follow),
                FollowAction::Start => {
                    self.auto_start(target, SubtitleSource::Generated(follow.key))
                }
                FollowAction::Drop => {}
            }
        } else {
            self.auto_manual_start();
            self.translate_launch(
                target,
                SubtitleSource::Generated(follow.key),
                Launch::plain(true),
            );
        }
    }

    /// The generation added text: a translation that had caught up with it goes on.
    pub(crate) fn translate_generation_grew(self: &Rc<Self>) {
        let Some(follow) = self.translate.borrow().follow.clone() else {
            return;
        };
        if self.translate.borrow().run.is_none()
            && self.speech_track_key().as_deref() == Some(follow.key.as_str())
        {
            self.translate.borrow_mut().follow = None;
            self.translate_follow(follow);
        }
    }

    /// Starts a translation. `announce` shows the starting message; the automatic translation has
    /// its own indicator instead.
    pub(crate) fn translate_launch(
        self: &Rc<Self>,
        target: String,
        source: SubtitleSource,
        how: Launch,
    ) {
        if self.speech_deleting_notice() {
            return;
        }
        let announce = how.announce;
        let setup_only = source == SubtitleSource::Setup;
        // The card decides the model: until it has been read the start waits for it.
        let Some(hardware) = models::effective_hardware() else {
            self.translate.borrow_mut().after_hardware = Some(LaunchRequest {
                target,
                source,
                how,
                file: speech::file_session(),
            });
            self.hardware_wanted();
            return;
        };
        let (path, duration) = match self.controller.media() {
            Some(info) => (info.path, info.duration),
            None if setup_only => (String::new(), 0.0),
            None => return,
        };
        let ffmpeg = crate::cast::find_ffmpeg().unwrap_or_default();
        let Some(target_name) = lang::english_name(&target) else {
            return;
        };
        let save_next_to_video = self.save_next_to_video(
            Path::new(&path),
            self.controller.settings().save_subtitles_next_to_video && !setup_only,
            !how.silent,
        );
        let handle = Handle::new();
        let (session, config) = {
            let mut translate = self.translate.borrow_mut();
            let session = translate.next_session;
            translate.next_session += 1;
            translate
                .position
                .store(self.controller.state().position.to_bits(), Ordering::SeqCst);
            let speech = self.speech.borrow();
            let settings = self.controller.settings();
            let config = Config {
                session,
                events: Arc::clone(&speech.events),
                media: PathBuf::from(&path),
                duration,
                ffmpeg,
                dirs: speech.dirs.clone(),
                #[cfg(test)]
                test_server: None,
                source: Source::Generated { key: String::new() },
                source_tag: String::new(),
                target: target.clone(),
                target_name: target_name.to_string(),
                position: Arc::clone(&translate.position),
                stop: Arc::clone(&handle.stop),
                slot: Arc::clone(&handle.slot),
                save_next_to_video,
                feed: Arc::clone(&speech.feed),
                setup_only,
                silent: how.silent,
                choice: settings.translation_choice,
                hardware,
                cpu_check: self.translation_check(&settings),
                force_calibration: how.force_calibration,
            };
            (session, config)
        };
        {
            let mut translate = self.translate.borrow_mut();
            if !setup_only {
                translate.target = Some(target);
                translate.original = Some(source.clone());
                translate.follow = None;
            }
            translate.run = Some(Run {
                session,
                path,
                phase: TPhase::Preparing,
                percent: 0,
                handle,
                generated: match &source {
                    SubtitleSource::Generated(key) => Some(key.clone()),
                    _ => None,
                },
                setup_only,
                calibrating: false,
            });
        }
        if announce && !setup_only {
            self.osd(
                || i18n::text(Key::OsdTranslateStarting).to_string(),
                theme::OSD_HOLD,
            );
        }
        match source {
            SubtitleSource::Generated(key) => self.translate_spawn(Config {
                source: Source::Generated { key: key.clone() },
                source_tag: key,
                ..config
            }),
            SubtitleSource::Track(id) => self.translate_resolve_source(config, id),
            SubtitleSource::Setup => self.translate_spawn(config),
        }
    }

    /// An external or embedded track: ask the player which stream it is, then start. The question
    /// runs on the player's command queue, behind any file load already queued, and the answer is
    /// only used if the same file is still loaded.
    fn translate_resolve_source(self: &Rc<Self>, config: Config, id: i64) {
        let session = config.session;
        let path = config.media.to_string_lossy().into_owned();
        let file_session = speech::file_session();
        // The config waits on the window thread for the answer of the player's queue.
        self.translate.borrow_mut().pending = Some(config);
        let events = Arc::clone(&self.speech.borrow().events);
        self.controller
            .on_player("translation source", move |player| {
                let found = if speech::file_session() != file_session
                    || player.mpv_property("path").ok().as_deref() != Some(path.as_str())
                {
                    Err("the file changed".to_string())
                } else {
                    resolve_track_source(player, id)
                };
                events.push(SpeechEvent::Translate(TranslateEvent::Source {
                    session,
                    file: file_session,
                    source: found,
                }));
            });
    }

    pub(crate) fn translate_spawn(self: &Rc<Self>, config: Config) {
        if let Err(e) = translate::spawn(config) {
            log::warn!("translate: cannot start the thread: {e}");
            let session = self.translate.borrow_mut().run.take().map(|r| r.session);
            if let Some(session) = session {
                self.auto_finished(session, TOutcome::Failed(TFail::Unknown), false);
            }
            self.osd_error(|| i18n::text(Key::TranslationErrorUnknown).to_string());
        }
    }
}
