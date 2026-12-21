//! The translation of the cues, batch by batch, with the cache and the progress it reports.

use super::*;

pub(super) fn translate(cfg: &Config, backend: &mut Backend) -> TOutcome {
    let source = match &cfg.source {
        Source::Generated { key } => TranslationSource::Generated { key },
        Source::Track(track) => TranslationSource::Track(track),
    };
    let config = TranslationConfig {
        subtitles_dir: &cfg.dirs.subtitles,
        media: &cfg.media,
        duration: cfg.duration,
        ffmpeg: &cfg.ffmpeg,
        source,
        source_tag: &cfg.source_tag,
        target: &cfg.target,
        target_name: &cfg.target_name,
        position: &cfg.position,
        stop: &cfg.stop,
        feed: &cfg.feed,
        save_next_to_video: cfg.save_next_to_video,
        stamp_model: Some(catalog::TranslationModel::Light.id()),
        covered_after_progress: true,
    };
    let mut runtime = Runtime { cfg, backend };
    let outcome = run_translation(&config, &mut runtime, |event| {
        send(cfg, translate_event(cfg.session, event));
    });
    match outcome {
        TranslationOutcome::Complete => TOutcome::Complete,
        TranslationOutcome::UpTo => TOutcome::UpTo,
        TranslationOutcome::Cancelled => TOutcome::Cancelled,
        TranslationOutcome::Failed(failure) => TOutcome::Failed(match failure {
            TranslationFailure::MissingFfmpeg => TFail::MissingFfmpeg,
            TranslationFailure::Source => TFail::Source,
            TranslationFailure::Unknown => TFail::Unknown,
            TranslationFailure::Engine => TFail::Engine,
            TranslationFailure::Service(fail) => TFail::Service(fail),
        }),
    }
}

/// What the translation loop in core needs from the Linux app: the `llama-server` of this run, started
/// when needed.
struct Runtime<'a> {
    cfg: &'a Config,
    backend: &'a mut Backend,
}

impl TranslationRuntime for Runtime<'_> {
    fn client(&mut self) -> Result<(ChatClient, bool), StartFailure> {
        self.backend
            .ensure_client_started(self.cfg)
            .map_err(|outcome| match outcome {
                TOutcome::Cancelled => StartFailure::Cancelled,
                _ => StartFailure::Failed,
            })
    }

    fn server_running(&self) -> bool {
        matches!(self.backend, Backend::Local { port: Some(_), .. })
    }

    fn stop_server(&mut self) {
        self.cfg.slot.kill();
        self.backend.forget_server();
    }

    fn request_failed(&mut self) {
        if matches!(self.backend, Backend::Local { .. }) && self.cfg.slot.exited() {
            self.backend.forget_server();
        }
    }

    fn is_final(&self, fail: TranslateFail) -> bool {
        logic::is_final(fail)
    }

    fn describe_failure(&self, e: &SpeechError) -> String {
        logic::describe_failure(e)
    }
}

/// What the loop reports, as the event of this run.
fn translate_event(session: u64, event: TranslationEvent) -> TranslateEvent {
    match event {
        TranslationEvent::Phase(TranslationPhase::Translating) => TranslateEvent::Phase {
            session,
            phase: TPhase::Translating,
        },
        TranslationEvent::Phase(TranslationPhase::Waiting) => TranslateEvent::Phase {
            session,
            phase: TPhase::Waiting,
        },
        TranslationEvent::Progress(percent) => TranslateEvent::Progress { session, percent },
        TranslationEvent::Covered(ranges) => TranslateEvent::Covered { session, ranges },
        TranslationEvent::Track(srt) => TranslateEvent::Track { session, srt },
    }
}
