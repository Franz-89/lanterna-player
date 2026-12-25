//! Loading a file on the event thread: media, projection, resume, preferences and track choice.

use super::*;
use crate::image::rotate_file::FileIdentity;
use crate::media::split;

#[derive(Default)]
pub(super) struct LoadPlan {
    pub(super) insta: Option<insta360_open::OpenPlan>,
    joined: Option<Joined>,
    pub(super) image: Option<crate::image::Sniffed>,
    /// Cached PNG/ICO path when a sniffed image needed conversion before handing it to mpv.
    converted: Option<PathBuf>,
    /// Size of the picture a camera file is developed to, set while a small preview of it is what
    /// mpv gets: the logical size of the picture from the first frame.
    sensor: Option<(u32, u32)>,
    /// Decode in software: the file is multilayer HEVC.
    software: bool,
    /// The file of a picture whose turn may be saved, as it was before it was read: what a save of
    /// its turn checks.
    rotation_identity: Option<FileIdentity>,
    /// The file is a 3D model, already parsed: mpv never loads it.
    pub(super) model: Option<LoadedModel>,
    /// The file is a Blender file that Blender has to turn into a model first: it opens in the
    /// background (see `blend_open.rs`) and the file that is open stays so until then.
    pub(super) blend: Option<super::blend_open::PendingBlend>,
}

/// A 3D model read from its file, ready to become the open file.
pub(super) struct LoadedModel {
    pub(super) view: Arc<ModelView>,
    pub(super) details: ModelDetails,
}

/// The 3D model `path` is, parsed, when its extension says it is one; `None` for every other file
/// (which is not read). A model that cannot be loaded is an error that names why.
/// `layers` gives the choice of the user and is asked once the file is parsed, so a slow parse neither holds
/// its lock nor reads the choice too early.
pub(super) fn read_model(
    path: &Path,
    layers: impl FnOnce() -> ModelLayers,
) -> Result<Option<LoadedModel>> {
    if !crate::media::formats::is_model_file(path) || address::from_path(path).is_some() {
        return Ok(None);
    }
    let file_size = std::fs::metadata(path).map_or(0, |m| m.len());
    let scene = crate::model3d::load(path)?;
    Ok(Some(loaded_model(scene, file_size, layers())))
}

/// A parsed `scene` of a file of `file_size` bytes, ready to become the open file.
pub(super) fn loaded_model(
    scene: crate::model3d::Scene,
    file_size: u64,
    layers: ModelLayers,
) -> LoadedModel {
    let details = ModelDetails::of(&scene, file_size);
    LoadedModel {
        view: Arc::new(ModelView::with_layers(scene, layers)),
        details,
    }
}

/// What `path` is when it opens as a picture: not an address, not named as a video or audio file,
/// and its content says it is one.
pub(super) fn sniff_image(path: &Path) -> Option<crate::image::Sniffed> {
    if address::from_path(path).is_some()
        || crate::media::formats::extension_rules_out_picture(path)
    {
        return None;
    }
    crate::image::sniff(path)
}

struct Joined {
    first: PathBuf,
    /// Every part, in order.
    parts: Vec<PathBuf>,
    edl: String,
    start: Option<f64>,
}

impl LoadPlan {
    /// A model that is read already.
    pub(super) fn of_model(model: LoadedModel) -> Self {
        Self {
            model: Some(model),
            ..Self::default()
        }
    }

    /// A Blender file that opens once Blender has made its model.
    pub(super) fn of_blend(pending: super::blend_open::PendingBlend) -> Self {
        Self {
            blend: Some(pending),
            ..Self::default()
        }
    }

    pub(super) fn single(insta: insta360_open::OpenPlan) -> Self {
        Self {
            insta: Some(insta),
            joined: None,
            image: None,
            converted: None,
            sensor: None,
            software: false,
            rotation_identity: None,
            model: None,
            blend: None,
        }
    }

    pub(super) fn identity<'a>(&'a self, path: &'a Path) -> &'a Path {
        if let Some(joined) = &self.joined {
            &joined.first
        } else {
            self.insta.as_ref().map_or(path, |p| p.main.as_path())
        }
    }
}

