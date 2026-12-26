//! The state shared between the API thread and the event thread.

use super::*;

#[derive(Default)]
pub(super) struct FileCtx {
    pub(super) playlist: Option<FolderPlaylist>,
    /// Entries of a selection in a row that could not be opened since the last step, pick or load that
    /// worked (see `give_way.rs`).
    pub(super) skipped: usize,
    pub(super) address: Option<String>,
    /// The first file of an EDL timeline, and the optional start of the part explicitly opened.
    pub(super) joined_path: Option<String>,
    pub(super) joined_start: Option<f64>,
    /// The parts of a joined recording, else empty.
    pub(super) joined_parts: Vec<PathBuf>,
    pub(super) carry_speed: bool,
    pub(super) repeat: Repeat,
    pub(super) shuffle: bool,
    pub(super) key: Option<String>,
    /// Incremented on each load request, so work done in a superseded hook is discarded.
    pub(super) generation: u64,
    /// Counts the loads of another file (not those that stand in for the open one).
    pub(super) opens: u64,
    pub(super) loaded: bool,
    /// The load point published in `MediaInfo` for file-specific commands.
    pub(super) loaded_at: Option<Instant>,
    pub(super) kind: Option<MediaKind>,
    /// What the listener is told when the open 3D model has loaded. Kept apart from `pending` so that no
    /// mpv event can ever take it.
    pub(super) model_pending: Option<MediaInfo>,
    /// Image facts sniffed before loading (`None` for video, audio and addresses).
    pub(super) image: Option<crate::image::Sniffed>,
    /// Where the clip of the loaded picture is, when it is a motion photo.
    pub(super) motion: Option<MotionSource>,
    /// The clip of the picture is on screen in place of it (see `motion.rs`).
    pub(super) motion_play: Option<super::motion::Playing>,
    /// The tracks the clip was added as, kept so that it can play again.
    pub(super) motion_tracks: Option<super::motion::ClipTracks>,
    /// The gain map of the loaded photo, when it has one the host's screen could use.
    pub(super) gain_map: Option<crate::image::hdr::GainMapSource>,
    /// A better rendering that came while the clip played: shown when the picture is back.
    pub(super) rendering_waiting: Option<PathBuf>,
    /// Original file path when mpv was given a converted copy instead of the source file.
    pub(super) converted_from: Option<String>,
    /// Size of the picture a camera file is developed to while a small preview of it is shown.
    pub(super) sensor: Option<(u32, u32)>,
    /// A worker still has to develop the camera file shown through its preview.
    pub(super) develop_pending: bool,
    /// The slideshow timer was already armed for the loaded image on its first `PlaybackRestart`.
    pub(super) slideshow_shown: bool,
    /// Start target just applied; saves are skipped until playback reaches it.
    pub(super) guard: Option<(f64, Instant)>,
    pub(super) seek_flag: bool,
    /// The listener has been told about the end of this file (it hears of the first end only).
    pub(super) eof_notified: bool,
    /// The file is parked on its last frame: no position is saved until it plays again.
    pub(super) at_end: bool,
    /// Where a TV has got to in this file while the player waits, paused: the position to save. `None` once the
    /// playback goes on here.
    pub(super) elsewhere: Option<f64>,
    /// The player is paused only because a cast ended, or because a file for a TV was opened paused: the
    /// next file plays (see `Player::ended_elsewhere`).
    pub(super) paused_by_cast: bool,
    /// Media info gathered inside the `on_preloaded` hook, consumed at FILE_LOADED.
    pub(super) pending: Option<PendingLoad>,
    /// Tracks selected in the hook. mpv emits no `aid`/`sid` change when the value equals the
    /// previous file's, so the state is set from this at FILE_LOADED.
    pub(super) chosen: Option<TrackChoice>,
    /// Last track list known to the listener.
    pub(super) tracks: Vec<Track>,
    /// Latest `track-list` seen from mpv for the current file (`None` until the first update).
    pub(super) observed_tracks: Option<Vec<Track>>,
    /// Result of the projection detection started by `load` (taken by the `on_preloaded` hook).
    pub(super) detect: Option<Receiver<super::Detection>>,
    /// What `load_file` decided for an Insta360 file (all false/None for any other file).
    pub(super) insta: InstaFile,
    /// `hardware_decoding` changed while a merged file played, whose `hwdec` is a per-file option
    /// mpv puts back at the end of the file: the next ordinary file sets the new value again.
    pub(super) hwdec_resync: bool,
    /// The loaded file opened with software decoding whatever the setting says (multilayer HEVC, which
    /// the hardware decoders get wrong). A per-file option: the next file is not affected.
    pub(super) software_decode: bool,
    /// Watches a merged Insta360 file while it plays, for a PC that cannot play it in real time.
    pub(super) watch: Option<SpeedWatch>,
    /// The `_00_` (or single) file of the merged Insta360 file that is loaded.
    pub(super) merged_main: Option<PathBuf>,
    /// How the merged Insta360 file that is loaded was opened (also tells where its LRV preview is).
    pub(super) merged_plan: Option<insta360_open::OpenPlan>,
    /// Set while the LRV preview stands in for the original.
    pub(super) preview: Option<PreviewSwitch>,
    /// The LRV preview could not be loaded and the original was loaded again: the preview is not
    /// tried a second time for this file.
    pub(super) preview_failed: bool,
    /// The file starts at the position the previous one had (set with `start`), so the stored
    /// resume position does not apply.
    pub(super) position_carried: bool,
    /// The slow-playback notice waits for the file that was loaded again after a failed preview.
    pub(super) slow_notice_pending: bool,
    /// The original was loaded again after its preview failed: it keeps the live view and
    /// projection choice, and gets back what the preview held (A-B loop, added subtitles).
    pub(super) returned: Option<Returned>,
    /// The Insta360 file whose motion data levels the current one continuously (`None` for any
    /// other file).
    pub(super) level_source: Option<PathBuf>,
    /// The up track of the file `(generation, path)` is to be built (taken by the event thread,
    /// which starts the loader).
    pub(super) level_request: Option<(u64, PathBuf)>,
    /// Whether a device takes the audio bitstream of this load (see `bitstream.rs`).
    pub(super) bitstream: super::bitstream::BitstreamWatch,
    /// A remembered colour table that could not be used at load (file name, reason), told to the
    /// listener once the file is loaded.
    pub(super) log_notice: Option<(String, String)>,
}

