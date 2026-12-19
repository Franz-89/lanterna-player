//! Running a translation job: set-up, calibration and hand-over to the translate loop.

use super::backend::Backend;
use super::backend::cleanup_legacy_if_verified;
use super::backend::delete_model_after_stopping_server;
use super::backend::ensure_server;
use super::config::Config;
use super::config::cache_tag;
use super::config::check_cache;
use super::config::phase;
use super::config::send;
use super::config::stopped;
use super::session::translate_with;
use super::session::{Started, start_llama};
use super::text::calibration_slow_text;
use super::text::confirm_text;
use super::text::unavailable_outcome;
use super::text::unavailable_reason_text;
use crate::dialogs::{self, Buttons};
use crate::speech::logic::{self};
use crate::speech::models::{self, CalibrationOutcome, CpuState, Placement, Plan, Why};
use crate::speech::{Fail, Outcome, TFail, TOutcome, TPhase, TranslateEvent, gpu, install};
use lanterna_core::speech::catalog::TranslationModel;
use lanterna_core::speech::translation::{CalibrationRun, run_cpu_calibration};
use lanterna_core::speech::{
    ChatClient, HttpTransport, LocalHttp, SubtitleCache, cache_key_for_file,
};
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::Foundation::HWND;

pub(crate) fn run(cfg: &Config) -> TOutcome {
    phase(cfg, TPhase::Preparing);
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    // Serve a complete cached translation before checking hardware, models or calibration:
    // only new translation work requires a viable plan and an installed model.
    if !cfg.setup_only
        && !cfg.force_calibration
        && let Some((srt, true)) = check_cache(
            &cfg.dirs,
            &cfg.media,
            &cfg.target,
            &cfg.source_tag,
            cfg.duration,
        )
    {
        if let Ok(key) = cache_key_for_file(&cfg.media, 0, &cache_tag(&cfg.target, &cfg.source_tag))
        {
            let cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
            send(
                cfg,
                TranslateEvent::Progress {
                    session: cfg.session,
                    percent: 100,
                },
            );
            send(
                cfg,
                TranslateEvent::Covered {
                    session: cfg.session,
                    ranges: cache.covered().to_vec(),
                },
            );
        } else {
            send(
                cfg,
                TranslateEvent::Progress {
                    session: cfg.session,
                    percent: 100,
                },
            );
        }
        send(
            cfg,
            TranslateEvent::Track {
                session: cfg.session,
                srt,
            },
        );
        return TOutcome::Complete;
    }
    let owner = HWND(cfg.owner as *mut _);
    let saved_check = (!cfg.force_calibration)
        .then_some(cfg.cpu_check.as_ref())
        .flatten();
    let cap = models::capacity(&cfg.hardware, gpu::available_ram(), saved_check);
    let Some(plan) = models::choose(cfg.choice, &cap) else {
        let why = models::availability(TranslationModel::Light, &cap)
            .err()
            .unwrap_or(Why::TooSlow);
        if !cfg.silent {
            dialogs::ask_unless_stopped(
                owner,
                &unavailable_reason_text(why),
                Buttons::OkCancel,
                &cfg.stop,
            );
        }
        return unavailable_outcome(why);
    };
    let model_comp = plan.model.component();
    let missing = logic::missing_translation_components(&cfg.dirs.models, plan.model);
    let mut downloaded_model = false;
    if !missing.is_empty() {
        // The window found everything installed a moment ago: this is not a refusal of the user.
        if cfg.silent {
            return TOutcome::NotReady;
        }
        if missing.iter().any(|c| !c.is_pinned()) {
            return TOutcome::Failed(TFail::Download(Fail::Unavailable));
        }
        let agreed = dialogs::ask_unless_stopped(
            owner,
            &confirm_text(&missing, &cfg.dirs.models),
            Buttons::Download,
            &cfg.stop,
        );
        if stopped(cfg) {
            return TOutcome::Cancelled;
        }
        if !agreed {
            return TOutcome::Declined;
        }
        phase(cfg, TPhase::Downloading);
        // Each component tells the window as soon as it is on disk, so that a cancellation right after
        // cannot leave the cached readiness saying it is missing.
        let downloaded = install::download_all(
            &missing,
            &cfg.dirs.models,
            &cfg.stop,
            |_, percent| {
                send(
                    cfg,
                    TranslateEvent::Progress {
                        session: cfg.session,
                        percent,
                    },
                )
            },
            |_| send(cfg, TranslateEvent::ModelsChanged),
        );
        if let Err(outcome) = downloaded {
            return match outcome {
                Outcome::Cancelled => TOutcome::Cancelled,
                Outcome::Failed(fail) => TOutcome::Failed(TFail::Download(fail)),
                _ => TOutcome::Failed(TFail::Unknown),
            };
        }
        downloaded_model = missing.iter().any(|c| c.id == model_comp.id);
    }
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    if cleanup_legacy_if_verified(&cfg.dirs.models, model_comp, downloaded_model, &cfg.stop) > 0 {
        send(cfg, TranslateEvent::ModelsChanged);
    }
    let overrides = models::DebugOverrides::from_env();
    let limit = models::calibration_limit(&overrides);
    let overridden = overrides.fakes_verdict();
    let mut backend = Backend::default();
    finish_with_calibration(
        cfg,
        plan,
        cap.cpu,
        &mut backend,
        limit,
        overridden,
        start_llama,
        |secs, limit, size_bytes| {
            let text = calibration_slow_text(secs, limit, size_bytes);
            dialogs::ask_unless_stopped(owner, &text, Buttons::DeleteKeep, &cfg.stop)
        },
    )
}

