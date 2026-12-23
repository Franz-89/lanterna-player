//! Per-file secondary subtitles and synchronized copies.

use super::*;
#[cfg(feature = "subtitle-sync")]
use crate::cast::media::SubCodec;
use crate::cast::media::{CastMedia, SubtitleStream};
#[cfg(feature = "subtitle-sync")]
use crate::library::resume::SyncSelection;
use crate::library::resume::{SubtitlePrefs, SubtitleRef};
#[cfg(feature = "subtitle-sync")]
use crate::media::tracks::sync::{SyncRequest, Synced};
#[cfg(feature = "subtitle-sync")]
use crate::speech::source::{self, TrackSource};

pub const SECONDARY_SUBTITLE_POSITION: u8 = 82;
pub const SECONDARY_SUBTITLE_MAX_POSITION: u8 = 87;
/// libmpv's `MPV_ERROR_PROPERTY_NOT_FOUND`.
const MPV_PROPERTY_NOT_FOUND: i32 = -8;
/// The missing second-subtitle scale was already mentioned in the log.
static SCALE_NOTED: AtomicBool = AtomicBool::new(false);
const SECONDARY_DELAY: &str = "file-local-options/secondary-sub-delay";
pub(super) const SECONDARY_ID: &str = "file-local-options/secondary-sid";
const SUB_DELAY: &str = "file-local-options/sub-delay";

fn track_property(mpv: &Mpv, name: &str) -> Option<i64> {
    mpv.get_property_i64(name).ok().filter(|&id| id > 0)
}

fn select_track(mpv: &Mpv, property: &str, id: Option<i64>) -> Result<()> {
    match id {
        Some(id) => mpv.set_property_i64(property, id),
        None => mpv.set_property_string(property, "no"),
    }
}

fn subtitle_streams(mpv: &Mpv) -> Result<Vec<SubtitleStream>> {
    let tracks = mpv.get_property_node("track-list")?;
    Ok(CastMedia::from_mpv("", None, &tracks, None, None).subtitles)
}

fn subtitle_ref(mpv: &Mpv, id: i64) -> Result<SubtitleRef> {
    subtitle_streams(mpv)?
        .iter()
        .find(|track| track.id == id)
        .and_then(|track| {
            if track.external {
                track.external_path.clone().map(SubtitleRef::External)
            } else {
                Some(SubtitleRef::Embedded(id))
            }
        })
        .ok_or_else(|| CoreError::InvalidArgument("subtitle track is unavailable".into()))
}

fn restore_track(mpv: &Mpv, source: &SubtitleRef, title: &str) -> Result<Option<i64>> {
    let matches = |track: &SubtitleStream| match source {
        SubtitleRef::Embedded(id) => !track.external && track.id == *id,
        SubtitleRef::External(path) => track.external_path.as_deref() == Some(path),
    };
    if let Some(track) = subtitle_streams(mpv)?.iter().find(|track| matches(track)) {
        return Ok(Some(track.id));
    }
    if let SubtitleRef::External(path) = source
        && path.is_file()
    {
        let mut args = vec!["sub-add", path_str(path)?, "auto"];
        if !title.is_empty() {
            args.push(title);
        }
        mpv.command(&args)?;
        return Ok(subtitle_streams(mpv)?
            .iter()
            .find(|track| matches(track))
            .map(|track| track.id));
    }
    Ok(None)
}

/// Keep the second track a few lines above the primary as the controls move both up.
fn secondary_position(prefs: &SubtitlePrefs, primary: i64) -> i64 {
    let position = prefs
        .secondary_position
        .unwrap_or(SECONDARY_SUBTITLE_POSITION)
        .min(SECONDARY_SUBTITLE_MAX_POSITION);
    (i64::from(position) - (100 - primary)).max(0)
}

impl Shared {
    pub(super) fn subtitle_preferences(&self, file: &FileCtx) -> SubtitlePrefs {
        file.key
            .as_deref()
            .map_or_else(SubtitlePrefs::default, |key| {
                lock(&self.resume).subtitle_preferences(key)
            })
    }

    fn save_subtitle_preferences(&self, file: &FileCtx, prefs: SubtitlePrefs) {
        if let Some(key) = file.key.as_deref() {
            lock(&self.resume).set_subtitle_preferences(key, prefs);
        }
    }

