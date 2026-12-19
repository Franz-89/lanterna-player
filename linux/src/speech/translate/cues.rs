//! The translation of the cues, batch by batch, with the cache and the progress it reports.

use super::*;

pub(super) fn translate(cfg: &Config, backend: &mut Backend) -> TOutcome {
    // The lines of a subtitle track are read once; ffmpeg is needed for tracks inside the video.
    let fixed = match &cfg.source {
        Source::Track(track) => {
            if !matches!(track, TrackSource::Srt(_)) && !cfg.ffmpeg.is_file() {
                return TOutcome::Failed(TFail::MissingFfmpeg);
            }
            match load_cues_cancellable(
                &cfg.ffmpeg,
                &cfg.media,
                track,
                Duration::from_secs(120),
                &cfg.stop,
            ) {
                Ok(cues) => Some(cues),
                Err(why) if why == CANCELLED || stopped(cfg) => return TOutcome::Cancelled,
                Err(why) => {
                    log::warn!("translate: cannot read the subtitles: {why}");
                    return TOutcome::Failed(TFail::Source);
                }
            }
        }
        Source::Generated { .. } => None,
    };
    // The translation does not depend on the audio track: the generated source carries its own in its key.
    let key = match cache_key_for_file(&cfg.media, 0, &cache_tag(&cfg.target, &cfg.source_tag)) {
        Ok(key) => key,
        Err(e) => {
            log::warn!("translate: no cache key for {}: {e}", cfg.media.display());
            return TOutcome::Failed(TFail::Unknown);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&cfg.dirs.subtitles) {
        log::warn!(
            "translate: cannot create {}: {e}",
            cfg.dirs.subtitles.display()
        );
        return TOutcome::Failed(TFail::Unknown);
    }
    // From here on this run is the only writer of the entry (a run that was stopped can no longer write).
    let claim = Claim::new(&key);
    let mut cache = SubtitleCache::open(&cfg.dirs.subtitles, &key, &cfg.media);
    let duration = cfg.duration;
    let show = |cache: &SubtitleCache| {
        send(
            cfg,
            TranslateEvent::Covered {
                session: cfg.session,
                ranges: cache.covered().to_vec(),
            },
        );
        send(
            cfg,
            TranslateEvent::Track {
                session: cfg.session,
                srt: cache.srt_path().to_path_buf(),
            },
        )
    };
    let mut last_percent = logic::coverage_percent(cache.covered(), duration);
    send(
        cfg,
        TranslateEvent::Progress {
            session: cfg.session,
            percent: last_percent,
        },
    );
    if !cache.cues().is_empty() {
        show(&cache);
    }
    let mut idle_since: Option<Instant> = None;
    let mut failures = 0u32;
    let mut lines = 0usize;
    let mut began_translating: Option<Instant> = None;
    // Lines the model could not give back: how often each was tried, and what this run has given up on.
    let mut tries: HashMap<i64, u32> = HashMap::new();
    let mut given_up: Vec<(f64, f64)> = Vec::new();
    let generated_key = match &cfg.source {
        Source::Generated { key } => Some(key.as_str()),
        Source::Track(_) => None,
    };
    // The generated text is read again only when the generation says it grew.
    let mut text_version = u64::MAX;
    let mut text = Text {
        cues: Vec::new(),
        covered: Vec::new(),
        finished: false,
    };
    phase(cfg, TPhase::Translating);
    loop {
        if stopped(cfg) {
            return TOutcome::Cancelled;
        }
        let version = cfg.feed.version();
        if version != text_version {
            text_version = version;
            text = read_source(cfg, fixed.as_ref());
        }
        let mut blocked = cache.covered().to_vec();
        blocked.extend(logic::gaps(
            &merge_ranges(text.covered.clone(), planner::GAP_EPS),
            duration,
        ));
        blocked.extend(given_up.iter().copied());
        let blocked = merge_ranges(blocked, planner::GAP_EPS);
        let position = f64::from_bits(cfg.position.load(Ordering::SeqCst));
        let request = PlanRequest::new(position, duration, &blocked);
        let Some((start, end)) = planner::next_chunk(&request) else {
            // Finished text that was translated in full. A line given up on keeps the entry open, so that a
            // later run tries it again.
            if cache.is_complete(duration) || (text.finished && given_up.is_empty()) {
                return match claim.write(&cfg.stop, || cache.mark_complete()) {
                    None => TOutcome::Cancelled,
                    Some(result) => {
                        if let Err(e) = result {
                            log::warn!("translate: cannot mark the translation complete: {e}");
                        }
                        send(
                            cfg,
                            TranslateEvent::Progress {
                                session: cfg.session,
                                percent: 100,
                            },
                        );
                        TOutcome::Complete
                    }
                };
            }
            // Something is left that the model could not do: this run is done with it.
            if text.finished || generated_key.is_none() {
                send(
                    cfg,
                    TranslateEvent::Progress {
                        session: cfg.session,
                        percent: last_percent,
                    },
                );
                return TOutcome::UpTo;
            }
            // The generated text is ahead of the translation. While the generation goes on, wait for
            // more (the feed wakes this up when a chunk is added); when it has stopped and nothing new
            // came, everything there is has been translated.
            if let Some(key) = generated_key
                && !cfg.feed.active_for(key)
                && cfg.feed.version() == text_version
            {
                log::info!(
                    "translate: caught up with the generated subtitles, which are not being generated now"
                );
                return TOutcome::UpTo;
            }
            if idle_since.is_none() {
                phase(cfg, TPhase::Waiting);
            }
            let since = *idle_since.get_or_insert_with(Instant::now);
            if matches!(backend, Backend::Local { port: Some(_), .. })
                && since.elapsed() >= Duration::from_secs(IDLE_STOP_SECS)
            {
                log::info!(
                    "translate: idle for {} s, stopping llama-server",
                    since.elapsed().as_secs()
                );
                cfg.slot.kill();
                // In tests there is a second kind of backend, so the pattern can fail.
                #[allow(irrefutable_let_patterns)]
                if let Backend::Local { port, .. } = backend {
                    *port = None;
                }
            }
            cfg.feed
                .wait_change(text_version, Duration::from_millis(250));
            continue;
        };
        if idle_since.take().is_some() {
            phase(cfg, TPhase::Translating);
        }
        let inside: Vec<Cue> = text
            .cues
            .iter()
            .filter(|c| c.start >= start - 0.01 && c.start < end)
            .cloned()
            .collect();
        if inside.is_empty() {
            match claim.write(&cfg.stop, || cache.add_chunk((start, end), Vec::new())) {
                None => return TOutcome::Cancelled,
                Some(Err(e)) => {
                    log::warn!("translate: cannot save the translation: {e}");
                    return TOutcome::Failed(TFail::Unknown);
                }
                Some(Ok(())) => {}
            }
            continue;
        }
        let before: Vec<Cue> = {
            let earlier: Vec<&Cue> = text
                .cues
                .iter()
                .filter(|c| c.start < start - 0.01)
                .collect();
            earlier[earlier.len().saturating_sub(CONTEXT_LINES)..]
                .iter()
                .map(|c| (*c).clone())
                .collect()
        };
        let client = match backend {
            #[cfg(test)]
            Backend::Fixed(client) => client.clone(),
            Backend::Local { exe, plan, port } => {
                let port = match *port {
                    Some(p) if !cfg.slot.exited() => p,
                    _ => match start_llama(cfg, exe, *plan) {
                        Ok(p) => {
                            *port = Some(p);
                            phase(cfg, TPhase::Translating);
                            p
                        }
                        Err(outcome) => return outcome,
                    },
                };
                let transport: Arc<dyn HttpTransport> = Arc::new(LocalHttp);
                let mut client = ChatClient::new(
                    transport,
                    &format!("http://127.0.0.1:{port}"),
                    plan.model.id(),
                );
                client.timeout = Duration::from_secs(180);
                client
            }
        };
        began_translating.get_or_insert_with(Instant::now);
        let took = Instant::now();
        let translated =
            match client.translate_cues_detailed(&before, &inside, &cfg.target_name, |_| {}) {
                Ok(cues) => cues,
                Err(_) if stopped(cfg) => return TOutcome::Cancelled,
                Err(e) => {
                    let fail = logic::translate_failure(&e);
                    failures += 1;
                    // The text of the error, never the answer of the service: it may repeat what was sent.
                    log::warn!(
                        "translate: request failed ({failures}): {}",
                        logic::describe_failure(&e)
                    );
                    if logic::is_final(fail) || failures >= 3 {
                        return TOutcome::Failed(TFail::Service(fail));
                    }
                    if let Backend::Local { port, .. } = backend
                        && cfg.slot.exited()
                    {
                        *port = None;
                    }
                    nap(cfg, Duration::from_secs(2));
                    continue;
                }
            };
        failures = 0;
        lines += translated.len();
        log::debug!(
            "translate: {start:.1}-{end:.1} s, {} lines in {:.2} s",
            translated.len(),
            took.elapsed().as_secs_f64()
        );
        // Only what was translated counts as done: the rest keeps its text in the track and is tried
        // again, in this run a couple of times and in a later one after that.
        let failed: Vec<(f64, f64)> = translated
            .iter()
            .filter(|t| !t.done)
            .map(|t| (t.cue.start, t.cue.end))
            .collect();
        for &(s, e) in &failed {
            let tried = tries.entry((s * 1000.0).round() as i64).or_insert(0);
            *tried += 1;
            if *tried >= MAX_LINE_TRIES {
                log::warn!("translate: giving up on the line at {s:.1} s for now");
                given_up.push((s, e));
            }
        }
        let done = logic::done_ranges((start, end), &failed);
        let cues: Vec<Cue> = translated.into_iter().map(|t| t.cue).collect();
        let saved = claim.write(&cfg.stop, || {
            // A translation is in the target language by definition: settled from the start.
            cache.lock_language(&cfg.target);
            cache.set_model(catalog::TranslationModel::Light.id());
            cache.remove_cues_in((start, end));
            cache.add_chunk_ranges(&done, cues)
        });
        match saved {
            None => return TOutcome::Cancelled,
            Some(Err(e)) => {
                log::warn!("translate: cannot save the translation: {e}");
                return TOutcome::Failed(TFail::Unknown);
            }
            Some(Ok(())) => {}
        }
        let percent = logic::coverage_percent(cache.covered(), duration);
        if percent != last_percent {
            last_percent = percent;
            send(
                cfg,
                TranslateEvent::Progress {
                    session: cfg.session,
                    percent,
                },
            );
        }
        show(&cache);
        if let Some(t) = began_translating {
            let secs = t.elapsed().as_secs_f64();
            if secs > 0.0 {
                log::debug!(
                    "translate: {lines} lines so far, {:.2} lines/s",
                    lines as f64 / secs
                );
            }
        }
    }
}