impl Shared {
    /// What the loaded file looks like to the casting table. While the LRV preview plays it is what
    /// was read from the original, whose path and identity the cast serves.
    pub(super) fn cast_media(&self) -> Result<crate::cast::CastMedia> {
        let (cached, loaded) = {
            let f = lock(&self.file);
            if self.model_open() {
                return Err(CoreError::Unsupported("casting a 3D model".into()));
            }
            if f.is_image() {
                return Err(CoreError::Unsupported("casting an image".into()));
            }
            if f.joined_path.is_some() {
                return Err(CoreError::Unsupported("casting a split recording".into()));
            }
            (f.preview.as_ref().map(|p| p.cast.clone()), f.loaded)
        };
        match cached {
            Some(Some(mut media)) => {
                // The host picks subtitles by the preview's track ids: the ones it can pick are those
                // added to the recording (the original's own have no twin in the preview), as the
                // preview lists them now, with their ids and files.
                if loaded && let Ok(tracks) = self.mpv.get_property_node("track-list") {
                    let now = crate::cast::CastMedia::from_mpv("", None, &tracks, None, None);
                    media.subtitles = now.subtitles.into_iter().filter(|s| s.external).collect();
                }
                return Ok(media);
            }
            Some(None) => {
                return Err(CoreError::Unsupported(
                    "the original of the preview was not described".into(),
                ));
            }
            None => {}
        }
        self.read_cast_media()
    }

    /// The casting description of the file mpv has loaded, from mpv's properties.
    pub(super) fn read_cast_media(&self) -> Result<crate::cast::CastMedia> {
        let mpv = &self.mpv;
        let format = mpv.get_property_string("file-format")?;
        let duration = mpv.get_property_f64("duration").ok();
        let tracks = mpv.get_property_node("track-list")?;
        let params = mpv
            .get_property_node("video-params")
            .unwrap_or(MpvNode::None);
        let param = |k: &str| params.get(k).and_then(MpvNode::as_str).map(str::to_string);
        // With hardware decoding `pixelformat` is the surface type (`d3d11`); the real format is `hw-pixelformat`.
        let pixel_format = param("hw-pixelformat").or_else(|| param("pixelformat"));
        Ok(crate::cast::CastMedia::from_mpv(
            &format,
            duration,
            &tracks,
            pixel_format.as_deref(),
            param("gamma").as_deref(),
        ))
    }

    pub(super) fn load_address(&self, address: &str) -> Result<()> {
        let result = self.load_file(
            &mut lock(&self.file),
            Path::new(address),
            None,
            LoadPlan::default(),
            false,
        );
        self.flush_resume();
        result
    }

    pub(super) fn load(&self, path: &Path, playlist: Option<FolderPlaylist>) -> Result<()> {
        let plan = self.load_plan(path, split::for_file(path))?;
        self.load_planned(path, playlist, plan)
    }

    /// A file that opens after the end of another (`keep-open` paused mpv there) or after a 3D model plays
    /// from the start, not paused. A player that waits for a TV opens every file paused.
    fn unpause_for_new_file(&self, needed: bool) {
        if needed
            && !self.is_waiting()
            && let Err(e) = self.mpv.set_property_bool("pause", false)
        {
            log::warn!("cannot play the file opened after the end of another: {e}");
        }
    }

    pub(super) fn load_planned(
        &self,
        path: &Path,
        playlist: Option<FolderPlaylist>,
        plan: LoadPlan,
    ) -> Result<()> {
        let result = self.load_file(&mut lock(&self.file), path, playlist, plan, false);
        self.flush_resume();
        result
    }

    /// How a camera file opens: the Insta360 and DJI plans, or the GoPro MAX one.
    fn open_plan(
        &self,
        path: &Path,
        hardware: bool,
        joined: bool,
        twin: Option<&str>,
    ) -> Option<insta360_open::OpenPlan> {
        insta360_open::plan(path, hardware, joined, twin)
            .or_else(|| gopro_open::plan(path, hardware))
    }

    /// Reads the files before the playback state is locked. A 3D model is parsed here, on the caller's
    /// thread; one that cannot be loaded is an error and nothing changes.
    pub(super) fn load_plan(
        &self,
        path: &Path,
        split: Option<(split::Recording, f64)>,
    ) -> Result<LoadPlan> {
        if let Some(plan) = self.blend_plan(path)? {
            return Ok(plan);
        }
        if let Some(model) = read_model(path, || *lock(&self.model_layers))? {
            return Ok(LoadPlan {
                model: Some(model),
                ..LoadPlan::default()
            });
        }
        Ok(self.load_plan_for_mpv(path, split))
    }

