//! The event thread: mpv events, property changes, end of file and saving the resume position.

use super::*;

impl Shared {
    pub(super) fn call_listener<F: FnOnce(&dyn PlayerListener)>(&self, what: &str, f: F) {
        guarded(what, || f(self.listener.as_ref()));
    }

    pub(super) fn notify_state(&self) {
        lock(&self.position_pace).notified(Instant::now());
        let snapshot = lock(&self.state).clone();
        self.call_listener("on_state_changed", |l| l.on_state_changed(snapshot));
    }

    pub(super) fn record_resume(&self, f: &FileCtx) {
        // Only while the player waits: once it plays, its own position counts, however it was started.
        let elsewhere = f.elsewhere.filter(|_| lock(&self.state).paused);
        let blocked = match elsewhere {
            Some(_) => !f.loaded,
            None => f.blocks_resume(),
        };
        if blocked || !lock(&self.settings).remember_position {
            return;
        }
        let (Some(key), Some(kind)) = (f.key.as_deref(), f.kind) else {
            return;
        };
        let (position, duration, address_seekable) = {
            let st = lock(&self.state);
            (
                elsewhere.unwrap_or(st.position),
                st.duration,
                st.address_seekable,
            )
        };
        if (f.address.is_none() || address_seekable)
            && self
                .resume_rules(MediaProfile::for_kind(kind))
                .accepts_duration(duration)
            && position.is_finite()
            && position >= 0.0
        {
            lock(&self.resume).set(key, position, duration);
        }
    }

    pub(super) fn flush_resume(&self) {
        if let Err(e) = lock(&self.resume).flush() {
            log::warn!("cannot save resume data: {e}");
        }
    }

    pub(super) fn save_resume(&self) {
        self.record_resume(&lock(&self.file));
        self.flush_resume();
    }

    pub(super) fn stop_and_save(&self) {
        {
            let f = lock(&self.file);
            self.close_hdr();
            if self.stop.swap(true, Ordering::SeqCst) {
                return;
            }
            self.record_resume(&f);
        }
        self.cancel_level_track();
        self.cancel_blend();
        self.flush_resume();
    }

    pub(super) fn run(self: Arc<Self>) {
        let mut last_save = Instant::now();
        while !self.stop.load(Ordering::SeqCst) {
            let timeout = {
                let ss = lock(&self.slideshow);
                match ss.deadline() {
                    Some(at) => at
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(500)),
                    None => Duration::from_millis(500),
                }
            };
            let timeout = match lock(&self.position_pace).wait(Instant::now()) {
                Some(left) => timeout.min(left),
                None => timeout,
            };
            let timeout = match lock(&self.sharper).settle_at {
                Some(at) => timeout.min(at.saturating_duration_since(Instant::now())),
                None => timeout,
            };
            let timeout = match self.rotation_deadline() {
                Some(at) => timeout.min(at.saturating_duration_since(Instant::now())),
                None => timeout,
            };
            {
                let mut w = lock(&self.wake);
                if !*w && !timeout.is_zero() {
                    w = self
                        .wake_cv
                        .wait_timeout(w, timeout)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                *w = false;
            }
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            // A panic in one turn must not end the thread: no event would reach the apps again.
            guarded("the event loop", || self.turn(&mut last_save));
        }
    }

    /// One pass over what mpv reported and what the player has scheduled.
    fn turn(self: &Arc<Self>, last_save: &mut Instant) {
        let mut dirty = false;
        loop {
            match self.mpv.wait_event(Duration::ZERO) {
                MpvEvent::None => break,
                MpvEvent::Shutdown => {
                    self.stop_and_save();
                    break;
                }
                ev => self.handle(ev, &mut dirty),
            }
        }
        // After the mpv events that were waiting: a model that opened replaced their file.
        dirty |= self.check_model_loaded();
        if dirty
            || self.state_dirty.swap(false, Ordering::SeqCst)
            || lock(&self.position_pace).flush_due(Instant::now())
        {
            self.notify_state();
        }
        self.check_slideshow();
        self.check_sharper();
        self.check_prefetch();
        self.check_development();
        self.check_hdr();
        self.check_hdr_notice();
        self.check_rotation_save();
        self.check_edit();
        self.start_level_track();
        let notice = lock(&self.projection_notice).take();
        if let Some((generation, p)) = notice
            && generation == lock(&self.file).generation
        {
            self.call_listener("on_projection_changed", |l| l.on_projection_changed(p));
        }
        self.expire_guard();
        self.watch_speed();
        self.check_bitstream();
        if last_save.elapsed() >= SAVE_INTERVAL {
            *last_save = Instant::now();
            let paused = lock(&self.state).paused;
            if paused {
                self.flush_resume();
            } else {
                self.save_resume();
            }
        }
    }