    /// Applying subtitle state and changing its stored selection share the file's load lock.
    pub(super) fn select_primary_subtitle(&self, file: &FileCtx, id: Option<i64>) -> Result<()> {
        if id.is_some() && id == track_property(&self.mpv, "secondary-sid") {
            select_track(&self.mpv, SECONDARY_ID, None)?;
        }
        select_track(&self.mpv, "sid", id)?;
        let mut prefs = self.subtitle_preferences(file);
        if prefs.secondary.is_some()
            && prefs.secondary == id.and_then(|id| subtitle_ref(&self.mpv, id).ok())
        {
            prefs.secondary = None;
            self.save_subtitle_preferences(file, prefs);
        }
        Ok(())
    }

    pub(super) fn remember_primary_subtitle(&self, file: &FileCtx, id: Option<i64>) {
        let Some(key) = file.key.as_deref() else {
            return;
        };
        let mut subtitles = self.subtitle_preferences(file);
        let mut choice = Some(id.map_or(SubtitleTrackChoice::Off, SubtitleTrackChoice::Track));
        let mut primary_external = None;
        if let Some(sync) = subtitles.synchronized.as_mut() {
            let external = id.and_then(|id| subtitle_ref(&self.mpv, id).ok());
            sync.selected = external.as_ref().is_some_and(
                |source| matches!(source, SubtitleRef::External(path) if path == &sync.file),
            );
            if sync.selected {
                self.save_subtitle_preferences(file, subtitles);
                return;
            }
            if let Some(SubtitleRef::External(path)) = external {
                primary_external = Some(path);
                choice = None;
            }
        }
        subtitles.primary_external = primary_external;
        self.save_subtitle_preferences(file, subtitles);
        let mut store = lock(&self.resume);
        let mut prefs = store.preferences_for_key(key);
        prefs.subtitle_track = choice;
        store.set_preferences_for_key(key, prefs);
    }

    /// Puts back the subtitles remembered for the file and returns the two selected tracks. `None`
    /// when nothing is remembered and no track was `carried` over: mpv is not asked anything then.
    pub(super) fn restore_subtitles(
        &self,
        key: &str,
        file: &FileCtx,
        carried: bool,
    ) -> Option<(Option<i64>, Option<i64>)> {
        // Look up added tracks only after FILE_LOADED, when mpv accepts sub-add.
        let prefs = lock(&self.resume).subtitle_preferences(key);
        if !carried && !prefs.has_tracks() {
            return None;
        }
        let restore = || -> Result<()> {
            let mut primary = track_property(&self.mpv, "sid");
            if let Some(path) = &prefs.primary_external {
                primary =
                    restore_track(&self.mpv, &SubtitleRef::External(path.clone()), "")?.or(primary);
            }
            if let Some(sync) = &prefs.synchronized {
                let id = restore_track(
                    &self.mpv,
                    &SubtitleRef::External(sync.file.clone()),
                    &sync.title,
                )?;
                if sync.selected {
                    if id.is_some() {
                        primary = id;
                    } else {
                        primary = restore_track(&self.mpv, &sync.original, "")?.or(primary);
                        self.mpv.set_property_f64(SUB_DELAY, sync.original_delay)?;
                    }
                }
            }
            if prefs.primary_external.is_some() || prefs.synchronized.is_some() {
                self.select_primary_subtitle(file, primary)?;
            }
            let prefs = self.subtitle_preferences(file);
            if let Some(secondary) = &prefs.secondary {
                let id = restore_track(&self.mpv, secondary, "")?.filter(|&id| Some(id) != primary);
                // sub-add can select a track when the primary is set to automatic.
                self.select_primary_subtitle(file, primary)?;
                if id.is_some() {
                    self.apply_secondary_style(&prefs)?;
                    select_track(&self.mpv, SECONDARY_ID, id)?;
                }
            }
            Ok(())
        };
        if let Err(e) = restore() {
            log::warn!("cannot restore subtitle preferences: {e}");
        }
        Some((
            track_property(&self.mpv, "sid"),
            track_property(&self.mpv, "secondary-sid"),
        ))
    }

    pub(super) fn remember_secondary_replacement(&self, file: &FileCtx, path: Option<&str>) {
        let mut prefs = self.subtitle_preferences(file);
        prefs.secondary = path.map(|path| SubtitleRef::External(PathBuf::from(path)));
        self.save_subtitle_preferences(file, prefs);
    }