    fn load_plan_for_mpv(&self, path: &Path, split: Option<(split::Recording, f64)>) -> LoadPlan {
        // A turn of this file that is not written yet is, so that what is read is what the user sees.
        self.rotation_settle(path);
        let rotation_identity = Self::savable_name(path)
            .then(|| FileIdentity::of(path).ok())
            .flatten();
        if let Some(sniffed) = sniff_image(path) {
            let (sniffed, converted, sensor) = if sniffed.format.needs_conversion() {
                let cache = self.cache_dir.join("images");
                match crate::image::prepare::prepare(path, sniffed, &cache) {
                    Ok(prepared) => (prepared.sniffed, Some(prepared.file), prepared.sensor),
                    Err(e) => {
                        log::warn!("cannot convert image: {e}");
                        (sniffed, None, None)
                    }
                }
            } else {
                (sniffed, None, None)
            };
            return LoadPlan {
                insta: None,
                joined: None,
                image: Some(sniffed),
                converted,
                sensor,
                software: false,
                rotation_identity,
                model: None,
                blend: None,
            };
        }
        let hardware = lock(&self.settings).hardware_decoding;
        if let Some((recording, start)) = split
            && let Some((edl, twin)) = recording.edls()
        {
            let first = recording.first();
            let insta = self.open_plan(first, hardware, true, twin.as_deref());
            if !crate::video360::insta360::is_insta360_name(first)
                || insta
                    .as_ref()
                    .is_some_and(|p| !p.missing_twin && !p.missing_lens)
            {
                return LoadPlan {
                    insta,
                    joined: Some(Joined {
                        first: first.to_path_buf(),
                        parts: recording.paths().map(Path::to_path_buf).collect(),
                        edl,
                        start: (start > 0.0).then_some(start),
                    }),
                    image: None,
                    converted: None,
                    sensor: None,
                    software: false,
                    rotation_identity: None,
                    model: None,
                    blend: None,
                };
            }
        }
        let insta = self.open_plan(path, hardware, false, None);
        // Multilayer HEVC (iPhone spatial video) comes out of the hardware decoders as garbage, though
        // the base view decodes cleanly in software: those files open with `hwdec=no`.
        let software = insta.is_none()
            && address::from_path(path).is_none()
            && projection::has_multilayer_hevc(path);
        LoadPlan {
            insta,
            joined: None,
            image: None,
            converted: None,
            sensor: None,
            software,
            rotation_identity: None,
            model: None,
            blend: None,
        }
    }

    /// `same_recording`: the file stands in for the one that plays (the LRV preview, or the original
    /// loaded again after it), so the manual projection choice stays.
    pub(super) fn load_file(
        &self,
        f: &mut FileCtx,
        path: &Path,
        playlist: Option<FolderPlaylist>,
        plan: LoadPlan,
        same_recording: bool,
    ) -> Result<()> {
        let result = self.load_file_inner(f, path, playlist, plan, same_recording);
        // What a job cancelled by this open held back goes with the open, or is released if it failed.
        if result.is_ok() {
            lock(&self.blend_carry).take();
        } else {
            self.release_carried();
        }
        result
    }