/// What the `on_preloaded` hook read for the listener, while mpv waits and answers at once.
pub(super) struct PendingLoad {
    pub(super) info: MediaInfo,
    pub(super) address_seekable: bool,
    pub(super) address_preview: bool,
}

impl FileCtx {
    pub(super) fn source_path(&self) -> Option<String> {
        self.address
            .clone()
            .or_else(|| self.preview.as_ref().map(|p| p.identity.clone()))
            .or_else(|| self.joined_path.clone())
            .or_else(|| self.converted_from.clone())
    }

    /// Playback goes on here, or jumps: what a cast left behind counts no more.
    pub(super) fn goes_on_here(&mut self) {
        self.elsewhere = None;
        self.paused_by_cast = false;
    }

    pub(super) fn is_loaded_at(&self, expected: Instant) -> bool {
        self.loaded && self.loaded_at == Some(expected)
    }

    pub(super) fn is_image(&self) -> bool {
        match self.profile() {
            Some(profile) => profile.image_pipeline,
            None => self.image.is_some(),
        }
    }

    /// What the loaded file's kind offers, `None` before the kind is known.
    pub(super) fn profile(&self) -> Option<MediaProfile> {
        self.kind.map(MediaProfile::for_kind)
    }

    pub(super) fn image_has_timeline(&self) -> bool {
        self.image
            .as_ref()
            .is_some_and(crate::image::playback::has_timeline)
    }

    pub(super) fn image_min_duration(&self) -> Duration {
        self.image
            .as_ref()
            .filter(|s| s.animated)
            .and_then(|s| s.duration)
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(Duration::from_secs_f64)
            .unwrap_or(Duration::ZERO)
    }
}

/// The state of a preview that failed to load, handed back to the original.
pub(super) struct Returned {
    pub(super) carried: Option<Carried>,
}

/// The A-B loop and the added subtitle files of the original, for its LRV preview.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Carried {
    pub(super) ab_loop: Option<(f64, f64)>,
    pub(super) subtitles: Vec<CarriedSubtitle>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct CarriedSubtitle {
    pub(super) path: String,
    pub(super) title: Option<String>,
    pub(super) selected: bool,
}

impl Carried {
    /// Reads what mpv holds for the file that plays.
    pub(super) fn read(mpv: &Mpv) -> Self {
        let a = mpv.get_property_f64("ab-loop-a").ok();
        let b = mpv.get_property_f64("ab-loop-b").ok();
        let list = mpv.get_property_node("track-list").unwrap_or(MpvNode::None);
        Carried {
            ab_loop: a.zip(b),
            subtitles: external_subtitles(&list),
        }
    }