    fn apply_secondary_style(&self, prefs: &SubtitlePrefs) -> Result<()> {
        self.mpv
            .set_property_f64(SECONDARY_DELAY, prefs.secondary_delay.unwrap_or_default())?;
        // Older libmpv builds have no scale for the second subtitle: it is then drawn at full
        // size, and the rest of the setup goes on.
        match self
            .mpv
            .set_property_f64("file-local-options/secondary-sub-scale", 0.75)
        {
            Err(CoreError::Mpv {
                code: MPV_PROPERTY_NOT_FOUND,
                ..
            }) => {
                if !SCALE_NOTED.swap(true, Ordering::Relaxed) {
                    log::debug!(
                        "this libmpv has no secondary-sub-scale: second subtitle at full size"
                    );
                }
            }
            other => other?,
        }
        {
            let _options = self.lock_to_set("secondary-sub-visibility");
            self.mpv
                .set_property_bool("file-local-options/secondary-sub-visibility", true)?;
        }
        self.update_secondary_position(prefs, self.subtitle_bottom_position())
    }

    fn subtitle_bottom_position(&self) -> i64 {
        let pos = self.subtitle_bottom.load(Ordering::Relaxed);
        if pos < 0 { 100 } else { pos }
    }

    pub(super) fn update_secondary_position(
        &self,
        prefs: &SubtitlePrefs,
        primary: i64,
    ) -> Result<()> {
        let pos = secondary_position(prefs, primary);
        self.mpv
            .set_property_i64("file-local-options/secondary-sub-pos", pos)
    }
}

impl Player {
    pub fn subtitle_preferences(&self) -> SubtitlePrefs {
        let file = lock(&self.shared.file);
        if file.loaded {
            self.shared.subtitle_preferences(&file)
        } else {
            SubtitlePrefs::default()
        }
    }

    /// Selects and remembers the second track. The primary track is kept.
    pub fn select_secondary_subtitle(&self, id: Option<i64>) -> Result<()> {
        let s = self.alive()?;
        let file = lock(&s.file);
        if !file.loaded || (id.is_some() && id == track_property(&s.mpv, "sid")) {
            return Ok(());
        }
        let mut prefs = s.subtitle_preferences(&file);
        prefs.secondary = id.map(|id| subtitle_ref(&s.mpv, id)).transpose()?;
        if id.is_some() {
            s.apply_secondary_style(&prefs)?;
        }
        select_track(&s.mpv, SECONDARY_ID, id)?;
        s.save_subtitle_preferences(&file, prefs);
        Ok(())
    }

    pub fn set_secondary_subtitle_delay(&self, seconds: f64) -> Result<()> {
        if !seconds.is_finite() {
            return Err(CoreError::InvalidArgument(
                "non-finite subtitle delay".into(),
            ));
        }
        let s = self.alive()?;
        let file = lock(&s.file);
        if file.loaded {
            let mut prefs = s.subtitle_preferences(&file);
            s.mpv.set_property_f64(SECONDARY_DELAY, seconds)?;
            prefs.secondary_delay = (seconds != 0.0).then_some(seconds);
            s.save_subtitle_preferences(&file, prefs);
        }
        Ok(())
    }

    pub fn set_secondary_subtitle_position(&self, position: u8) -> Result<()> {
        if position > SECONDARY_SUBTITLE_MAX_POSITION {
            return Err(CoreError::InvalidArgument(
                "secondary subtitle position out of range".into(),
            ));
        }
        let s = self.alive()?;
        let file = lock(&s.file);
        if file.loaded {
            let mut prefs = s.subtitle_preferences(&file);
            prefs.secondary_position =
                (position != SECONDARY_SUBTITLE_POSITION).then_some(position);
            s.update_secondary_position(&prefs, s.subtitle_bottom_position())?;
            s.save_subtitle_preferences(&file, prefs);
        }
        Ok(())
    }

    /// Captures the selected streams and the file load they belong to. Call off the UI thread.
    #[cfg(feature = "subtitle-sync")]
    pub fn prepare_subtitle_sync(&self, path: &str, cache: PathBuf) -> Result<Option<SyncRequest>> {
        let s = self.alive()?;
        let file = lock(&s.file);
        if !file.loaded
            || file.key.is_none()
            || file.preview.is_some()
            || file.insta.merged
            || file.address.is_some()
            || lock(&s.state).path.as_deref() != Some(path)
            || s.subtitle_preferences(&file).can_undo_sync()
        {
            return Ok(None);
        }
        let (Some(subtitle_id), Some(audio_id)) =
            (track_property(&s.mpv, "sid"), track_property(&s.mpv, "aid"))
        else {
            return Ok(None);
        };
        let media = s.read_cast_media()?;
        let Some(track) = media
            .subtitles
            .iter()
            .find(|track| track.id == subtitle_id && !track.is_image())
        else {
            return Ok(None);
        };
        let Some(audio_index) = source::audio_stream_index(&file.tracks, Some(audio_id)) else {
            return Ok(None);
        };
        let source = source::track_source(track).map_err(CoreError::InvalidArgument)?;
        let audio_ff_index = media
            .audio
            .iter()
            .find(|track| track.id == audio_id)
            .and_then(|track| track.ff_index)
            .filter(|&index| index >= 0);
        if matches!(&source, TrackSource::Srt(p) | TrackSource::Convert(p) if !p.is_absolute()) {
            return Ok(None);
        }
        Ok(Some(SyncRequest {
            generation: file.generation,
            subtitle_id,
            audio_id,
            media: PathBuf::from(path),
            source,
            duration: media.duration.unwrap_or_default(),
            audio_index,
            audio_ff_index,
            loses_styling: matches!(track.codec, SubCodec::Ass | SubCodec::WebVtt),
            cache,
        }))
    }