    fn load_file_inner(
        &self,
        f: &mut FileCtx,
        path: &Path,
        playlist: Option<FolderPlaylist>,
        mut plan: LoadPlan,
        same_recording: bool,
    ) -> Result<()> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(CoreError::Shutdown);
        }
        if let Some(pending) = plan.blend.take() {
            return self.defer_blend(f, path, playlist, pending);
        }
        self.cancel_blend_for_open();
        // A clip on screen goes before the file does, and the picture is back if the load is refused.
        f.rendering_waiting = None;
        self.stop_motion_locked(f);
        if let Some(model) = plan.model.take() {
            return self.load_model(f, path, playlist, model);
        }
        // Insta360 loads can combine two lenses. Address loads restrict FFmpeg's I/O.
        // Converted images hand the cached file to mpv while keeping `target` as the source path.
        let target = plan.identity(path);
        let source_address = address::from_path(target);
        let mpv_target = plan.converted.as_deref().unwrap_or(target);
        let target_str = match source_address {
            Some(url) => address::mpv_address(url),
            None => plan
                .joined
                .as_ref()
                .map_or(path_str(mpv_target)?, |j| j.edl.as_str())
                .into(),
        };
        let joined = plan.joined.as_ref();
        let image = plan.image;
        let converted = plan.converted.is_some();
        let sensor = plan.sensor;
        let software = plan.software;
        let rotation_identity = plan.rotation_identity;
        let plan = &plan.insta;
        self.record_resume(f);
        // `keep-open` pauses mpv at the end of a file and the pause would outlive it.
        // The same goes for the pause a 3D model left behind: with a model open mpv is idle, and a pause
        // set (or kept from the end of the video before it) would hold the next file. And for the pause
        // left by a cast that ended with its file.
        let paused_by_end = !same_recording
            && (f.paused_by_cast
                || self.model_open()
                || self.mpv.get_property_bool("eof-reached").unwrap_or(false));
        let previous = f.insta;
        let new = InstaFile::from_plan(plan.as_ref());
        f.insta = new;
        let prev_iv = {
            let mut iv = lock(&self.image_view);
            let prev = (iv.loaded, iv.is_image, iv.dirty);
            iv.loaded = false;
            iv.is_image = false;
            iv.dirty = false;
            prev
        };
        // Wait for any in-flight view push for the previous image before queueing loadfile.
        drop(lock(&self.v360_apply));
        let options = loadfile_options(source_address, image.as_ref(), plan.as_ref(), software);
        let loaded = match options.as_deref() {
            Some(options) => {
                self.mpv
                    .command(&["loadfile", target_str.as_ref(), "replace", "-1", options])
            }
            None => self
                .mpv
                .command(&["loadfile", target_str.as_ref(), "replace"]),
        };
        if let Err(e) = loaded {
            // The plan does not apply to a file that did not load; the one still playing keeps its state.
            f.insta = InstaFile::after_load(previous, new, false);
            let mut iv = lock(&self.image_view);
            (iv.loaded, iv.is_image, iv.dirty) = prev_iv;
            drop(iv);
            // A change of the photo editor made meanwhile is still to be shown.
            if self.editing() {
                self.wake_view();
            }
            return Err(CoreError::OpenRefused(e.to_string()));
        }
        self.edit_replaced();
        // mpv has the new file: a model that was open is closed (a refused load leaves it open).
        self.set_model(f, None);
        self.hand_over_loads(f.generation + 1, same_recording);
        if !same_recording {
            f.opens += 1;
            // Held back for a TV, the pause is still nobody's.
            f.paused_by_cast = paused_by_end && self.is_waiting();
        }
        self.unpause_for_new_file(paused_by_end);
        // Only a file that did load supersedes the playing one's level track; a failed load keeps it.
        self.cancel_level_track();
        f.generation += 1;
        f.elsewhere = None;
        f.address = source_address.map(str::to_owned);
        f.joined_path = joined.map(|_| target.to_string_lossy().into_owned());
        f.joined_start = joined.and_then(|j| j.start);
        f.joined_parts = joined.map_or_else(Vec::new, |j| j.parts.clone());
        f.carry_speed = same_recording || (playlist.is_none() && source_address.is_none());
        if let Some(url) = source_address {
            log::debug!("opening address {}", address::log_label(url));
            f.playlist = None;
        }
        f.software_decode = software;
        f.merged_main = plan.as_ref().filter(|p| p.merged).map(|p| p.main.clone());
        f.merged_plan = plan.as_ref().filter(|p| p.merged).cloned();
        f.watch = f
            .merged_main
            .is_some()
            .then(|| SpeedWatch::new(f.generation));
        f.preview = None;
        f.preview_failed = false;
        f.position_carried = false;
        f.slow_notice_pending = false;
        f.returned = None;
        f.loaded = false;
        f.kind = None;
        f.image = image;
        let savable = if source_address.is_none() && joined.is_none() && !converted {
            Self::savable_file(f.generation, target, image.as_ref(), rotation_identity)
        } else {
            None
        };
        self.rotation_begin(savable);
        f.motion = None;
        f.gain_map = None;
        self.cancel_hdr_rendering();
        f.motion_tracks = None;
        f.converted_from = converted.then(|| target.to_string_lossy().into_owned());
        f.sensor = sensor;
        f.develop_pending = sensor.is_some();
        f.slideshow_shown = false;
        f.key = None;
        f.guard = None;
        f.pending = None;
        f.chosen = None;
        f.detect = if source_address.is_none() {
            spawn_detection(target)
        } else {
            None
        };
        f.level_source = (joined.is_none() && plan.is_some()).then(|| target.to_path_buf());
        f.level_request = None;
        f.seek_flag = false;
        f.eof_notified = false;
        f.at_end = false;
        let stop_slideshow = playlist.is_some() || source_address.is_some();
        if let Some(mut playlist) = playlist {
            // The entry stands for the file that plays (the `_10_` file when its pair cannot be used).
            playlist.set_current_path(target);
            playlist.set_repeat(f.repeat);
            playlist.set_shuffle(f.shuffle);
            f.playlist = Some(playlist);
            f.skipped = 0;
        }
        if stop_slideshow {
            if self.stop_slideshow_locked() {
                self.notify_state_async();
            }
        } else if !same_recording {
            lock(&self.slideshow).hold();
        }
        // A manual projection choice applies to one recording only.
        let mut v = lock(&self.v360);
        if !same_recording {
            v.override_ = None;
        }
        v.detected = None;
        v.picture = image.is_some();
        v.track = None;
        v.dynamic = None;
        Ok(())
    }

    pub(super) fn resume_rules(&self, profile: MediaProfile) -> ResumeRules {
        match profile.resume {
            ResumePolicy::LongOnly => ResumeRules {
                min_duration: AUDIO_MIN_RESUME_DURATION,
                ..self.rules
            },
            ResumePolicy::Rules => self.rules,
            ResumePolicy::Never => ResumeRules {
                min_duration: f64::INFINITY,
                ..self.rules
            },
        }
    }

    fn resume_start(&self, key: Option<&str>, info: &MediaInfo) -> Option<f64> {
        let rules = self.resume_rules(MediaProfile::for_kind(info.kind));
        if !lock(&self.settings).remember_position
            || info.duration < rules.min_duration
            || (address::parse(&info.path).is_ok() && !address::seekable(&self.mpv, info.duration))
        {
            return None;
        }
        lock(&self.resume).resume_position(key?, &rules)
    }

    /// Sets the start position before playback can produce its first frame.
    fn set_start(&self, start: f64) -> Option<f64> {
        if let Err(e) = self
            .mpv
            .set_property_string("file-local-options/start", &format!("{start:.9}"))
        {
            log::warn!("cannot set the start position: {e}");
            return None;
        }
        Some(start)
    }

    fn track_prefs(&self) -> TrackPrefs {
        let s = lock(&self.settings);
        TrackPrefs {
            audio_languages: s.audio_languages.clone(),
            subtitle_languages: s.subtitle_languages.clone(),
            subtitle_mode: s.subtitle_mode,
        }
    }

    pub(super) fn file_preferences(&self, key: Option<&str>) -> FilePrefs {
        key.map_or_else(FilePrefs::default, |key| {
            lock(&self.resume).preferences_for_key(key)
        })
    }

    pub(super) fn change_file_preferences(
        &self,
        apply: impl FnOnce(&Mpv) -> Result<()>,
        update: impl FnOnce(&mut FilePrefs),
    ) -> Result<()> {
        let f = lock(&self.file);
        if self.stop.load(Ordering::SeqCst) {
            return Err(CoreError::Shutdown);
        }
        if !f.loaded {
            return Ok(());
        }
        // The load command takes the same lock, so it cannot replace the file between these steps.
        apply(&self.mpv)?;
        if let Some(key) = f.key.as_deref() {
            let mut store = lock(&self.resume);
            let mut prefs = store.preferences_for_key(key);
            update(&mut prefs);
            store.set_preferences_for_key(key, prefs);
        }
        Ok(())
    }

    fn apply_file_preferences(&self, prefs: FilePrefs) {
        for (name, delay) in [
            ("file-local-options/sub-delay", prefs.sub_delay),
            ("file-local-options/audio-delay", prefs.audio_delay),
        ] {
            if let Some(delay) = delay
                && let Err(e) = self.mpv.set_property_f64(name, delay)
            {
                log::warn!("cannot restore {name}: {e}");
            }
        }
        if let Some(degrees) = prefs.rotation
            && let Err(e) = self.set_turn(degrees)
        {
            log::warn!("cannot restore video rotation: {e}");
        }
    }

    pub(super) fn update_dialogue_filter(&self, allow_downmix: bool) -> Result<()> {
        let mut active = lock(&self.dialogue_filter);
        let settings = lock(&self.settings);
        // Keep the audio filter chain clear so mpv can negotiate bitstream output, unless the
        // load plays decoded audio because no device took it.
        let bitstream = super::bitstream::holds_bitstream(
            settings.audio_passthrough,
            self.bitstream_declined.load(Ordering::SeqCst),
        );
        let enabled = settings.clearer_dialogue && !bitstream;
        drop(settings);
        let (source, output) = if enabled && allow_downmix {
            (
                self.mpv.get_property_i64(AUDIO_SOURCE_CHANNELS).ok(),
                self.mpv.get_property_i64(AUDIO_OUTPUT_CHANNELS).ok(),
            )
        } else {
            (None, None)
        };
        // Audio parameters can briefly disappear while the output is being reconfigured.
        if enabled
            && allow_downmix
            && *active == Some(DIALOGUE_STEREO_DOWNMIX)
            && (source.is_none() || (source.is_some_and(|n| n > 2) && output.is_none()))
        {
            return Ok(());
        }
        let next = dialogue_filter(enabled, source, output);
        if *active != next {
            match next {
                // mpv replaces a filter with the same label in place.
                Some(filter) => self.mpv.command(&["af", "add", filter])?,
                None => self.mpv.command(&["af", "remove", DIALOGUE_FILTER_LABEL])?,
            }
            log::debug!("dialogue filter: {}", next.is_some());
            *active = next;
        }
        Ok(())
    }

    pub(super) fn refresh_dialogue_filter(&self) {
        let f = lock(&self.file);
        if f.loaded
            && let Err(e) = self.update_dialogue_filter(true)
        {
            log::warn!("cannot update the dialogue audio filter: {e}");
        }
    }

    /// Chooses and applies the audio and subtitle track. Runs inside the `on_preloaded` hook, so
    /// mpv has not created any decoder yet and the choice costs nothing.
    fn apply_choice(
        &self,
        tracks: &[Track],
        prefs: FilePrefs,
        default_audio: Option<i64>,
    ) -> TrackChoice {
        let mut choice = choose_tracks_with_file_prefs(tracks, &self.track_prefs(), prefs);
        // No remembered choice and no language match: the file's own preferred track (the stereo
        // mix of a GoPro MAX file), if it is there.
        if choice.audio.is_none()
            && let Some(d) = default_audio.filter(|d| {
                tracks
                    .iter()
                    .any(|t| t.kind == TrackKind::Audio && t.id == *d)
            })
        {
            choice.audio = Some(d);
        }
        if let Some(a) = choice.audio
            && let Err(e) = self.mpv.set_property_i64("aid", a)
        {
            log::warn!("cannot select audio track {a}: {e}");
        }
        self.apply_subtitle(choice.subtitle);
        choice
    }

    fn apply_subtitle(&self, id: Option<i64>) {
        let result = match id {
            Some(s) => self.mpv.set_property_i64("sid", s),
            None => self.mpv.set_property_string("sid", "no"),
        };
        if let Err(e) = result {
            log::warn!("cannot select subtitle track: {e}");
        }
    }

    /// Re-runs the subtitle choice for the loaded file. The audio track in use stays: the choice
    /// is made as if it were the only audio track.
    pub(super) fn rechoose_subtitle(&self, key: Option<&str>) -> Result<()> {
        let mut tracks = parse_tracks(&self.mpv.get_property_node("track-list")?);
        let current_audio = self
            .mpv
            .get_property_string("aid")
            .ok()
            .and_then(|v| v.parse::<i64>().ok());
        tracks.retain(|t| t.kind != TrackKind::Audio || Some(t.id) == current_audio);
        let prefs = self.file_preferences(key);
        let choice = choose_tracks_with_file_prefs(&tracks, &self.track_prefs(), prefs);
        self.apply_subtitle(choice.subtitle);
        Ok(())
    }

    /// `on_preloaded` hook: pick the tracks and collect what the listener will be told.
    pub(super) fn on_preloaded(&self) {
        let (generation, detect) = {
            let mut f = lock(&self.file);
            // A 3D model is open: this hook belongs to the file it replaced.
            if self.model_open() {
                return;
            }
            // A replace can remove the playing entry before its queued hook arrives.
            if self
                .mpv
                .get_property_i64("playlist-playing-pos")
                .is_ok_and(|pos| pos < 0)
            {
                return;
            }
            (f.generation, f.detect.take())
        };
        let detection = detect
            .and_then(|rx| {
                let r = rx.recv_timeout(DETECT_TIMEOUT);
                if matches!(r, Err(std::sync::mpsc::RecvTimeoutError::Timeout)) {
                    log::warn!(
                        "360 detection took longer than {DETECT_TIMEOUT:?}; playing as flat video"
                    );
                }
                r.ok()
            })
            .unwrap_or_default();
        let detected = detection.projection;
        let mut f = lock(&self.file);
        if f.generation != generation {
            return;
        }
        let list = self
            .mpv
            .get_property_node("track-list")
            .unwrap_or(MpvNode::None);
        let insta = f.insta;
        if f.hwdec_resync && !insta.merged && !f.software_decode {
            f.hwdec_resync = false;
            let value = hwdec_value(lock(&self.settings).hardware_decoding);
            if let Err(e) = self.mpv.set_property_string("hwdec", value) {
                log::warn!("cannot set hwdec={value}: {e}");
            }
        }
        let tracks = visible_tracks(parse_tracks(&list), insta, f.image.is_some());
        let sniffed = f.image;
        f.motion = detection
            .motion
            .filter(|_| f.image.is_some_and(|s| !s.animated));
        f.gain_map = detection.gain_map.filter(|_| {
            use crate::image::ImageFormat;
            f.image.is_some_and(|s| {
                !s.animated && matches!(s.format, ImageFormat::Jpeg | ImageFormat::Heif)
            })
        });
        let kind = media_kind_from_tracks(&tracks, sniffed.as_ref());
        let is_image = MediaProfile::for_kind(kind).image_pipeline;
        f.kind = Some(kind);
        if is_image && sniffed.is_none() {
            // mpv took it for a picture from its name alone: only the rules of a still report that
            // nothing in it can be shown.
            for (name, value) in crate::image::playback::STILL_OPTIONS {
                let name = format!("file-local-options/{name}");
                if let Err(e) = self.mpv.set_property_string(&name, value) {
                    log::warn!("cannot set {name}={value}: {e}");
                }
            }
        }
        let preview = f.preview.as_ref().map(|p| (p.identity.clone(), p.size));
        // A preview, or the original loaded again after its preview failed, keeps the view.
        let keeps_view = preview.is_some() || f.returned.is_some();
        let preview_missing_twin = f.preview.as_ref().is_some_and(|p| p.missing_twin);
        let preview_missing_lens = f.preview.as_ref().is_some_and(|p| p.missing_lens);
        let path = match &preview {
            Some((identity, ..)) => identity.clone(),
            None => f
                .source_path()
                .unwrap_or_else(|| self.mpv.get_property_string("path").unwrap_or_default()),
        };
        self.begin_turn(f.tiles().filter(|_| is_image));
        let (key, prefs, choice) = if is_image {
            (
                None,
                FilePrefs::default(),
                TrackChoice {
                    audio: None,
                    subtitle: None,
                },
            )
        } else {
            let key = source_key(Path::new(&path)).ok();
            let prefs = self.file_preferences(key.as_deref());
            if let Err(e) = self.show_subtitles_as(Shows::Both, |show| show.primary = true) {
                log::warn!("cannot restore subtitle visibility: {e}");
            }
            self.apply_file_preferences(prefs);
            if !f.carry_speed {
                let speed = prefs.speed.unwrap_or(1.0);
                if let Err(e) = self.mpv.set_property_f64("speed", speed) {
                    log::warn!("cannot apply playback speed: {e}");
                }
            }
            let choice = self.apply_choice(&tracks, prefs, insta.default_audio);
            // Allow the audio output to negotiate its layout before selecting a downmix.
            if let Err(e) = self.update_dialogue_filter(false) {
                log::warn!("cannot prepare the dialogue audio filter: {e}");
            }
            (key, prefs, choice)
        };
        self.clear_finished_edit();
        f.log_notice = self.restore_log_colors(MediaProfile::for_kind(kind), key.as_deref());
        self.flip_rows(is_image && f.is_mirrored());
        // The preview (or the original loaded again after its preview failed) looks the way the
        // file before it does now, from its first frame: the view and the projection choice are the
        // live ones, with any turn or choice made while it loaded.
        {
            let mut v = lock(&self.v360);
            // The preview is filmed by the same camera and seen in the same frame (the view carries
            // over): without motion data of its own it keeps the original's levelling, so the
            // horizon does not jump and the menu item stays.
            let original_level = v.projection.lenses.and_then(|l| l.level);
            let detected = match (preview.is_some(), detected) {
                (true, Some(mut d))
                    if d.kind == crate::video360::projection::ProjectionKind::DualFisheye =>
                {
                    if let Some(lenses) = d.lenses.as_mut().filter(|l| l.level.is_none()) {
                        lenses.level = original_level;
                    }
                    Some(d)
                }
                (_, d) => d,
            };
            // A file without a fixed level takes the one from the track it already has (a preview
            // carries its original's).
            // The cubemap projection comes from the probe that built the graph (it is shown only
            // when the two tracks are merged); a second read of the file never adds or removes it.
            v.set_detected(if let Some(layout) = insta.eac {
                Some(Projection::eac(layout))
            } else {
                detected.filter(|d| d.kind != ProjectionKind::Eac)
            });
        }
        self.clear_place_after_still(is_image);
        let projection = self.apply_projection(keeps_view);
        let mut info = read_media_info(
            &self.mpv,
            path,
            tracks,
            &list,
            projection,
            InfoHints {
                joined: f.joined_path.is_some(),
                sniffed: sniffed.as_ref(),
                converted: f.converted_from.is_some(),
                motion: f.motion.is_some(),
                hdr: f.gain_map.is_some(),
            },
        );
        info.insta360_missing_twin = insta.missing_twin || preview_missing_twin;
        info.insta360_missing_lens = insta.missing_lens || preview_missing_lens;
        info.insta360_preview = preview.is_some();
        if let Some((w, h)) = preview.as_ref().and_then(|p| p.1).or(insta.size) {
            (info.video_width, info.video_height) = (w, h);
        }
        // A small preview of a camera file stands for the picture that is developed: that one's size
        // is the logical size from the first frame, so zoom and pan do not change when it comes.
        if let Some((w, h)) = f.sensor {
            (info.video_width, info.video_height) = (w, h);
        }
        if is_image {
            {
                let mut iv = lock(&self.image_view);
                if iv.viewport.is_none()
                    && let Ok(osd) = self.mpv.get_property_node("osd-dimensions")
                    && let (Some(w), Some(h)) = (
                        osd.get("w").and_then(MpvNode::as_f64),
                        osd.get("h").and_then(MpvNode::as_f64),
                    )
                {
                    iv.update_viewport((w, h));
                }
                iv.prepare_image(
                    f.generation,
                    (f64::from(info.video_width), f64::from(info.video_height)),
                    info.video_rotation,
                    projection.is_360(),
                );
                iv.pinned = f.sensor.is_some();
            }
            let _apply = lock(&self.v360_apply);
            self.apply_image_props_locked();
        } else {
            lock(&self.image_view).prepare_non_image(f.generation, projection.is_360());
        }
        // The file's own rotation metadata plus the user's override, so portrait clips fit upright.
        if !is_image {
            info.video_rotation =
                combined_rotation(info.video_rotation, prefs.rotation.unwrap_or_default());
        }
        // An explicitly opened part or a preview already has a start position.
        let resume =
            if is_image || preview.is_some() || f.position_carried || f.joined_start.is_some() {
                None
            } else {
                self.resume_start(key.as_deref(), &info)
            };
        let start = f
            .joined_start
            .or(resume)
            .and_then(|start| self.set_start(start));
        info.resume_position = resume.and(start);
        f.key = key;
        f.guard = start.map(|s| (s, Instant::now()));
        let address_seekable = f.address.is_some() && address::seekable(&self.mpv, info.duration);
        let address_preview =
            address_seekable && address::preview_allowed(&self.mpv, info.duration);
        // mpv reports no change when the speed is the previous file's.
        lock(&self.state).speed = self.mpv.get_property_f64("speed").unwrap_or(1.0);
        f.pending = Some(PendingLoad {
            info,
            address_seekable,
            address_preview,
        });
        f.chosen = Some(choice);
    }
}

/// Per-file `loadfile` options for addresses, images, Insta360 plans and software-decoded files (`None` for ordinary video/audio).
pub(super) fn loadfile_options<'a>(
    source_address: Option<&str>,
    image: Option<&crate::image::Sniffed>,
    insta: Option<&'a insta360_open::OpenPlan>,
    software: bool,
) -> Option<std::borrow::Cow<'a, str>> {
    if source_address.is_some() {
        return Some(std::borrow::Cow::Owned(address::load_options()));
    }
    if let Some(sniffed) = image {
        return Some(std::borrow::Cow::Owned(
            crate::image::playback::load_options(sniffed),
        ));
    }
    if software {
        return Some(std::borrow::Cow::Borrowed("hwdec=no"));
    }
    insta
        .map(|p| p.options.as_str())
        .filter(|options| !options.is_empty())
        .map(std::borrow::Cow::Borrowed)
}