    /// Asks the host of the render API to draw again: the picture it projects changed (the level)
    /// though mpv has no new frame. The shader path needs nothing (the view thread pushes the
    /// options and mpv redraws).
    pub(super) fn repaint(&self) {
        if let Some(host) = lock(&self.render_host).as_ref() {
            guarded("RenderHost::on_frame_ready", || host.on_frame_ready());
        }
    }

    fn expire_guard(&self) {
        let mut f = lock(&self.file);
        if f.guard.is_some_and(|(_, at)| at.elapsed() > RESUME_GUARD) {
            f.guard = None;
        }
    }

    /// One mpv event. Events about the file a 3D model replaced are dropped; one that was being handled
    /// while the model opened may have written the state of that file, which is put back afterwards.
    fn handle(&self, ev: MpvEvent, dirty: &mut bool) {
        let epoch = self.model_epoch.load(Ordering::SeqCst);
        self.handle_event(ev, dirty);
        if self.model_epoch.load(Ordering::SeqCst) != epoch {
            self.reassert_model_state();
            *dirty = true;
        }
    }

    fn handle_event(&self, ev: MpvEvent, dirty: &mut bool) {
        // Kept also while a clip plays or a 3D model is open: the next file starts from what the output is then.
        if let MpvEvent::PropertyChange { name, value, .. } = &ev
            && name == "audio-out-params/format"
        {
            let passthrough = bitstream_output(value.as_str()) && !self.output_is_null();
            self.output_is_bitstream
                .store(passthrough, Ordering::SeqCst);
        }
        // While a 3D model is open the events of mpv are about a file that is gone.
        if super::model_view::ignored_while_model_open(&ev) && self.model_open() {
            return;
        }
        match ev {
            MpvEvent::StartFile => {
                self.reset_bitstream();
                let mut f = lock(&self.file);
                f.loaded = false;
                f.slideshow_shown = false;
                f.observed_tracks = None;
                let mut st = lock(&self.state);
                st.position = 0.0;
                st.duration = 0.0;
                st.address_seekable = false;
                st.address_preview = false;
                st.audio_passthrough = false;
                st.eof_reached = false;
                st.audio_track = None;
                st.subtitle_track = None;
                st.secondary_subtitle_track = None;
                st.buffered = 0.0;
                st.motion = false;
                *dirty = true;
            }
            MpvEvent::Hook { name, id } => {
                if name == HOOK_PRELOADED
                    && catch_unwind(AssertUnwindSafe(|| self.on_preloaded())).is_err()
                {
                    log::error!("panic in the {name} hook");
                }
                // Always release mpv, whatever happened above.
                if let Err(e) = self.mpv.hook_continue(id) {
                    log::warn!("cannot continue hook {name}: {e}");
                }
            }
            MpvEvent::FileLoaded => {
                self.on_file_loaded();
                *dirty = true;
            }
            MpvEvent::EndFile { reason, error } => self.on_end_file(reason, error, dirty),
            MpvEvent::PlaybackRestart => {
                // Tell the listener first: it marks the first frame, and the property read below
                // is a round trip to mpv's busy playloop.
                if !self.motion_plays() {
                    self.call_listener("on_playback_restarted", |l| l.on_playback_restarted());
                }
                // The speed window starts again after every seek and start. A restart before the file
                // loaded belongs to the previous file.
                {
                    let mut f = lock(&self.file);
                    let loaded = f.loaded;
                    if let Some(w) = f.watch.as_mut() {
                        w.started |= loaded;
                        w.window.clear();
                    }
                }
                self.refresh_dialogue_filter();
                // Every restart is a completed seek (or the start of playback): refresh the position
                // even when a seek flag was already consumed by an earlier restart, because mpv does
                // not reliably emit a time-pos change after a seek while paused and back-to-back
                // seeks can leave `seek_flag` set only once. A pending resume guard owns the position:
                // the restart of the load's own seek to the stored position may still report the
                // start, so the position is left alone while the guard runs. The level follows the
                // reported time either way: it is the frame on screen.
                let (seeked, guarded, suppress_pos, is_image, first_image_frame, min_dur) = {
                    let mut f = lock(&self.file);
                    let is_image = f.is_image();
                    let first_image_frame = if f.loaded && is_image && !f.slideshow_shown {
                        f.slideshow_shown = true;
                        true
                    } else {
                        false
                    };
                    let min_dur = if first_image_frame {
                        f.image_min_duration()
                    } else {
                        Duration::ZERO
                    };
                    (
                        std::mem::take(&mut f.seek_flag),
                        f.guard.is_some(),
                        is_image && !f.image_has_timeline(),
                        is_image,
                        first_image_frame,
                        min_dur,
                    )
                };
                if is_image && let Ok(params) = self.mpv.get_property_node("video-params") {
                    self.on_video_params(&params, true);
                }
                if first_image_frame {
                    let mut ss = lock(&self.slideshow);
                    if ss.is_running() {
                        ss.shown(Instant::now(), min_dur);
                    }
                }
                if !suppress_pos && let Ok(pos) = self.mpv.get_property_f64("time-pos") {
                    if !guarded {
                        lock(&self.state).position = pos;
                        *dirty = true;
                    }
                    // A seek lands on a new moment of the ride: level it at once.
                    let generation = lock(&self.file).generation;
                    self.follow_level(generation, pos);
                }
                if seeked {
                    self.save_resume();
                }
            }
            MpvEvent::PropertyChange { name, value, .. } => {
                if name == "track-list" {
                    self.on_track_list(&value);
                } else if name == "osd-dimensions" {
                    self.on_osd_dimensions(&value);
                } else if name == "video-params" {
                    self.on_video_params(&value, false);
                } else if name.starts_with("video-params/") {
                    self.sync_log_range();
                } else if self.on_property(&name, &value) {
                    *dirty = true;
                }
                if matches!(name.as_str(), "pause" | "speed")
                    && let Some(w) = lock(&self.file).watch.as_mut()
                {
                    w.window.clear();
                }
                if matches!(
                    name.as_str(),
                    "aid" | AUDIO_SOURCE_CHANNELS | AUDIO_OUTPUT_CHANNELS
                ) {
                    if name == "aid" {
                        lock(&self.file).bitstream.rearm();
                    }
                    self.refresh_dialogue_filter();
                }
            }
            MpvEvent::LogMessage {
                prefix,
                level,
                text,
            } => {
                log::log!(
                    target: "mpv",
                    log_level(&level),
                    "[{prefix}] {}",
                    crate::media::address::redact_text(text.trim_end())
                );
            }
            MpvEvent::CommandReply {
                reply_id,
                error: Some(e),
            } => {
                log::warn!("async mpv command {reply_id} failed: {e}");
            }
            _ => {}
        }
    }