/// Runs CPU calibration when the plan uses the processor and calibration is untested or forced,
/// reusing the same `llama-server` for translation on success.
#[allow(
    clippy::too_many_arguments,
    reason = "internal orchestration helper testable without spawning llama-server"
)]
pub(crate) fn finish_with_calibration(
    cfg: &Config,
    plan: Plan,
    cpu_state: CpuState,
    backend: &mut Backend,
    limit: f64,
    overridden: bool,
    mut start_server: impl FnMut(&Config, Plan) -> Result<Started, TOutcome>,
    ask_delete: impl FnOnce(f64, f64, u64) -> bool,
) -> TOutcome {
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    let needs_calibration = plan.placement == Placement::Cpu
        && (cfg.force_calibration || cpu_state == CpuState::Untested);
    if needs_calibration
        && let Err(outcome) = calibrate_cpu(
            cfg,
            plan,
            backend,
            limit,
            overridden,
            &mut start_server,
            ask_delete,
        )
    {
        return outcome;
    }
    finish_setup_with(cfg, plan, backend, start_server)
}

fn calibrate_cpu(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    limit: f64,
    overridden: bool,
    start_server: &mut impl FnMut(&Config, Plan) -> Result<Started, TOutcome>,
    ask_delete: impl FnOnce(f64, f64, u64) -> bool,
) -> Result<(), TOutcome> {
    send(
        cfg,
        TranslateEvent::Calibrating {
            session: cfg.session,
        },
    );
    let (port, _) = ensure_server(cfg, plan, backend, start_server)?;
    let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
    let mut client = ChatClient::new(
        transport,
        &format!("http://127.0.0.1:{port}"),
        plan.model.id(),
    );
    if let Some(key) = &backend.key {
        client = client.with_api_key(key);
    }
    client.timeout = Duration::from_secs(180);
    let outcome = match run_cpu_calibration(&client, &cfg.target_name, limit, &cfg.stop) {
        CalibrationRun::Cancelled => return Err(TOutcome::Cancelled),
        CalibrationRun::Failed(e) => {
            log::warn!(
                "translate: CPU calibration aborted: {}",
                logic::describe_failure(&e)
            );
            return Err(TOutcome::Failed(TFail::Service(logic::translate_failure(
                &e,
            ))));
        }
        CalibrationRun::Measured(outcome) => outcome,
    };
    // An overridden check still gives a verdict, but the window keeps it for this session only.
    let check = models::to_save(
        outcome,
        &cfg.hardware.cpu.name,
        plan.model.id(),
        limit,
        false,
    );
    send(
        cfg,
        TranslateEvent::Calibrated {
            session: cfg.session,
            check,
            persist: !overridden,
        },
    );
    match outcome {
        CalibrationOutcome::Passed(secs) => {
            log::info!("translate: CPU calibration passed ({secs:.1} s <= {limit:.1} s)");
            Ok(())
        }
        CalibrationOutcome::TooSlow(secs) => {
            log::info!("translate: CPU calibration too slow ({secs:.1} s > {limit:.1} s)");
            if !cfg.silent {
                let model_path = plan.model.component().main_file(&cfg.dirs.models);
                let size_bytes = std::fs::metadata(&model_path)
                    .map(|m| m.len())
                    .unwrap_or(plan.model.component().size);
                if ask_delete(secs, limit, size_bytes)
                    && !stopped(cfg)
                    && delete_model_after_stopping_server(
                        &cfg.slot,
                        &cfg.stop,
                        backend,
                        &model_path,
                    )
                {
                    send(cfg, TranslateEvent::ModelsChanged);
                }
            }
            Err(TOutcome::TooSlow)
        }
        CalibrationOutcome::Aborted => Err(TOutcome::Cancelled),
    }
}

fn finish_setup_with(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    start_server: impl FnMut(&Config, Plan) -> Result<Started, TOutcome>,
) -> TOutcome {
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    if cfg.setup_only {
        TOutcome::Complete
    } else {
        translate_with(cfg, plan, backend, start_server)
    }
}

#[cfg(test)]
pub(crate) fn finish_setup(cfg: &Config, plan: Plan, backend: &mut Backend) -> TOutcome {
    finish_setup_with(cfg, plan, backend, start_llama)
}
