//! Transport and playlist: open, pause, seek, volume, chapters and folder navigation.

use super::hand_over::{Step, Stepped};
use super::*;

/// Maximum player volume in percent (allows boosting above 100 %).
pub const VOLUME_MAX: f64 = 130.0;

/// The volume of 100 %: the top of the range while the window controls a TV, and the mark where the
/// boost above it starts.
pub const VOLUME_NORMAL: f64 = 100.0;

/// The largest volume the controls reach: [`VOLUME_MAX`] while playing here, [`VOLUME_NORMAL`] while the
/// window controls a TV.
pub fn volume_limit(casting: bool) -> f64 {
    if casting { VOLUME_NORMAL } else { VOLUME_MAX }
}

/// The volume after `steps` steps of `step` percent from `current`, kept between 0 and `limit`
/// (see [`volume_limit`]).
pub fn step_volume(current: f64, steps: i32, step: u32, limit: f64) -> f64 {
    (current + f64::from(steps) * f64::from(step)).clamp(0.0, limit)
}

/// A change of the volume, and whether it also ends a mute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeChange {
    pub volume: f64,
    pub unmute: bool,
}

/// Whether setting the volume to `volume` ends a mute: turning it up does (the keys, the wheel and the slider),
/// turning it down or to zero does not.
pub fn volume_unmutes(volume: f64, raising: bool) -> bool {
    raising && volume > 0.0
}

/// The volume after `steps` steps of `step` percent from `current` while `casting` (see [`step_volume`]), and
/// whether it unmutes.
pub fn volume_change(current: f64, steps: i32, step: u32, casting: bool) -> VolumeChange {
    let volume = step_volume(current, steps, step, volume_limit(casting));
    VolumeChange {
        volume,
        unmute: volume_unmutes(volume, steps > 0),
    }
}

/// Whether the volume is out of reach: the sound goes undecoded to a receiver (`passthrough`, the negotiated
/// output and not just the setting) and no TV is being cast to.
pub fn volume_locked(passthrough: bool, casting: bool) -> bool {
    passthrough && !casting
}

/// Whether the mute is out of reach: only the receiver sets the volume, but a mute that is on can still be turned
/// off, so one set before the bitstream started is not stuck.
pub fn mute_locked(passthrough: bool, casting: bool, muted: bool) -> bool {
    volume_locked(passthrough, casting) && !muted
}

/// A path that is not a regular file cannot be opened; the refusal leaves the playing file alone.
fn require_file(path: &Path) -> Result<()> {
    if path.is_file() {
        Ok(())
    } else {
        Err(CoreError::OpenRefused(format!(
            "not a file: {}",
            path.display()
        )))
    }
}

