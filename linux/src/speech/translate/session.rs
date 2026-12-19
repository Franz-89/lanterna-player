//! One translation run: starting the backend, the calibration of the processor and reading the source.

use super::*;

pub(super) fn run(cfg: &Config) -> TOutcome {
    phase(cfg, TPhase::Preparing);
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    // A complete saved translation is served before the engine or the model are looked at: only new
    // translation work needs them.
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
                ranges: vec![(0.0, cfg.duration)],
            },
        );
        send(
            cfg,
            TranslateEvent::Track {
                session: cfg.session,
                srt,
            },
        );
        return TOutcome::Complete;
    }
    #[cfg(test)]
    if let Some(port) = cfg.test_server {
        let client = ChatClient::new(
            Arc::new(LocalHttp),
            &format!("http://127.0.0.1:{port}"),
            "m",
        );
        let mut backend = Backend::Fixed(client);
        return translate(cfg, &mut backend);
    }
    let LocalPlan::Ready { exe, download } = local_plan(
        runtime::resolve_runtime_here(&cfg.dirs.models, RuntimeKind::Llama),
        &cfg.dirs.models,
    ) else {
        if !cfg.silent {
            ask(
                cfg,
                i18n::text(Key::TranslationLocalUnavailable).to_string(),
                AskKind::Ok,
                None,
            );
        }
        return TOutcome::Declined;
    };
    let saved_check = (!cfg.force_calibration)
        .then_some(cfg.cpu_check.as_ref())
        .flatten();
    let cap = models::capacity(&cfg.hardware, gpu::available_ram(), saved_check);
    let Some(plan) = models::choose(cfg.choice, &cap) else {
        let why = models::availability(catalog::TranslationModel::Light, &cap)
            .err()
            .unwrap_or(Why::TooSlow);
        if !cfg.silent {
            ask(cfg, unavailable_reason_text(why), AskKind::Ok, None);
        }
        return unavailable_outcome(why);
    };
    let model = plan.model.component();
    let missing = logic::missing_translation_components(&cfg.dirs.models, download, plan.model);
    let mut downloaded_model = false;
    if !missing.is_empty() {
        // The window found everything installed a moment ago: this is not a refusal of the user.
        if cfg.silent {
            return TOutcome::NotReady;
        }
        if missing.iter().any(|c| !c.is_pinned()) {
            return TOutcome::Failed(TFail::Download(Fail::Unavailable));
        }
        let text = confirm_text(&missing, &cfg.dirs.models);
        let agreed = ask(cfg, text, AskKind::Download, None);
        if stopped(cfg) {
            return TOutcome::Cancelled;
        }
        if !agreed {
            return TOutcome::Declined;
        }
        phase(cfg, TPhase::Downloading);
        let downloaded =
            install::download_all(&missing, &cfg.dirs.models, &cfg.stop, |_, percent| {
                send(
                    cfg,
                    TranslateEvent::Progress {
                        session: cfg.session,
                        percent,
                    },
                );
            });
        if let Err(outcome) = downloaded {
            return match outcome {
                Outcome::Cancelled => TOutcome::Cancelled,
                Outcome::Failed(fail) => TOutcome::Failed(TFail::Download(fail)),
                _ => TOutcome::Failed(TFail::Unknown),
            };
        }
        downloaded_model = missing.iter().any(|c| c.id == model.id);
        send(cfg, TranslateEvent::ModelsChanged);
    }
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    if cleanup_legacy_if_verified(&cfg.dirs.models, model, downloaded_model, &cfg.stop) > 0 {
        send(cfg, TranslateEvent::ModelsChanged);
    }
    let overrides = models::DebugOverrides::from_env();
    let limit = models::calibration_limit(&overrides);
    let mut backend = Backend::Local {
        exe,
        plan,
        port: None,
        key: None,
    };
    finish_with_calibration(
        cfg,
        plan,
        cap.cpu,
        &mut backend,
        (limit, overrides.fakes_verdict()),
        |secs, limit, size_bytes| {
            let text = calibration_slow_text(secs, limit, size_bytes);
            ask(cfg, text, AskKind::DeleteKeep, None)
        },
    )
}

/// Runs the processor check when the plan uses the processor and the verdict is not known yet (or a
/// new check is forced), reusing the server it started for the translation when the check passes.
pub(super) fn finish_with_calibration(
    cfg: &Config,
    plan: Plan,
    cpu_state: CpuState,
    backend: &mut Backend,
    (limit, overridden): (f64, bool),
    ask_delete: impl FnOnce(f64, f64, u64) -> bool,
) -> TOutcome {
    if stopped(cfg) {
        return TOutcome::Cancelled;
    }
    let needs_calibration = plan.placement == Placement::Cpu
        && (cfg.force_calibration || cpu_state == CpuState::Untested);
    if needs_calibration
        && let Err(outcome) = calibrate_cpu(cfg, plan, backend, (limit, overridden), ask_delete)
    {
        return outcome;
    }
    if cfg.setup_only {
        return TOutcome::Complete;
    }
    translate(cfg, backend)
}