    fn on_property(&self, name: &str, value: &MpvNode) -> bool {
        if self.motion_event(name, value) {
            return false;
        }
        // Read file-scoped facts before locking state (lock order: file, then state).
        let (identity, is_image, image_timeline) = match name {
            "path" | "time-pos" | "duration" => {
                let f = lock(&self.file);
                (
                    (name == "path").then(|| f.source_path()).flatten(),
                    f.is_image(),
                    f.image_has_timeline(),
                )
            }
            _ => (None, false, false),
        };
        if name == "duration" && is_image {
            return false;
        }
        if name == "time-pos" && is_image && !image_timeline {
            return false;
        }
        if name == "pause" && matches!(value, MpvNode::Flag(false)) {
            lock(&self.file).goes_on_here();
        }
        let mut notify_eof = false;
        let mut save_now = false;
        let mut rearm_watch = false;
        {
            let mut st = lock(&self.state);
            match (name, value) {
                ("time-pos", MpvNode::Double(v)) => {
                    st.position = *v;
                    drop(st);
                    let generation = {
                        let mut f = lock(&self.file);
                        if f.guard.is_some_and(|(target, _)| (*v - target).abs() < 5.0) {
                            f.guard = None;
                        }
                        f.generation
                    };
                    self.follow_level(generation, *v);
                    return lock(&self.position_pace).position_changed(Instant::now());
                }
                ("duration", MpvNode::Double(v)) => st.duration = *v,
                ("pause", MpvNode::Flag(v)) => {
                    save_now = *v && !st.paused;
                    st.paused = *v;
                }
                // The state shows the user's volume, not the faded output mpv reports.
                ("volume", MpvNode::Double(_)) => st.volume = lock(&self.volume).user(),
                ("mute", MpvNode::Flag(v)) => st.muted = *v,
                ("speed", MpvNode::Double(v)) => st.speed = *v,
                ("audio-out-params/format", _) => {
                    let passthrough = self.output_is_bitstream.load(Ordering::SeqCst);
                    if passthrough == st.audio_passthrough {
                        return false;
                    }
                    st.audio_passthrough = passthrough;
                    log::debug!("audio passthrough active: {passthrough}");
                }
                ("aid", v) => st.audio_track = track_id(v),
                ("sid", v) => st.subtitle_track = track_id(v),
                ("secondary-sid", v) => st.secondary_subtitle_track = track_id(v),
                ("eof-reached", MpvNode::Flag(v)) => {
                    st.eof_reached = *v;
                    notify_eof = *v;
                    rearm_watch = !*v;
                }
                ("paused-for-cache", MpvNode::Flag(v)) => st.buffering = *v,
                ("demuxer-cache-time", MpvNode::Double(v)) => {
                    if (*v - st.buffered).abs() < 0.5 {
                        return false;
                    }
                    st.buffered = *v;
                }
                ("path", MpvNode::String(v)) => {
                    st.path = Some(identity.unwrap_or_else(|| v.clone()))
                }
                ("path", MpvNode::None) => st.path = None,
                _ => return false,
            }
        }
        if rearm_watch {
            // Playing again after the end (a seek back): the speed watch looks at it again.
            let mut f = lock(&self.file);
            f.playing_again();
            if let Some(w) = f.watch.as_mut() {
                w.ended = false;
                w.window.clear();
            }
        }
        if save_now {
            self.save_resume();
        }
        if notify_eof {
            self.on_eof();
        }
        true
    }

