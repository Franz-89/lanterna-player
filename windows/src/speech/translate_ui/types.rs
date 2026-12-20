//! Translation: the state kept between runs and the failure texts.

use super::PendingRequest;
use super::SubtitleSource;
use crate::speech::logic::TranslateFail;
use crate::speech::translate::{self};
use crate::speech::worker::Handle;
use crate::speech::{TFail, TPhase};
use crate::strings::{self, Key};
use lanterna_core::speech::catalog::CpuCheck;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

/// A translation in progress.
pub(crate) struct Run {
    pub(crate) session: u64,
    pub(crate) path: String,
    pub(crate) phase: TPhase,
    pub(crate) percent: u8,
    pub(crate) handle: Handle,
    /// The cache entry of the generated text this run follows, if it follows one.
    pub(crate) generated: Option<String>,
    /// True when the run only prepares the model or calibrates the processor (no subtitle track).
    pub(crate) setup_only: bool,
    /// True from the moment the run starts calibrating the processor until the verdict arrives or the run ends.
    pub(crate) calibrating: bool,
}

/// The translated subtitle track of the loaded file.
pub(crate) struct TrackState {
    pub(crate) path: String,
    /// The SRT the track should show.
    pub(crate) srt: PathBuf,
    /// The SRT added to the player last, and the one being added now.
    pub(crate) loaded: Option<PathBuf>,
    pub(crate) in_flight: Option<PathBuf>,
    pub(crate) id: Option<i64>,
    pub(crate) original: Option<SubtitleSource>,
    pub(crate) adding: bool,
    pub(crate) reload: bool,
}

/// A translation that caught up with generated text that is not being generated now: it starts again by
/// itself when that entry grows.
#[derive(Clone)]
pub(crate) struct Follow {
    pub(crate) automatic: bool,
    pub(crate) path: String,
    /// The cache entry of the generated text.
    pub(crate) key: String,
}

pub(crate) struct TranslateUi {
    pub(crate) run: Option<Run>,
    pub(crate) next_session: u64,
    pub(crate) position: Arc<AtomicU64>,
    pub(crate) track: Option<TrackState>,
    /// The target of the translated track, for its title.
    pub(crate) target: Option<String>,
    pub(crate) original: Option<SubtitleSource>,
    /// A manual (or calibration) request queued while hardware detection is still in flight.
    pub(crate) pending: Option<PendingRequest>,
    /// The configuration that waits for the player to say which stream the subtitle is.
    pub(crate) pending_source: Option<translate::Config>,
    pub(crate) follow: Option<Follow>,
}

impl TranslateUi {
    pub(crate) fn new() -> TranslateUi {
        TranslateUi {
            run: None,
            next_session: 1,
            position: Arc::new(AtomicU64::new(0f64.to_bits())),
            track: None,
            target: None,
            original: None,
            pending: None,
            pending_source: None,
            follow: None,
        }
    }

    pub(super) fn queue_for_hardware(&mut self, req: PendingRequest) {
        self.pending = Some(req);
    }

    /// Takes a queued request once hardware is known, discarding it if the loaded file changed
    /// (unless it is a setup/calibration request that needs no file) or if a run is already active.
    pub(super) fn take_pending_for_hardware(
        &mut self,
        current_path: Option<&str>,
        file: u64,
        casting: bool,
        shutting_down: bool,
    ) -> Option<PendingRequest> {
        let req = self.pending.take()?;
        if shutting_down || casting || self.run.is_some() {
            return None;
        }
        if req.source != SubtitleSource::Setup
            && (current_path != Some(req.path.as_str()) || req.file != file)
        {
            return None;
        }
        Some(req)
    }

    /// A translation is using the model (see [`logic::models_busy`]).
    pub(crate) fn phase(&self) -> Option<TPhase> {
        self.run.as_ref().map(|r| r.phase)
    }

    /// The pieces that stop the active run from another thread.
    pub(crate) fn run_handle(&self) -> Option<crate::speech::worker::Handle> {
        self.run.as_ref().map(|r| r.handle.clone())
    }

    /// Whether the active run is measuring the processor right now.
    pub(crate) fn calibrating(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.calibrating)
    }
}

/// Takes a calibration verdict only when it belongs to the currently active translation session: a
/// persistent one goes to `saved` (true: settings changed), an overridden one to `session_only`.
pub(crate) fn accept_calibration(
    active_session: Option<u64>,
    event_session: u64,
    check: Option<CpuCheck>,
    persist: bool,
    saved: &mut Option<CpuCheck>,
    session_only: &mut Option<CpuCheck>,
) -> bool {
    if active_session != Some(event_session) {
        return false;
    }
    let Some(check) = check else {
        return false;
    };
    if persist {
        *saved = Some(check);
        true
    } else {
        *session_only = Some(check);
        false
    }
}

/// The reason a request to the local translation server failed, in the user's language.
fn failure_text(fail: TranslateFail) -> String {
    let key = match fail {
        TranslateFail::Network => Key::TranslationReasonNetwork,
        TranslateFail::Timeout => Key::TranslationReasonTimeout,
        TranslateFail::Server(code) => {
            return strings::text_with(
                Key::TranslationReasonServer,
                &[("code", &code.to_string())],
            );
        }
        TranslateFail::Other => Key::TranslationReasonOther,
    };
    strings::text(key).to_string()
}

/// The message for a failed translation.
pub(crate) fn failure_message(fail: TFail) -> String {
    let reason = |key: Key| strings::text(key).to_string();
    match fail {
        TFail::Service(f) => {
            strings::text_with(Key::TranslationFailed, &[("reason", &failure_text(f))])
        }
        TFail::Download(_) => reason(Key::SpeechErrorNetwork),
        TFail::Engine => reason(Key::TranslationErrorEngine),
        TFail::Source => reason(Key::TranslationErrorSource),
        TFail::MissingFfmpeg => reason(Key::SpeechErrorFfmpeg),
        TFail::Unknown => reason(Key::TranslationErrorUnknown),
    }
}