/// Translates ten fixed lines on the processor and times it. A processor that is too slow ends the
/// run (after offering to delete the model); one that passes keeps its server for the translation.
pub(super) fn calibrate_cpu(
    cfg: &Config,
    plan: Plan,
    backend: &mut Backend,
    (limit, overridden): (f64, bool),
    ask_delete: impl FnOnce(f64, f64, u64) -> bool,
) -> Result<(), TOutcome> {
    send(
        cfg,
        TranslateEvent::Calibrating {
            session: cfg.session,
        },
    );
    let client = backend.ensure_client(cfg)?;
    let outcome = match run_cpu_calibration(&client, &cfg.target_name, limit, &cfg.stop) {
        CalibrationRun::Cancelled => return Err(TOutcome::Cancelled),
        CalibrationRun::Failed(e) => {
            log::warn!(
                "translate: processor check aborted: {}",
                logic::describe_failure(&e)
            );
            return Err(TOutcome::Failed(TFail::Service(logic::translate_failure(
                &e,
            ))));
        }
        CalibrationRun::Measured(outcome) => outcome,
    };
    // A verdict under the calibration-time override still counts for this session, but is not saved.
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
            log::info!("translate: processor check passed ({secs:.1} s <= {limit:.1} s)");
            Ok(())
        }
        CalibrationOutcome::TooSlow(secs) => {
            log::info!("translate: processor check too slow ({secs:.1} s > {limit:.1} s)");
            if !cfg.silent {
                let model_path = plan.model.component().main_file(&cfg.dirs.models);
                let size = std::fs::metadata(&model_path)
                    .map(|m| m.len())
                    .unwrap_or(plan.model.component().size);
                if ask_delete(secs, limit, size)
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

/// Starts `llama-server` with a key of its own (every request must carry it) on a port nobody else
/// holds, and returns the port and the key.
pub(super) fn start_llama(cfg: &Config, exe: &Path, plan: Plan) -> Result<(u16, String), TOutcome> {
    phase(cfg, TPhase::Starting);
    let model = plan.model.component().main_file(&cfg.dirs.models);
    let threads = logic::thread_count(cfg.hardware.cpu.logical as usize);
    let envs = logic::server_env(&cfg.hardware.gpu, plan.placement);
    let key = generate_api_key();
    let port = start_with_fresh_port(PORT_ATTEMPTS, |port| {
        let args = logic::llama_args_with_key(&model, port, plan.placement, threads, Some(&key));
        start_llama_on(cfg, exe, &args, &envs, port)
    })
    .map_err(|e| match e {
        PortStartError::Failed(outcome) => outcome,
        PortStartError::PortTaken | PortStartError::NoPort => TOutcome::Failed(TFail::Engine),
    })?;
    Ok((port, key))
}

/// One try of [`start_llama`] on `port`.
fn start_llama_on(
    cfg: &Config,
    exe: &Path,
    args: &[std::ffi::OsString],
    envs: &[(std::ffi::OsString, Option<std::ffi::OsString>)],
    port: u16,
) -> Result<u16, PortStartError<TOutcome>> {
    let log = std::fs::File::create(cfg.dirs.data.join("llama-server.log")).ok();
    let server = Server::start(exe, args, envs, log).map_err(|e| {
        log::warn!("translate: cannot start {}: {e}", exe.display());
        PortStartError::Failed(TOutcome::Failed(TFail::Engine))
    })?;
    cfg.slot.set(server);
    let began = Instant::now();
    let deadline = began + Duration::from_secs(240);
    loop {
        if stopped(cfg) {
            return Err(PortStartError::Failed(TOutcome::Cancelled));
        }
        match wait_ready(port, Duration::from_millis(500)) {
            Ok(()) => {
                log::info!(
                    "translate: llama-server ready in {:.1} s",
                    began.elapsed().as_secs_f64()
                );
                if !confirm_port_is_ours(port, || cfg.slot.exited(), Duration::from_millis(300)) {
                    log::warn!(
                        "translate: port {port} is not held by llama-server, trying another"
                    );
                    cfg.slot.kill();
                    return Err(PortStartError::PortTaken);
                }
                return Ok(port);
            }
            Err(_) if cfg.slot.exited() || Instant::now() >= deadline => {
                log::warn!("translate: llama-server did not become ready");
                return Err(PortStartError::Failed(if stopped(cfg) {
                    TOutcome::Cancelled
                } else {
                    TOutcome::Failed(TFail::Engine)
                }));
            }
            Err(_) => {}
        }
    }
}