    /// Applies it to the file that has just loaded.
    pub(super) fn apply(&self, mpv: &Mpv) {
        if let Some((a, b)) = self.ab_loop {
            for (name, value) in [
                ("file-local-options/ab-loop-a", a),
                ("file-local-options/ab-loop-b", b),
            ] {
                if let Err(e) = mpv.set_property_f64(name, value) {
                    log::warn!("cannot carry the A-B loop over to the preview: {e}");
                }
            }
        }
        for sub in &self.subtitles {
            let flag = if sub.selected { "select" } else { "auto" };
            let mut args = vec!["sub-add", sub.path.as_str(), flag];
            args.extend(sub.title.as_deref());
            if let Err(e) = mpv.command(&args) {
                log::warn!(
                    "cannot carry the subtitles {} over to the preview: {e}",
                    sub.path
                );
            }
        }
    }
}

/// The subtitle files added to the file that plays (dropped, picked, generated or found next to it),
/// in track order.
pub(super) fn external_subtitles(list: &MpvNode) -> Vec<CarriedSubtitle> {
    list.as_array()
        .unwrap_or(&[])
        .iter()
        .filter(|t| t.get("type").and_then(MpvNode::as_str) == Some("sub"))
        .filter(|t| t.get("external").and_then(MpvNode::as_bool) == Some(true))
        .filter_map(|t| {
            let path = t
                .get("external-filename")
                .and_then(MpvNode::as_str)
                .filter(|p| !p.is_empty())?;
            Some(CarriedSubtitle {
                path: path.to_string(),
                title: t
                    .get("title")
                    .and_then(MpvNode::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                selected: t
                    .get("selected")
                    .and_then(MpvNode::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

pub(super) struct Shared {
    // Declared before `mpv`: fields drop in order and libmpv requires the render context to be
    // freed before its mpv handle is destroyed.
    pub(super) render: Mutex<Option<GlRenderContext>>,
    /// The host of the attached renderer, asked to draw again when the picture it projects
    /// changes without a new frame (the continuous level while paused). `None` once detached.
    pub(super) render_host: Mutex<Option<Arc<dyn RenderHost>>>,
    pub(super) render_api: bool,
    /// The size of the last ordinary draw of a `render_api` host. mpv reports the size of every draw,
    /// also of a screenshot's.
    pub(super) surface: Mutex<Option<(i32, i32)>>,
    pub(super) mpv: Mpv,
    pub(super) listener: Arc<dyn PlayerListener>,
    pub(super) settings: Mutex<Settings>,
    pub(super) rules: ResumeRules,
    pub(super) state: Mutex<PlaybackState>,
    /// The user's volume and the sleep timer's fade over it; the output volume is written to mpv.
    pub(super) volume: Mutex<crate::media::volume_fade::VolumeFade>,
    /// Last applied primary inset position. Writes are serialized by the file lock.
    pub(super) subtitle_bottom: AtomicI64,
    /// Who draws the subtitles and whether the primary ones are wanted. Taken before `still_options`.
    pub(super) subtitle_show: Mutex<SubtitleShow>,
    /// No device took the audio bitstream of this load: its audio plays decoded (`bitstream.rs`).
    /// Atomic so the dialogue filter can read it while the file lock is held.
    pub(super) bitstream_declined: AtomicBool,
    /// The open audio output takes a bitstream, as mpv last reported it. It outlives a file,
    /// because mpv reports nothing when the next one plays through the same output.
    pub(super) output_is_bitstream: AtomicBool,
    pub(super) file: Mutex<FileCtx>,
    pub(super) resume: Mutex<ResumeStore>,
    pub(super) dialogue_filter: Mutex<Option<&'static str>>,
    pub(super) sub_style: SubStyle,
    /// Event-thread wake flag and its condition variable; shared with libmpv's wakeup callback,
    /// which must not own the rest of the state.
    pub(super) wake: Arc<Mutex<bool>>,
    pub(super) wake_cv: Arc<Condvar>,
    pub(super) stop: AtomicBool,
    /// The 3D model that is the open file (`model_view.rs`). Its own leaf lock, never held while taking
    /// another, so a host that draws every frame never waits for a load that holds `file`. Set and cleared
    /// only by `Shared::set_model`, under the `file` lock of the load. While it is set mpv holds no file and
    /// its events are ignored.
    pub(super) model: Mutex<Option<Arc<ModelView>>>,
    /// Counts the changes of `model`: an mpv event that was being handled while it changed is repaired.
    pub(super) model_epoch: AtomicU64,
    /// The host holds a drag of the model: a model that opens meanwhile starts out moving.
    pub(super) model_dragging: AtomicBool,
    /// The layers of the look the user has on, kept across models (a leaf lock): the next model opens
    /// with them. Not saved: the first model of a run has every layer on.
    pub(super) model_layers: Mutex<ModelLayers>,
    /// A TV plays in place of this player: nothing starts here (see `Player::set_waiting`).
    pub(super) waiting: AtomicBool,
    /// The next file of a cast, on its way to the TV (`hand_over.rs`). A leaf lock.
    pub(super) hand_over: Mutex<super::hand_over::HandOver>,
    pub(super) v360: Mutex<V360>,
    /// The drag, coast and reset of the 360 look. A leaf lock: the view is changed after it is dropped.
    pub(super) look: Mutex<crate::video360::look::LookMotion>,
    /// Serialises changes of the 360 mode in mpv (hook thread and `set_projection`).
    pub(super) v360_apply: Mutex<()>,
    /// Held while one of the options a screenshot changes for a moment (`still::is_still_option`) is read
    /// to be put back, or set. Nothing else is locked under it.
    pub(super) still_options: Mutex<still::SubtitleWrites>,
    /// A still was drawn since the last file started.
    pub(super) still_drawn: AtomicBool,
    /// Path of the installed shader, in the form mpv takes.
    pub(super) shader_path: String,
    /// The view changed: the view thread must push it to mpv.
    pub(super) view_dirty: Mutex<bool>,
    pub(super) view_cv: Condvar,
    /// A projection change to report to the listener from the event thread, with the generation of
    /// the file it is about: dropped when another file was loaded before it was reported.
    pub(super) projection_notice: Mutex<Option<(u64, Projection)>>,
    /// The thread building the continuous level of the current file, if any (one at a time).
    pub(super) level_loader: Mutex<Option<LevelLoader>>,
    /// Zoom and pan state of the loaded image, coalesced onto the view thread.
    pub(super) image_view: Mutex<super::image_view::ImageViewCtrl>,
    /// Image slideshow state machine, ticked by the event thread.
    pub(super) slideshow: Mutex<crate::image::Slideshow>,
    /// Sharper renderings of the drawing on screen (see `refine.rs`). A leaf lock.
    pub(super) sharper: Mutex<super::refine::Sharper>,
    /// The conversion of the next slideshow picture ahead of its turn (see `refine.rs`). A leaf lock.
    pub(super) prefetch: Mutex<super::refine::Prefetch>,
    /// The HDR screen and the HDR rendering of the photo on screen (see `hdr.rs`). A leaf lock.
    pub(super) hdr: Mutex<super::hdr::HdrCtl>,
    /// The turns of photos not yet written to their files (see `rotation_save.rs`).
    pub(super) rotation: Arc<super::rotation_save::RotationSlot>,
    /// Set when an API call mutated `PlaybackState` and the event thread must notify the listener.
    pub(super) state_dirty: AtomicBool,
    /// Paces the listener calls caused by the playback position alone (a leaf lock).
    pub(super) position_pace: Mutex<PositionPace>,
    /// The profile data folder (where the generated hooks are kept).
    pub(super) data_dir: PathBuf,
    /// Cache folder (converted images live in `cache_dir/images`).
    pub(super) cache_dir: PathBuf,
    /// The log-colour conversion that is in mpv now.
    pub(super) log: Mutex<LogApplied>,
    /// The filter of a mirrored picture is in mpv now (see `mirror.rs`). A leaf lock.
    pub(super) rows_flipped: Mutex<bool>,
    /// The turn of what is on screen (see `mirror.rs`). A leaf lock.
    pub(super) turn: Mutex<super::mirror::Turn>,
    /// The photo editor's session (see `edit.rs`). A leaf lock.
    pub(super) edit: Mutex<super::edit::EditSlot>,
    /// What of that session is in mpv. Taken only with `v360_apply` held.
    pub(super) edit_installed: Mutex<Option<super::edit::Installed>>,
    /// Held while mpv's `glsl-shaders` and `glsl-shader-opts` are read and written back
    /// (`shader_lists.rs`): the log hook, the 360 shader and the photo editor share them.
    pub(super) shader_list: Mutex<()>,
    /// This state, for the threads it starts: they hold it only weakly. Set once, right after it is made.
    pub(super) me: std::sync::OnceLock<std::sync::Weak<Shared>>,
    /// How Blender is looked for when a Blender file opens; `None` looks on this system.
    pub(super) blender: Option<crate::model3d::BlenderLookup>,
    /// The worker that makes the model of the Blender file being opened (`blend_open.rs`). A leaf lock.
    pub(super) blend_job: Mutex<Option<super::blend_open::BlendJob>>,
    /// What a job that another open cancelled still held back (`Some(end of file held)`), until that
    /// open has opened its file (it is dropped) or failed (it is released). A leaf lock.
    pub(super) blend_carry: Mutex<Option<bool>>,
}

impl FileCtx {
    /// Playback reached the end: positions stop being recorded until [`Self::playing_again`].
    pub(super) fn reached_end(&mut self) {
        self.at_end = true;
    }

    /// Playback left the end (a seek back after `keep-open` parked the file there): positions are
    /// recorded again. `eof_notified` stays set, so the listener still hears of the first end only.
    pub(super) fn playing_again(&mut self) {
        self.at_end = false;
    }

    /// True when the current position must not be recorded.
    pub(super) fn blocks_resume(&self) -> bool {
        !self.loaded || self.at_end || self.guard.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_are_recorded_again_after_replaying_a_finished_file() {
        let mut f = FileCtx {
            loaded: true,
            ..FileCtx::default()
        };
        assert!(!f.blocks_resume());
        f.reached_end();
        f.eof_notified = true;
        assert!(f.blocks_resume());
        f.playing_again();
        assert!(!f.blocks_resume(), "a replay must save its position");
        assert!(f.eof_notified, "the listener still hears of one end only");
    }
}

/// Position-only changes reach the listener at most `POSITION_INTERVAL` apart. The state itself is
/// always current; only the call is held back, and the last position of a burst is delivered when
/// the interval ends. Every other notification resets the pace, as it carries the position too.
#[derive(Default)]
pub(super) struct PositionPace {
    last: Option<Instant>,
    pending: bool,
}

pub(super) const POSITION_INTERVAL: Duration = Duration::from_millis(100);

impl PositionPace {
    /// A position changed: true when the listener should hear of it now.
    pub(super) fn position_changed(&mut self, now: Instant) -> bool {
        if self.due(now) {
            self.last = Some(now);
            self.pending = false;
            true
        } else {
            self.pending = true;
            false
        }
    }

    fn due(&self, now: Instant) -> bool {
        self.last
            .is_none_or(|t| now.saturating_duration_since(t) >= POSITION_INTERVAL)
    }

    /// A notification went out: it carried the current position.
    pub(super) fn notified(&mut self, now: Instant) {
        self.last = Some(now);
        self.pending = false;
    }

    /// True when a held-back position can be delivered now.
    pub(super) fn flush_due(&self, now: Instant) -> bool {
        self.pending && self.due(now)
    }

    /// How long until a held-back position is due, if one is waiting.
    pub(super) fn wait(&self, now: Instant) -> Option<Duration> {
        if !self.pending {
            return None;
        }
        let last = self.last?;
        Some(POSITION_INTERVAL.saturating_sub(now.saturating_duration_since(last)))
    }
}

#[cfg(test)]
mod pace_tests {
    use super::*;

    #[test]
    fn a_burst_is_cut_to_the_interval_and_its_last_position_is_flushed() {
        let t0 = Instant::now();
        let mut p = PositionPace::default();
        assert!(p.position_changed(t0));
        assert!(!p.position_changed(t0 + Duration::from_millis(20)));
        assert!(!p.position_changed(t0 + Duration::from_millis(60)));
        assert!(!p.flush_due(t0 + Duration::from_millis(60)));
        assert_eq!(
            p.wait(t0 + Duration::from_millis(60)),
            Some(Duration::from_millis(40))
        );
        assert!(p.flush_due(t0 + Duration::from_millis(100)));
        p.notified(t0 + Duration::from_millis(100));
        assert!(!p.flush_due(t0 + Duration::from_millis(500)));
        assert_eq!(p.wait(t0 + Duration::from_millis(500)), None);
    }

    #[test]
    fn another_notification_restarts_the_interval() {
        let t0 = Instant::now();
        let mut p = PositionPace::default();
        p.notified(t0);
        assert!(!p.position_changed(t0 + Duration::from_millis(50)));
        p.notified(t0 + Duration::from_millis(60));
        assert!(!p.flush_due(t0 + Duration::from_millis(200)));
    }
}