    /// Playback reached the end of the file (`keep-open` keeps the player alive on the last frame).
    fn on_eof(&self) {
        let is_image = {
            let mut f = lock(&self.file);
            if !f.loaded {
                return;
            }
            // The speed watch rests at every end, also at one reached again after a seek back
            // (the listener hears of the first only).
            if let Some(w) = f.watch.as_mut() {
                w.ended = true;
            }
            f.reached_end();
            if f.eof_notified {
                return;
            }
            f.eof_notified = true;
            if let Some(key) = f.key.as_deref() {
                lock(&self.resume).clear_position(key);
            }
            f.is_image()
        };
        if is_image {
            return;
        }
        self.flush_resume();
        // A Blender file is being made ready: going on to the next file would stop Blender. The file
        // that ended stays on its last frame until the model shows.
        if self.hold_end_of_file_for_blend() {
            return;
        }
        if lock(&self.slideshow).is_running() && self.slideshow_step() {
            return;
        }
        self.call_listener("on_end_of_file", |l| l.on_end_of_file(EndReason::Eof));
    }

    fn on_end_file(&self, reason: EndFileReason, error: Option<String>, dirty: &mut bool) {
        // The end of a file a 3D model replaced is not the model's.
        if self.model_open() {
            return;
        }
        match reason {
            EndFileReason::Eof => self.on_eof(),
            EndFileReason::Error => {
                self.clear_log_colors();
                self.clear_finished_edit();
                let (was_loaded, recovered) = {
                    let mut f = lock(&self.file);
                    let was_loaded = std::mem::replace(&mut f.loaded, false);
                    (
                        was_loaded,
                        self.recover_from_failed_preview(&mut f, was_loaded),
                    )
                };
                if recovered {
                    *dirty = true;
                    return;
                }
                lock(&self.image_view).loaded = false;
                let msg = error.unwrap_or_else(|| "unknown error".to_string());
                // A file that stops in the middle (a disk or a share that went away) stays with its
                // error: the next one would fail too. A running slideshow goes on in its own way.
                let slideshow = lock(&self.slideshow).is_running();
                if !was_loaded && !slideshow && self.open_after_failed() {
                    let message = format!("cannot play file: {msg}");
                    self.call_listener("on_file_skipped", |l| l.on_file_skipped(message));
                    *dirty = true;
                    return;
                }
                self.hand_over_ends();
                let network = lock(&self.file).address.is_some();
                self.call_listener("on_error", |l| {
                    if network {
                        l.on_address_error(format!("cannot play network address: {msg}"));
                    } else {
                        l.on_error(format!("cannot play file: {msg}"));
                    }
                });
                self.call_listener("on_end_of_file", |l| l.on_end_of_file(EndReason::Error));
                let mut ss = lock(&self.slideshow);
                if ss.is_running() {
                    ss.shown(Instant::now(), Duration::ZERO);
                }
            }
            EndFileReason::Quit => {
                self.call_listener("on_end_of_file", |l| l.on_end_of_file(EndReason::Quit));
            }
            // Stop is caused by our own loadfile/replace; nothing to report.
            EndFileReason::Stop | EndFileReason::Redirect | EndFileReason::Unknown(_) => {}
        }
        *dirty = true;
    }