    /// Selects the synchronized copy only if the run still belongs to the current file and tracks.
    #[cfg(feature = "subtitle-sync")]
    pub fn apply_subtitle_sync(
        &self,
        request: &SyncRequest,
        synced: Synced,
        title: String,
        stop: &AtomicBool,
    ) -> Result<bool> {
        let s = self.alive()?;
        let file = lock(&s.file);
        if stop.load(Ordering::Relaxed)
            || !file.loaded
            || file.generation != request.generation
            || track_property(&s.mpv, "sid") != Some(request.subtitle_id)
            || track_property(&s.mpv, "aid") != Some(request.audio_id)
        {
            return Ok(false);
        }
        let Some(key) = file.key.as_deref() else {
            return Ok(false);
        };
        if s.subtitle_preferences(&file).can_undo_sync() {
            return Ok(false);
        }
        let original = subtitle_ref(&s.mpv, request.subtitle_id)?;
        let original_delay = s.mpv.get_property_f64("sub-delay")?;
        let id = restore_track(&s.mpv, &SubtitleRef::External(synced.file.clone()), &title)?
            .ok_or_else(|| {
                CoreError::InvalidArgument("synchronized track is unavailable".into())
            })?;
        s.select_primary_subtitle(&file, Some(id))?;
        if let Err(e) = s.mpv.set_property_f64(SUB_DELAY, 0.0) {
            let _ = s.select_primary_subtitle(&file, Some(request.subtitle_id));
            return Err(e);
        }
        let mut prefs = s.subtitle_preferences(&file);
        prefs.synchronized = Some(SyncSelection {
            original,
            file: synced.file,
            title,
            original_delay,
            selected: true,
        });
        let mut store = lock(&s.resume);
        let mut playback = store.preferences_for_key(key);
        playback.sub_delay = None;
        store.set_subtitle_preferences(key, prefs);
        store.set_preferences_for_key(key, playback);
        Ok(true)
    }

    /// Restores the source track and the delay it had before synchronization.
    pub fn undo_subtitle_sync(&self) -> Result<bool> {
        let s = self.alive()?;
        let file = lock(&s.file);
        let Some(key) = file.key.as_deref().filter(|_| file.loaded) else {
            return Ok(false);
        };
        let Some(sync) = s.subtitle_preferences(&file).synchronized else {
            return Ok(false);
        };
        let Some(id) = restore_track(&s.mpv, &sync.original, "")? else {
            return Ok(false);
        };
        s.select_primary_subtitle(&file, Some(id))?;
        s.mpv.set_property_f64(SUB_DELAY, sync.original_delay)?;
        for (id, _) in self.external_subtitle_tracks(path_str(&sync.file)?) {
            let _ = s.mpv.command(&["sub-remove", &id.to_string()]);
        }
        let mut prefs = s.subtitle_preferences(&file);
        prefs.synchronized = None;
        if prefs.secondary.as_ref() == Some(&SubtitleRef::External(sync.file)) {
            prefs.secondary = None;
        }
        let mut store = lock(&s.resume);
        let mut playback = store.preferences_for_key(key);
        playback.sub_delay = Some(sync.original_delay);
        // The source is re-added by path if needed; only embedded IDs are stable across loads.
        match sync.original {
            SubtitleRef::Embedded(id) => {
                playback.subtitle_track = Some(SubtitleTrackChoice::Track(id));
                prefs.primary_external = None;
            }
            SubtitleRef::External(path) => {
                playback.subtitle_track = None;
                prefs.primary_external = Some(path);
            }
        }
        store.set_subtitle_preferences(key, prefs);
        store.set_preferences_for_key(key, playback);
        Ok(true)
    }
}
