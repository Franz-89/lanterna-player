//! The Insta360 slow-playback watch and the switch to the low-resolution preview.

use super::load::LoadPlan;
use super::*;

/// Readings of the playback clock of a merged Insta360 file.
pub(super) struct SpeedWatch {
    pub(super) generation: u64,
    /// The file showed its first frame: readings before it measure loading, not playback.
    pub(super) started: bool,
    /// The file reached its end: nothing plays until a seek takes it back.
    pub(super) ended: bool,
    pub(super) window: Window,
    last_read: Option<Instant>,
    /// The last `frame-drop-count` read, kept for a reading whose property read fails.
    last_dropped: f64,
}

/// What survives the change from an Insta360 file to its LRV preview.
pub(super) struct PreviewSwitch {
    /// The original file: its path is what the listener, the resume store and the playlist see.
    pub(super) identity: String,
    /// Size of the original's picture, so the window does not resize.
    pub(super) size: Option<(u32, u32)>,
    pub(super) missing_twin: bool,
    pub(super) missing_lens: bool,
    /// mpv drops it with the original file; put back once the preview has loaded.
    pub(super) carried: Option<Carried>,
    /// The A-B loop and added subtitles the preview holds now (the carried ones, then the user's
    /// changes), handed back to the original if the preview fails.
    pub(super) holds: Carried,
    /// How the original was opened and where it was, to load it again if the preview fails.
    original: insta360_open::OpenPlan,
    position: f64,
    /// What the casting table is told about the original (the preview's own properties describe
    /// another file). `None` when it could not be read.
    pub(super) cast: Option<crate::cast::CastMedia>,
}

impl SpeedWatch {
    pub(super) fn new(generation: u64) -> Self {
        SpeedWatch {
            generation,
            started: false,
            ended: false,
            window: Window::default(),
            last_read: None,
            last_dropped: 0.0,
        }
    }
}

/// How often the watch reads mpv.
const WATCH_INTERVAL: Duration = Duration::from_millis(250);

impl Shared {
    /// Samples the playback clock of a merged Insta360 file while it plays, and acts once when the
    /// PC falls behind. The X5 can play in real time for several seconds before it falls behind, so
    /// the watch runs as long as the file plays.
    pub(super) fn watch_speed(&self) {
        let generation = {
            let f = lock(&self.file);
            match &f.watch {
                Some(w)
                    if f.loaded
                        && w.started
                        && !w.ended
                        && w.last_read.is_none_or(|t| t.elapsed() >= WATCH_INTERVAL) =>
                {
                    w.generation
                }
                _ => return,
            }
        };
        let (paused, buffering, speed) = {
            let st = lock(&self.state);
            (st.paused, st.buffering, st.speed)
        };
        // While a seek runs mpv reports its target as the playback time; waiting for the network or
        // a disk is not this PC's decoding speed.
        let playing =
            !paused && !buffering && self.mpv.get_property_bool("seeking").is_ok_and(|s| !s);
        let sample = playing
            .then(|| {
                let playback = self.mpv.get_property_f64("playback-time").ok()?;
                // Taken after the read, which waits while mpv is busy with a frame.
                let wall = monotonic_seconds();
                let avsync = self.mpv.get_property_f64("avsync").unwrap_or(0.0);
                // The count is cumulative; when the read fails keep the previous value so a failed
                // read does not look like a reset.
                let dropped = self
                    .mpv
                    .get_property_f64("frame-drop-count")
                    .unwrap_or_else(|_| {
                        lock(&self.file)
                            .watch
                            .as_ref()
                            .map_or(0.0, |w| w.last_dropped)
                    });
                Some(Sample {
                    wall,
                    playback,
                    avsync,
                    speed,
                    dropped,
                })
            })
            .flatten();
        let verdict = {
            let mut f = lock(&self.file);
            let Some(w) = f.watch.as_mut().filter(|w| w.generation == generation) else {
                return;
            };
            w.last_read = Some(Instant::now());
            let Some(s) = sample else {
                // Not playing (or no clock): the window starts again when playback does.
                w.window.clear();
                return;
            };
            w.last_dropped = s.dropped;
            let verdict = w.window.push(s);
            if verdict == Verdict::TooSlow {
                log::info!("this PC plays the Insta360 file at less than real time");
                // Acted on once per opened file.
                f.watch = None;
            }
            verdict
        };
        if verdict == Verdict::TooSlow {
            self.on_too_slow(generation);
        }
    }

    /// The PC cannot play the Insta360 file of `generation` in real time: switch to its LRV preview
    /// when one sits next to it (same position, same view direction), else keep playing and tell the
    /// listener. The verdict can arrive after another file was loaded: it is dropped then.
    pub(super) fn on_too_slow(&self, generation: u64) {
        let Some(plan) = ({
            let mut f = lock(&self.file);
            // A verdict about a file that is gone, or about one whose preview already failed (the
            // notice was given then), does nothing.
            if f.generation != generation || f.preview_failed {
                return;
            }
            // Acted on once per opened file, whoever decided.
            f.watch = None;
            f.merged_plan.clone()
        }) else {
            return;
        };
        if !self.switch_to_preview(&plan, generation) {
            self.notify_slow(generation);
        }
    }