    /// FILE_LOADED publishes the information prepared by the hook unless another load superseded it.
    ///
    /// mpv's playback thread now opens the decoders and the audio output (about 100 ms), and every
    /// call to it waits for them. So what the listener needs was read in the hook or observed, and
    /// mpv is asked only for a file that has something to put back.
    fn on_file_loaded(&self) {
        let loaded_at = Instant::now();
        let info = {
            let mut f = lock(&self.file);
            // A file that a 3D model replaced meanwhile is not announced.
            if self.model_open() {
                return;
            }
            let Some(PendingLoad {
                mut info,
                address_seekable,
                address_preview,
            }) = f.pending.take()
            else {
                return;
            };
            info.loaded_at = loaded_at;
            f.skipped = 0;
            // Tracks added between the hook and now (sub-auto) are already in the observed list.
            if let Some(t) = &f.observed_tracks
                && !t.is_empty()
            {
                info.tracks = t.clone();
            }
            if info.video_width == 0 && MediaProfile::for_kind(info.kind).picture {
                // Rare: the demuxer gave no size. Only this case asks mpv synchronously.
                info.video_width = self.mpv.get_property_i64("width").unwrap_or(0).max(0) as u32;
                info.video_height = self.mpv.get_property_i64("height").unwrap_or(0).max(0) as u32;
            }
            f.loaded = true;
            f.loaded_at = Some(loaded_at);
            f.kind = Some(info.kind);
            f.eof_notified = false;
            f.at_end = false;
            f.tracks = info.tracks.clone();
            let wake_image = {
                let mut iv = lock(&self.image_view);
                if iv.generation == f.generation {
                    iv.loaded = true;
                    if iv.is_image
                        && iv.image_size.is_none()
                        && info.video_width > 0
                        && info.video_height > 0
                        && iv.set_oriented_size(
                            (f64::from(info.video_width), f64::from(info.video_height)),
                            info.video_rotation,
                        )
                        && iv.can_apply()
                    {
                        iv.dirty = true;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if wake_image {
                self.wake_view();
            }
            // No change is reported when the output stays as the previous file left it.
            let passthrough = self.output_is_bitstream.load(Ordering::SeqCst);
            let mut st = lock(&self.state);
            log::debug!(
                "playback loaded: address={} seekable={} speed={}x audio_passthrough={passthrough}",
                f.address.is_some(),
                address_seekable,
                st.speed
            );
            st.address_seekable = address_seekable;
            st.address_preview = address_preview;
            st.audio_passthrough = passthrough;
            if info.path.is_empty() {
                info.path = st.path.clone().unwrap_or_default();
                if MediaProfile::for_kind(info.kind).resume != ResumePolicy::Never {
                    f.key = source_key(Path::new(&info.path)).ok();
                }
            }
            if !info.path.is_empty() {
                st.path = Some(info.path.clone());
            }
            if info.duration > 0.0 {
                st.duration = info.duration;
            }
            if let Some((start, _)) = f.guard {
                st.position = start;
            }
            if let Some(c) = f.chosen.take() {
                st.audio_track = c.audio;
                st.subtitle_track = c.subtitle;
            }
            drop(st);
            // A levelled Insta360 picture gets its continuous level built in the background,
            // unless the preview carried the original's.
            let wants_track = {
                let v = lock(&self.v360);
                v.detected
                    .is_some_and(|p| p.kind == ProjectionKind::DualFisheye)
                    && v.track.as_ref().is_none_or(|(g, _)| *g != f.generation)
            };
            if wants_track && let Some(source) = f.level_source.clone() {
                f.level_request = Some((f.generation, source));
            }
            // Put back under the lock that marked the file loaded, so neither another load nor a
            // loop the user sets meanwhile meets it half done, and before the listener hears of the
            // file, so no command it sends meets the preview (or the original loaded again) without
            // the loop and subtitles it had. The subtitles reach the listener as a track change
            // after this event.
            let carried = f
                .preview
                .as_mut()
                .and_then(|p| p.carried.take())
                .or_else(|| f.returned.as_mut().and_then(|r| r.carried.take()));
            let put_back = carried.is_some();
            if let Some(carried) = carried {
                carried.apply(&self.mpv);
            }
            // Otherwise the tracks are the ones chosen in the hook.
            if let Some(key) = f.key.as_deref()
                && (put_back || lock(&self.resume).subtitle_preferences(key).has_tracks())
            {
                let (primary, secondary) = self.restore_subtitles(key, &f);
                let mut st = lock(&self.state);
                st.subtitle_track = primary;
                st.secondary_subtitle_track = secondary;
            }
            (info, f.generation, f.log_notice.take())
        };
        let (info, generation, log_notice) = info;
        self.call_listener("on_file_loaded", |l| l.on_file_loaded(info));
        // The picture exists now, so its declared range is known.
        self.sync_log_range();
        if let Some((file, reason)) = log_notice {
            self.call_listener("on_log_colors_unavailable", |l| {
                l.on_log_colors_unavailable(file, reason)
            });
        }
        let notice = {
            let mut f = lock(&self.file);
            f.generation == generation && std::mem::take(&mut f.slow_notice_pending)
        };
        if notice {
            self.notify_slow(generation);
        }
    }

    /// `track-list` changed: remember it, and tell the listener when the loaded file's tracks differ
    /// from what it knows.
    fn on_track_list(&self, value: &MpvNode) {
        let (insta, image) = {
            let f = lock(&self.file);
            (f.insta, f.is_image())
        };
        let tracks = visible_tracks(parse_tracks(value), insta, image);
        let changed = {
            let mut f = lock(&self.file);
            // The added subtitles of a loaded preview, for the original if the preview fails.
            if f.loaded
                && let Some(p) = f.preview.as_mut()
            {
                p.holds.subtitles = external_subtitles(value);
            }
            f.observed_tracks = Some(tracks.clone());
            let changed = f.loaded && f.tracks != tracks;
            if changed {
                f.tracks = tracks.clone();
            }
            changed
        };
        if changed {
            self.call_listener("on_tracks_changed", |l| l.on_tracks_changed(tracks));
        }
    }
}