/// Checks a file on disk before mpv touches it: unsupported camera RAW files and tracker `.mod`
/// files are refused without altering current playback.
fn check_playable_file(path: &Path) -> Result<()> {
    require_file(path)?;
    if let Some(maker) = crate::media::formats::unsupported_raw_maker(path) {
        return Err(CoreError::UnsupportedRaw {
            maker: maker.to_string(),
        });
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mod"))
        && !crate::media::formats::is_mpeg_ps_mod(path)
    {
        return Err(CoreError::OpenRefused(format!(
            "not an MPEG program stream: {}",
            path.display()
        )));
    }
    Ok(())
}

/// The first file of an AVCHD folder and its playlist, `None` for any other path.
fn avchd_start(path: &Path) -> Option<(PathBuf, FolderPlaylist)> {
    if !path.is_dir() {
        return None;
    }
    let playlist = FolderPlaylist::for_avchd(path)?;
    let first = playlist.current().map(Path::to_path_buf)?;
    Some((first, playlist))
}

/// What [`Player::open`](super::Player::open) would refuse for `path`, found without opening anything:
/// a path that is not a file (a folder is fine when it is an AVCHD recording, an address is fine), an
/// unsupported camera RAW file, a tracker `.mod` file. Reads the file system. The apps ask before they
/// stop the TV or the speech work for a new file, so a refused open changes nothing.
pub fn check_open(path: &Path) -> Result<()> {
    if address::from_path(path).is_some() || avchd_start(path).is_some() {
        return Ok(());
    }
    check_playable_file(path)
}

/// What [`Player::open_files`](super::Player::open_files) would refuse for these paths, found
/// without opening anything: no file of the selection can be played.
pub fn check_open_files(paths: impl IntoIterator<Item = impl AsRef<Path>>) -> Result<()> {
    first_playable(paths).map(|_| ())
}

/// The file a selection starts with and the playlist around it, or a refusal when it has none.
fn first_playable(
    paths: impl IntoIterator<Item = impl AsRef<Path>>,
) -> Result<(PathBuf, FolderPlaylist)> {
    let paths: Vec<PathBuf> = paths
        .into_iter()
        .map(|p| p.as_ref().to_path_buf())
        .collect();
    let (playlist, path) = FolderPlaylist::for_selected_open(&paths);
    let Some(path) = path else {
        if let Some(maker) = paths
            .iter()
            .filter(|p| p.is_file())
            .find_map(|p| crate::media::formats::unsupported_raw_maker(p))
        {
            return Err(CoreError::UnsupportedRaw {
                maker: maker.to_string(),
            });
        }
        return Err(CoreError::OpenRefused("no supported media files".into()));
    };
    check_playable_file(&path)?;
    Ok((path, playlist))
}

impl Shared {
    /// Runs a command that moves the playback position, after flagging the seek so the playback restart
    /// that follows it refreshes the position and the 360 level.
    fn seek_command(&self, args: &[&str]) -> Result<()> {
        self.seek_command_for(args, None)
    }

    fn seek_command_for(&self, args: &[&str], loaded_at: Option<Instant>) -> Result<()> {
        let mut file = lock(&self.file);
        // Nothing to seek in a 3D model.
        if self.model_open() {
            return Ok(());
        }
        if let Some(expected) = loaded_at {
            if file.is_loaded_at(expected) {
                // Submit while loads are excluded. The event loop handles the command reply.
                self.mpv.command_async(0, args)?;
                file.seek_flag = true;
                file.goes_on_here();
            }
            return Ok(());
        }
        file.seek_flag = true;
        file.goes_on_here();
        drop(file);
        self.mpv.command(args)
    }
}

impl Player {
    /// Loads a file (replacing the current one) and builds its folder playlist. A request that cannot
    /// start (not a file, tracker `.mod`, or unsupported camera RAW) fails with
    /// [`CoreError::OpenRefused`] or [`CoreError::UnsupportedRaw`] before anything changes.
    pub fn open(&self, path: &Path) -> Result<()> {
        let result = self.open_inner(path);
        self.settle_open(result.is_ok());
        result
    }

    fn open_inner(&self, path: &Path) -> Result<()> {
        let s = self.alive()?;
        s.another_file_wanted();
        if let Some(address) = address::from_path(path) {
            return s.load_address(address);
        }
        if let Some((first, playlist)) = avchd_start(path) {
            let split = crate::media::split::for_file(&first);
            let plan = s.load_plan(&first, split)?;
            return s.load_planned(&first, Some(playlist), plan);
        }
        check_playable_file(path)?;
        let (playlist, split) = FolderPlaylist::for_open(path);
        let plan = s.load_plan(path, split)?;
        s.load_planned(path, Some(playlist), plan)
    }

    /// Opens a direct HTTP(S) address and clears the local playlist.
    pub fn open_address(&self, input: &str) -> Result<()> {
        let result = self.open_address_inner(input);
        self.settle_open(result.is_ok());
        result
    }

    fn open_address_inner(&self, input: &str) -> Result<()> {
        let s = self.alive()?;
        s.another_file_wanted();
        s.load_address(address::parse(input)?)
    }

    /// Replaces the playlist with the supported files in the selection and opens the first one. Two or
    /// more paths are files chosen together: they play one after another.
    pub fn open_files(&self, paths: impl IntoIterator<Item = impl AsRef<Path>>) -> Result<()> {
        let result = self.open_files_inner(paths);
        self.settle_open(result.is_ok());
        result
    }

    fn open_files_inner(&self, paths: impl IntoIterator<Item = impl AsRef<Path>>) -> Result<()> {
        let s = self.alive()?;
        s.another_file_wanted();
        let mut paths: Vec<PathBuf> = paths
            .into_iter()
            .map(|p| p.as_ref().to_path_buf())
            .collect();
        // A model that cannot be read is skipped like a camera RAW file when another file of the
        // selection can open; the error is the model's when none can.
        let mut refused = None;
        loop {
            let (path, playlist) = match first_playable(&paths) {
                Ok(first) => first,
                Err(e) => return Err(refused.unwrap_or(e)),
            };
            match s.load(&path, Some(playlist)) {
                Err(e)
                    if e.is_open_refused()
                        && crate::media::formats::is_model_file(&path)
                        && paths.len() > 1 =>
                {
                    paths.retain(|p| *p != path);
                    refused.get_or_insert(e);
                }
                Err(e) => return Err(refused.unwrap_or(e)),
                Ok(()) => return Ok(()),
            }
        }
    }

    /// Replaces the playlist with an ordered selection without reloading: the file that is playing
    /// stays current. Used to grow a selection while its first file is already playing.
    pub fn set_selection(&self, paths: &[PathBuf]) -> Result<()> {
        let s = self.alive()?;
        let current = lock(&s.file)
            .playlist
            .as_ref()
            .and_then(|p| p.current())
            .map(Path::to_path_buf);
        // Folders and files are read here, before the playback state is locked.
        let present: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file() || p.is_dir()).collect();
        let mut playlist = FolderPlaylist::from_selection(present, current.as_deref());
        let mut f = lock(&s.file);
        playlist.set_repeat(f.repeat);
        playlist.set_shuffle(f.shuffle);
        let stop_show = playlist.items().len() <= 1 && s.stop_slideshow_locked();
        f.playlist = Some(playlist);
        drop(f);
        if stop_show {
            s.notify_state_async();
        }
        Ok(())
    }

    /// Sets playlist repeat for the current and future playlists. [`Repeat::File`] loops the
    /// current file through mpv's `loop-file` (set first: an error leaves the repeat unchanged).
    pub fn set_repeat(&self, repeat: Repeat) -> Result<()> {
        self.mpv_command(&[
            "set",
            "loop-file",
            if repeat == Repeat::File { "inf" } else { "no" },
        ])?;
        let mut f = lock(&self.alive()?.file);
        f.repeat = repeat;
        if let Some(playlist) = &mut f.playlist {
            playlist.set_repeat(repeat);
        }
        Ok(())
    }

    /// Sets shuffle for the current and future playlists.
    pub fn set_shuffle(&self, enabled: bool) -> Result<()> {
        let mut f = lock(&self.alive()?.file);
        f.shuffle = enabled;
        if let Some(playlist) = &mut f.playlist {
            playlist.set_shuffle(enabled);
        }
        Ok(())
    }

    /// Pauses or resumes. Resuming on the last frame of a finished file plays it again from the start.
    pub fn toggle_pause(&self) -> Result<()> {
        let Some(s) = self.playing()? else {
            return Ok(());
        };
        let paused = s.mpv.get_property_bool("pause").unwrap_or(false);
        if paused && (s.is_waiting() || self.restart_if_finished()?) {
            return Ok(());
        }
        lock(&s.file).paused_by_cast = false;
        s.mpv.command(&["cycle", "pause"])
    }

    /// Pauses or resumes. Resuming on the last frame of a finished file plays it again from the start.
    pub fn set_paused(&self, paused: bool) -> Result<()> {
        // A pause set while a 3D model is open would stay for the next video.
        let Some(s) = self.playing()? else {
            return Ok(());
        };
        if !paused && (s.is_waiting() || self.restart_if_finished()?) {
            return Ok(());
        }
        if !paused {
            lock(&s.file).paused_by_cast = false;
        }
        s.mpv.set_property_bool("pause", paused)
    }

    /// With `keep-open` the player stays paused on the last frame at the end of a file, and plain
    /// unpausing would do nothing there. Asks mpv directly, not the cached state, so a resume right
    /// after the end is not missed. Returns whether playback restarted.
    fn restart_if_finished(&self) -> Result<bool> {
        let s = self.alive()?;
        // On its way to where a TV was: mpv may not have left the end yet.
        if lock(&s.file).elsewhere.is_some() {
            return Ok(false);
        }
        if !s.mpv.get_property_bool("eof-reached").unwrap_or(false) {
            return Ok(false);
        }
        s.mpv.command(&["seek", "0", "absolute", "exact"])?;
        s.mpv.set_property_bool("pause", false)?;
        Ok(true)
    }

    pub fn seek_absolute(&self, secs: f64) -> Result<()> {
        self.seek_absolute_with(secs, SeekPrecision::Default)
    }

    /// Seeks to an absolute position with the given precision (keyframe-only while scrubbing,
    /// exact on release).
    pub fn seek_absolute_with(&self, secs: f64, precision: SeekPrecision) -> Result<()> {
        self.seek_absolute_for(secs, precision, None)
    }

    /// Whether the file that is open is the load that reported `loaded_at`.
    pub fn is_loaded_at(&self, loaded_at: Instant) -> bool {
        self.alive()
            .is_ok_and(|s| lock(&s.file).is_loaded_at(loaded_at))
    }

    /// Queues a seek for the load that reported `loaded_at`. Ignores a stale request.
    pub fn seek_loaded_file(&self, loaded_at: Instant, secs: f64) -> Result<()> {
        self.seek_absolute_for(secs, SeekPrecision::Default, Some(loaded_at))
    }

    fn seek_absolute_for(
        &self,
        secs: f64,
        precision: SeekPrecision,
        loaded_at: Option<Instant>,
    ) -> Result<()> {
        let s = self.alive()?;
        check_finite(secs)?;
        s.seek_command_for(
            &["seek", &format!("{:.3}", secs.max(0.0)), precision.flags()],
            loaded_at,
        )
    }

    /// Steps one frame forward (pauses playback).
    pub fn frame_step(&self) -> Result<()> {
        let s = self.alive()?;
        s.seek_command(&["frame-step"])
    }

    /// Steps one frame back (pauses playback).
    pub fn frame_back_step(&self) -> Result<()> {
        let s = self.alive()?;
        s.seek_command(&["frame-back-step"])
    }

    /// `(index, count)` of the current file in the playlist (`None` before any file).
    pub fn folder_position(&self) -> Option<(usize, usize)> {
        lock(&self.shared.file)
            .playlist
            .as_ref()
            .map(|p| (p.index(), p.items().len()))
    }

    /// Whether the files of the current playlist were chosen together
    /// (see [`FolderPlaylist::is_selection`]).
    pub fn plays_selection(&self) -> bool {
        lock(&self.shared.file)
            .playlist
            .as_ref()
            .is_some_and(FolderPlaylist::is_selection)
    }

    /// Whether the current playlist is being played in shuffled order.
    pub fn is_shuffled(&self) -> bool {
        lock(&self.shared.file)
            .playlist
            .as_ref()
            .is_some_and(|p| p.is_shuffled())
    }

    /// A snapshot in playback order, for a shell that is displaying the playlist.
    pub fn playlist(&self) -> Option<FolderPlaylist> {
        lock(&self.shared.file).playlist.clone()
    }

    /// Plays the selected row without replacing its playlist. Stale rows are ignored.
    pub fn play_playlist_item(&self, index: usize, path: &Path) -> Result<bool> {
        let result = self.play_playlist_item_inner(index, path);
        self.settle_open(matches!(result, Ok(true)));
        result
    }

    fn play_playlist_item_inner(&self, index: usize, path: &Path) -> Result<bool> {
        let s = self.alive()?;
        let stale = |f: &FileCtx| {
            f.playlist.as_ref().is_none_or(|playlist| {
                playlist.index() == index
                    || playlist.items().get(index).is_none_or(|item| item != path)
            })
        };
        if stale(&lock(&s.file)) {
            return Ok(false);
        }
        if !path.is_file() {
            return Err(CoreError::Io(format!("not a file: {}", path.display())));
        }
        s.another_file_wanted();
        // Reads the files, so it runs without the lock; the checks are repeated once it is taken.
        let plan = s.load_plan(path, crate::media::split::for_file(path))?;
        {
            let mut f = lock(&s.file);
            if stale(&f) {
                return Ok(false);
            }
            if !path.is_file() {
                return Err(CoreError::Io(format!("not a file: {}", path.display())));
            }
            let played = plan.identity(path).to_path_buf();
            f.skipped = 0;
            s.load_file(&mut f, path, None, plan, false)?;
            if let Some(playlist) = &mut f.playlist {
                playlist.select(index);
                // The entry names the file that plays (the `_10_` file when its pair cannot be used).
                playlist.set_current_path(&played);
            }
        }
        s.flush_resume();
        Ok(true)
    }

    /// An open by the user is over: what a Blender job it cancelled held back is released if no file
    /// was opened (and dropped if one was).
    fn settle_open(&self, opened: bool) {
        if let Ok(s) = self.alive() {
            if opened {
                lock(&s.blend_carry).take();
            } else {
                s.release_carried();
            }
        }
    }

    pub fn seek_relative(&self, secs: f64) -> Result<()> {
        let s = self.alive()?;
        check_finite(secs)?;
        s.seek_command(&["seek", &format!("{secs:.3}"), "relative+exact"])
    }

    /// Volume in percent, clamped to 0..=[`VOLUME_MAX`].
    /// This is the user's volume (keys, wheel, slider, menu, media keys, remote): it is kept, shown
    /// in the state and saved; a sleep-timer fade in progress scales from it at once.
    pub fn set_volume(&self, volume: f64) -> Result<()> {
        check_finite(volume)?;
        let s = self.alive()?;
        let volume = volume.clamp(0.0, VOLUME_MAX);
        let output = lock(&s.volume).set_user(volume);
        lock(&s.state).volume = volume;
        s.mpv.set_property_f64("volume", output)
    }

    /// The sleep timer's fade: the output plays at `gain` (0..=1) times the user's volume, which
    /// stays as it is. 1 ends the fade.
    pub fn set_fade_gain(&self, gain: f64) -> Result<()> {
        let s = self.alive()?;
        let output = lock(&s.volume).set_gain(gain);
        s.mpv.set_property_f64("volume", output)
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        self.alive()?.mpv.set_property_bool("mute", muted)
    }

    /// Applies and remembers a speed factor for the loaded source, clamped to 0.25..=4.0.
    pub fn set_speed(&self, speed: f64) -> Result<()> {
        check_finite(speed)?;
        let speed = speed.clamp(0.25, 4.0);
        self.alive()?.change_file_preferences(
            |mpv| {
                mpv.set_property_f64("speed", speed)?;
                log::debug!("playback speed set to {speed}x");
                Ok(())
            },
            |prefs| prefs.speed = Some(speed),
        )
    }

    pub fn next_chapter(&self) -> Result<()> {
        self.step_chapter(1)
    }

    pub fn previous_chapter(&self) -> Result<()> {
        self.step_chapter(-1)
    }

    fn step_chapter(&self, delta: i64) -> Result<()> {
        let s = self.alive()?;
        let count = s.mpv.get_property_i64("chapters").unwrap_or(0);
        if count == 0 {
            return Ok(());
        }
        let current = s.mpv.get_property_i64("chapter").unwrap_or(0);
        if delta > 0 && current + 1 >= count {
            return Ok(());
        }
        s.seek_command(&["add", "chapter", &delta.to_string()])
    }

    /// Plays the next file in the playlist. `Ok(false)` when there is no next file.
    pub fn next_in_folder(&self) -> Result<bool> {
        self.step_folder(true)
    }

    /// Plays the previous file in the playlist. `Ok(false)` when there is no previous file.
    pub fn previous_in_folder(&self) -> Result<bool> {
        self.step_folder(false)
    }

    fn step_folder(&self, forward: bool) -> Result<bool> {
        let s = self.alive()?;
        let step = s.hand_over_step(forward);
        let stepped = self.step_folder_now(forward, step);
        // An overtaken step leaves the hand-over to what came after it.
        let stands = |step| s.step_stands(&lock(&s.file), step);
        if !matches!(stepped, Ok(true)) && step.is_some_and(stands) {
            s.hand_over_ends();
        }
        stepped
    }

    /// `step`: this one opens the file for a TV.
    fn step_folder_now(&self, forward: bool, step: Option<Step>) -> Result<bool> {
        let s = self.alive()?;
        {
            let mut f = lock(&s.file);
            if f.playlist.is_none() {
                return Ok(false);
            }
            f.skipped = 0;
        }
        let target = s.step_playlist(forward, step);
        match target {
            Some(p) => {
                // A file that cannot open (a model that cannot be read, like a picture that cannot be
                // decoded) leaves the playlist index on it: the next step goes past it. In a selection
                // going on does that by itself.
                let opened = match step {
                    Some(step) => s.load_step(&p, step),
                    None => s.load(&p, None).map(|()| Stepped::Opened),
                };
                match opened {
                    Ok(Stepped::Opened) => {}
                    Ok(Stepped::Overtaken) => return Ok(false),
                    Err(e) if forward && s.open_after_failed() => {
                        let message = format!("cannot open {}: {e}", p.display());
                        s.call_listener("on_file_skipped", |l| l.on_file_skipped(message));
                    }
                    Err(e) => return Err(e),
                }
                Ok(true)
            }
            None => {
                s.slideshow_interact();
                Ok(false)
            }
        }
    }

    /// While `true` a TV plays in place of this player, which does not start: not when it is told to, and not
    /// for a file opened at the end of another one. Pausing works.
    pub fn set_waiting(&self, waiting: bool) {
        if waiting {
            // The cast follows the user from here on: a pause is theirs.
            lock(&self.shared.file).paused_by_cast = false;
        }
        self.shared.waiting.store(waiting, Ordering::SeqCst);
    }

    /// The load `loaded_at` was seen to its end on a TV: the player stays paused, but nobody paused it.
    /// Another file that is opened plays, unless the user plays or jumps in this one first (then a pause
    /// is theirs again). Ignored when another load is open.
    pub fn ended_elsewhere(&self, loaded_at: Instant) {
        let mut file = lock(&self.shared.file);
        if file.is_loaded_at(loaded_at) {
            file.paused_by_cast = true;
        }
    }

    /// The load of the open file, as reported in `MediaInfo::loaded_at`. `None` while nothing is loaded.
    pub fn loaded_at(&self) -> Option<Instant> {
        let file = lock(&self.shared.file);
        file.loaded.then_some(file.loaded_at).flatten()
    }

    /// Tells where a TV has got to in the load `loaded_at` while this player waits, paused: from now on that
    /// is the position saved for the file, whatever ends the playback (another file, closing the app, a
    /// crash). Ignored when another load is open. It counts until the playback goes on or jumps here.
    pub fn set_position_elsewhere(&self, loaded_at: Instant, secs: f64) {
        let mut file = lock(&self.shared.file);
        if secs.is_finite() && secs >= 0.0 && file.is_loaded_at(loaded_at) {
            file.elsewhere = Some(secs);
        }
    }

    /// The TV is done: the load `loaded_at` goes to the position it had got to, which stays the one to save
    /// until the playback goes on. Ignored when another load is open.
    pub fn move_from_elsewhere(&self, loaded_at: Instant, secs: f64) {
        self.set_position_elsewhere(loaded_at, secs);
        let mut file = lock(&self.shared.file);
        if file.elsewhere != Some(secs) || !file.is_loaded_at(loaded_at) {
            return;
        }
        let args = ["seek", &format!("{secs:.3}"), SeekPrecision::Exact.flags()];
        match self.alive().and_then(|s| s.mpv.command_async(0, &args)) {
            Ok(()) => file.seek_flag = true,
            Err(e) => log::warn!("cannot go to the position of the TV: {e}"),
        }
    }

    /// Writes the current position of the loaded file to the resume store now, with the same
    /// rules as the periodic save and the one in [`Player::shutdown`], and keeps playing. For a host
    /// that may be killed soon after (a session about to end) but is not stopping yet.
    pub fn save_resume_now(&self) {
        if !self.shared.stop.load(Ordering::SeqCst) {
            self.shared.save_resume();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_steps_stop_at_the_limit_of_the_target() {
        assert_eq!(volume_limit(false), 130.0);
        assert_eq!(volume_limit(true), 100.0);
        assert_eq!(step_volume(100.0, 1, 5, volume_limit(false)), 105.0);
        assert_eq!(step_volume(128.0, 1, 5, volume_limit(false)), 130.0);
        assert_eq!(step_volume(98.0, 1, 5, volume_limit(true)), 100.0);
        assert_eq!(step_volume(2.0, -1, 5, volume_limit(false)), 0.0);
        assert_eq!(step_volume(50.0, -3, 2, volume_limit(false)), 44.0);
    }

    #[test]
    fn turning_the_volume_up_unmutes_and_down_does_not() {
        let up = volume_change(100.0, 1, 5, false);
        assert_eq!((up.volume, up.unmute), (105.0, true));
        let down = volume_change(100.0, -1, 5, false);
        assert_eq!((down.volume, down.unmute), (95.0, false));
        assert!(volume_change(0.0, 1, 5, false).unmute);
        assert!(volume_change(130.0, 1, 5, false).unmute);
        assert!(!volume_change(0.0, -1, 5, false).unmute);
        assert!(!volume_unmutes(0.0, true));
        assert!(volume_unmutes(40.0, true));
        assert!(!volume_unmutes(40.0, false));
        assert_eq!(volume_change(98.0, 1, 5, true).volume, 100.0);
    }

    #[test]
    fn passthrough_locks_the_volume_and_a_mute_that_is_off() {
        assert!(volume_locked(true, false));
        assert!(!volume_locked(false, false));
        assert!(!volume_locked(true, true));
        assert!(mute_locked(true, false, false));
        assert!(!mute_locked(true, false, true));
        assert!(!mute_locked(false, false, false));
        assert!(!mute_locked(true, true, false));
    }

    #[test]
    fn an_intro_seek_requires_the_original_load_to_be_ready() {
        let a = Instant::now();
        let mut file = FileCtx {
            loaded: true,
            loaded_at: Some(a),
            ..FileCtx::default()
        };
        assert!(file.is_loaded_at(a));
        file.loaded = false;
        assert!(!file.is_loaded_at(a));
        let b = a + Duration::from_secs(1);
        file.loaded = true;
        file.loaded_at = Some(b);
        assert!(!file.is_loaded_at(a));
        assert!(file.is_loaded_at(b));
    }

    #[test]
    fn a_directory_is_refused_not_failed() {
        let dir = std::env::temp_dir();
        let err = require_file(&dir).expect_err("a folder is not a file");
        assert!(err.is_open_refused(), "{err}");
    }

    #[test]
    fn a_missing_path_is_refused() {
        let err = require_file(Path::new("/definitely/not/here.mkv")).expect_err("missing");
        assert!(err.is_open_refused(), "{err}");
        assert_eq!(err.open_failure(), crate::OpenFailure::Refused);
    }

    #[test]
    fn a_selection_without_media_is_refused() {
        let err = first_playable(["notes.txt", "dir/readme.md"]).expect_err("nothing playable");
        assert!(err.is_open_refused(), "{err}");
    }

    #[test]
    fn other_errors_are_not_refusals() {
        assert!(!CoreError::Io("x".into()).is_open_refused());
        assert!(!CoreError::Shutdown.is_open_refused());
    }

    #[test]
    fn unsupported_raw_and_tracker_mod_are_refused_before_mpv() {
        let dir = tempfile::tempdir().unwrap();
        let r3d = dir.path().join("clip.R3D");
        std::fs::write(&r3d, b"\x00\x00\x01\x44RED1\x04\x01").unwrap();
        let err = check_playable_file(&r3d).unwrap_err();
        assert!(err.is_open_refused());
        assert_eq!(err.unsupported_raw_maker(), Some("RED"));
        assert_eq!(
            err.open_failure(),
            crate::OpenFailure::UnsupportedRaw {
                maker: "RED".into()
            }
        );

        let err_sel = first_playable([&r3d]).unwrap_err();
        assert_eq!(err_sel.unsupported_raw_maker(), Some("RED"));

        let tracker_mod = dir.path().join("song.mod");
        std::fs::write(&tracker_mod, b"MOD TITLE\x00\x00\x00\x00\x00").unwrap();
        let err_mod = check_playable_file(&tracker_mod).unwrap_err();
        assert!(err_mod.is_open_refused());
        assert_eq!(err_mod.unsupported_raw_maker(), None);

        let mpeg_mod = dir.path().join("MOV001.MOD");
        std::fs::write(&mpeg_mod, b"\x00\x00\x01\xba\x44\x00\x04\x00").unwrap();
        assert!(check_playable_file(&mpeg_mod).is_ok());
    }
}