    /// Tells the listener that playback is slow, unless the file changed since the verdict.
    pub(super) fn notify_slow(&self, generation: u64) {
        if lock(&self.file).generation == generation {
            self.call_listener("on_slow_playback", |l| l.on_slow_playback());
        }
    }

    /// True when the LRV preview of the file `plan` opened (`generation`) is now loading.
    fn switch_to_preview(&self, plan: &insta360_open::OpenPlan, generation: u64) -> bool {
        // The preview was found when the file was opened: no disk is read here.
        let Some(lrv) = plan.preview.clone() else {
            return false;
        };
        // The preview is one picture with both circles: no graph, only the start position.
        let mut preview_plan = insta360_open::OpenPlan {
            main: lrv.clone(),
            options: String::new(),
            missing_twin: false,
            missing_lens: false,
            merged_size: None,
            merged: false,
            preview: None,
            default_audio: None,
            eac: false,
        };
        // Read before the file lock: no lock is held while mpv is asked.
        let cast = self.read_cast_media().ok();
        let mut f = lock(&self.file);
        if f.generation != generation || f.preview.is_some() || f.preview_failed || !f.loaded {
            return false;
        }
        // Read under the file lock, which `set_ab_loop` holds while it changes the loop, so the two
        // ends read belong to one loop.
        let carried = Carried::read(&self.mpv);
        // The path as mpv reports it for the loaded file, which is what the listener was told.
        let (position, reported) = {
            let st = lock(&self.state);
            (st.position.max(0.0), st.path.clone())
        };
        let Some(identity) = reported.or_else(|| path_str(&plan.main).ok().map(str::to_owned))
        else {
            return false;
        };
        preview_plan.options = format!("start={position:.3}");
        let (size, missing_twin, missing_lens) =
            (f.insta.size, f.insta.missing_twin, f.insta.missing_lens);
        let (track, dynamic) = {
            let v = lock(&self.v360);
            (
                v.track
                    .clone()
                    .filter(|(g, _)| *g == generation)
                    .map(|(_, t)| t),
                v.dynamic,
            )
        };
        let playlist = None;
        // The manual projection choice belongs to the recording, not to the file mpv plays: it
        // stays, and so does a choice made while the preview loads.
        if let Err(e) = self.load_file(&mut f, &lrv, playlist, LoadPlan::single(preview_plan), true)
        {
            log::warn!("cannot switch to the preview {}: {e}", lrv.display());
            return false;
        }
        // The preview is the same recording on the same clock: it keeps the original's track (and,
        // when the original had no fixed level, the level from it once its metadata is read).
        if let Some(track) = track {
            let mut v = lock(&self.v360);
            v.track = Some((f.generation, track));
            v.dynamic = dynamic;
            v.follow_track(f.generation, position);
        }
        f.preview = Some(PreviewSwitch {
            identity,
            size,
            missing_twin,
            missing_lens,
            holds: carried.clone(),
            carried: Some(carried),
            original: plan.clone(),
            position,
            cast,
        });
        true
    }

    /// The LRV preview failed to load (or to play): load the original again at the same position and
    /// tell the listener that playback is slow, once the file has loaded. The preview is not tried a
    /// second time for this file. False when no preview was playing or the original cannot be loaded.
    /// `loaded`: the preview had loaded before it failed (its position is then the failure position).
    /// Runs under the file lock taken by the caller, which read `loaded` under the same lock.
    pub(super) fn recover_from_failed_preview(&self, f: &mut FileCtx, loaded: bool) -> bool {
        let Some(p) = f.preview.as_mut() else {
            return false;
        };
        let mut plan = p.original.clone();
        // What the preview holds now: the original's loop and subtitles, with the changes made
        // while the preview played.
        let returned = Returned {
            carried: Some(p.holds.clone()),
        };
        let position = if loaded {
            lock(&self.state).position.max(0.0)
        } else {
            p.position
        };
        let main = plan.main.clone();
        plan.options = format!("{},start={position:.3}", plan.options);
        log::warn!(
            "the LRV preview cannot play: loading {} again at {position:.1} s",
            main.display()
        );
        // As for the preview: the projection choice made on the recording stays with it.
        if let Err(e) = self.load_file(f, &main, None, LoadPlan::single(plan), true) {
            log::warn!("cannot load the original again: {e}");
            return false;
        }
        // The slow verdict was acted on: no second one, no second preview.
        f.watch = None;
        f.preview_failed = true;
        f.position_carried = true;
        f.slow_notice_pending = true;
        f.returned = Some(returned);
        true
    }
}
