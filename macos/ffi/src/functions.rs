use std::path::Path;

use lanterna_core as lc;

use crate::sync::lock_unpoisoned;
use crate::*;

/// Loads `<dir>/settings.toml`, creating it with defaults when missing. `language` is the user's
/// interface language (a BCP-47 tag such as "it-IT"); it only picks the first-run audio and
/// subtitle languages, an existing file is left as it is. `None` falls back to the environment.
#[uniffi::export]
pub fn load_settings(dir: String, language: Option<String>) -> Res<Settings> {
    // A settings folder that cannot be written (read-only, full disk) must not stop the app: it runs on
    // the defaults, as the Windows and Linux apps do.
    let core = lc::Settings::load_with_language(Path::new(&dir), language.as_deref())
        .unwrap_or_else(|_| lc::Settings::for_language(language.as_deref()));
    remember_core_settings(&core);
    Ok(core.into())
}

#[uniffi::export]
pub fn save_settings(settings: Settings, dir: String) -> Res<()> {
    save_settings_in(settings, Path::new(&dir))
}

/// Held while the settings file is read and written back, so that the one-time cleanup of the saved keys
/// and a save of the window never overwrite each other.
static SETTINGS_FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Saves the mirrored fields over the settings stored in `dir`: every other stored field stays as it is.
fn save_settings_in(settings: Settings, dir: &Path) -> Res<()> {
    let _file = lock_unpoisoned(&SETTINGS_FILE);
    let base = if dir.join(lc::settings::SETTINGS_FILE).is_file() {
        lc::Settings::load(dir).ok()
    } else {
        None
    };
    let core = settings.overlay(base.unwrap_or_else(last_core_settings));
    core.save(dir)?;
    remember_core_settings(&core);
    Ok(())
}

/// Removes, once, the API keys that earlier versions kept in the macOS Keychain for the online translation
/// services (the translation never leaves this Mac now). Returns how many were removed. The setting
/// `credentials_cleaned` records that it ran, so a later start does nothing; a failure is logged and tried
/// again at the next start. A debug build cleans nothing unless `LANTERNA_DEBUG_KEYCHAIN_PREFIX` names a
/// test entry under `Lanterna/test`. Blocks on the Keychain: call it off the main thread.
#[uniffi::export]
pub fn clean_saved_keys(dir: String) -> u32 {
    clean_saved_keys_with(
        Path::new(&dir),
        &speech::keychain::legacy_prefix(),
        speech::keychain::delete_legacy_keys,
    )
}

fn clean_saved_keys_with(
    dir: &Path,
    prefix: &str,
    delete: impl FnOnce(&str) -> Result<usize, String>,
) -> u32 {
    {
        let _file = lock_unpoisoned(&SETTINGS_FILE);
        match lc::Settings::load(dir) {
            Ok(settings) if settings.credentials_cleaned => return 0,
            Ok(_) => {}
            Err(e) => {
                log::warn!("keychain cleanup: cannot read the settings: {e}");
                return 0;
            }
        }
    }
    if prefix.is_empty() {
        return 0;
    }
    let removed = match delete(prefix) {
        Ok(count) => count,
        Err(e) => {
            log::warn!("keychain cleanup failed ({e}); it will run again at the next start");
            return 0;
        }
    };
    log::info!("keychain cleanup: removed {removed} saved key(s)");
    // Only the real cleanup is remembered: a test prefix must not stop the real one from running later.
    if prefix == speech::keychain::LEGACY_SERVICE {
        let _file = lock_unpoisoned(&SETTINGS_FILE);
        match lc::Settings::load(dir) {
            Ok(mut settings) => {
                settings.credentials_cleaned = true;
                match settings.save(dir) {
                    Ok(()) => {
                        if let Some(last) = lock_unpoisoned(&LAST_CORE).as_mut() {
                            last.credentials_cleaned = true;
                        }
                    }
                    Err(e) => log::warn!("keychain cleanup: cannot save the settings: {e}"),
                }
            }
            Err(e) => log::warn!("keychain cleanup: cannot read the settings: {e}"),
        }
    }
    u32::try_from(removed).unwrap_or(u32::MAX)
}

/// Config and data directories (`~/Library/Application Support/Lanterna` on macOS).
#[uniffi::export]
pub fn default_dirs() -> Dirs {
    lc::default_dirs().into()
}

/// The view a video with this projection starts with (its metadata direction, a 90 degree field).
#[uniffi::export]
pub fn initial_view(projection: Projection) -> ViewState {
    lc::ViewState::initial(&projection.into()).into()
}

/// The fragment shader of the 360 projection for a desktop OpenGL 3.2 core context (GLSL 150), with
/// its `#version` line: the one text of the maths all three apps share. The uniforms it declares
/// (`uTex`, `uSize`, `uTarget`, `uYaw` ... `uEac`) are the app's to upload.
#[uniffi::export]
pub fn sphere_fragment_shader() -> String {
    lc::video360::shader::GL.to_owned()
}

/// The other lens file of an Insta360 pair (`_00_` <-> `_10_`), whether or not it exists; `None` for any other file.
#[uniffi::export]
pub fn insta360_twin_of(path: String) -> Option<String> {
    lc::video360::insta360::twin_of(Path::new(&path)).map(|p| p.to_string_lossy().into_owned())
}

/// Extensions of subtitle files, lowercase without the dot (the list every app's picker offers).
#[uniffi::export]
pub fn subtitle_extensions() -> Vec<String> {
    lc::media::formats::SUBTITLE_EXTENSIONS
        .iter()
        .map(|e| e.to_string())
        .collect()
}

/// Kind of media a path is by its extension, `None` when it is not a media file.
#[uniffi::export]
pub fn media_kind_of_path(path: String) -> Option<MediaKind> {
    lc::media::formats::kind_of_path(Path::new(&path)).map(Into::into)
}

/// Every kind of media, in the order the open dialogs list them.
#[uniffi::export]
pub fn media_kinds() -> Vec<MediaKind> {
    lc::MediaKind::ALL.into_iter().map(Into::into).collect()
}

/// The file types the open dialogs offer, in dialog order (the "all media" entry is their union).
#[uniffi::export]
pub fn openable_formats() -> Vec<KindFormats> {
    lc::media::formats::openable()
        .into_iter()
        .map(Into::into)
        .collect()
}

/// What the player offers for a file of `kind` with `duration` and optional `image` details.
#[uniffi::export]
pub fn media_profile(kind: MediaKind, duration: f64, image: Option<ImageDetails>) -> MediaProfile {
    let image = image.map(lc::ImageDetails::from);
    lc::MediaProfile::for_parts(kind.into(), duration, image.as_ref()).into()
}

/// What the player offers while no file is open (nothing ruled out by kind).
#[uniffi::export]
pub fn default_media_profile() -> MediaProfile {
    lc::MediaProfile::default().into()
}

/// The scope the keyboard shortcuts act in for the open file: `Image` for a picture (flat or shown as a 360
/// view), `Timed` otherwise.
#[uniffi::export]
pub fn key_scope_for_state(has_media: bool, profile: MediaProfile) -> KeyScope {
    lc::media::profile::KeyScope::for_state(has_media, profile.into()).into()
}

/// What power hold the current playback needs; `None` lets the Mac and the display sleep.
#[uniffi::export]
pub fn keep_awake(
    has_media: bool,
    profile: MediaProfile,
    paused: bool,
    eof_reached: bool,
    slideshow: bool,
) -> Option<KeepAwake> {
    lc::media::profile::keep_awake(has_media, profile.into(), paused, eof_reached, slideshow)
        .map(Into::into)
}

/// Whether the picture carries a levelling the "Level horizon" setting can apply (the camera's motion data of a
/// dual-fisheye picture, the pose of an equirectangular one): the one rule every app's menu asks.
#[uniffi::export]
pub fn projection_can_level(projection: Projection) -> bool {
    lc::Projection::from(projection).can_level()
}

/// The entry of an open request (its paths in the order given) that the Insta360 full-resolution question
/// is about, by the names alone: only the entry the request starts playing, and only when it is an LRV preview.
/// An ordinary open pays nothing, the disk is not read.
#[uniffi::export]
pub fn insta360_preview_entry(paths: Vec<String>) -> Option<u32> {
    let paths: Vec<std::path::PathBuf> = paths.into_iter().map(Into::into).collect();
    lc::video360::insta360::preview_entry(&paths).map(|i| i as u32)
}

/// The full-resolution recording that replaces an entry of the request.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FullResolutionOffer {
    /// Which path of the request is the low-resolution preview.
    pub index: u32,
    /// The complete original beside it.
    pub path: String,
}

/// The entry of an open request that is an Insta360 low-resolution preview whose complete original sits
/// beside it, with that original; `None` when there is nothing to ask. Reads the disk: not for the main thread.
#[uniffi::export]
pub fn insta360_full_resolution_offer(paths: Vec<String>) -> Option<FullResolutionOffer> {
    let paths: Vec<std::path::PathBuf> = paths.into_iter().map(Into::into).collect();
    lc::video360::insta360::full_resolution_offer(&paths).map(|(index, path)| FullResolutionOffer {
        index: index as u32,
        path: path_string(&path),
    })
}

/// Throws what opening `path` would refuse, before anything is changed (see `Player::open`). Reads the
/// file system: not for the main thread.
#[uniffi::export]
pub fn check_open(path: String) -> Res<()> {
    Ok(lc::engine::player::check_open(Path::new(&path))?)
}

/// Throws what opening these files as a playlist would refuse (see `Player::open_files`).
#[uniffi::export]
pub fn check_open_files(paths: Vec<String>) -> Res<()> {
    Ok(lc::engine::player::check_open_files(&paths)?)
}

/// The track to select after `current` when cycling through `ids` (in track order): the first one when
/// `current` is not in the list, `None` ("off") after the last one when `allow_off`, else the first again.
#[uniffi::export]
pub fn next_track_id(ids: Vec<i64>, current: Option<i64>, allow_off: bool) -> Option<i64> {
    lc::media::tracks::next_track_id(&ids, current, allow_off)
}

/// The `(primary, secondary)` subtitle tracks to show when the subtitles are toggled: both `None` when
/// either is showing; else the ones shown last, as far as `ids` still has them.
#[uniffi::export]
pub fn pick_toggle_subtitles(
    ids: Vec<i64>,
    current_primary: Option<i64>,
    current_secondary: Option<i64>,
    last_primary: Option<i64>,
    last_secondary: Option<i64>,
) -> SubtitlePick {
    let (primary, secondary) = lc::media::tracks::pick_toggle_subtitles(
        &ids,
        current_primary,
        current_secondary,
        last_primary,
        last_secondary,
    );
    SubtitlePick { primary, secondary }
}

/// The tracks `pick_toggle_subtitles` chose.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SubtitlePick {
    pub primary: Option<i64>,
    pub secondary: Option<i64>,
}

/// The subtitles of this moment for the window to draw (a 360 video), empty where there are none.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HostSubtitles {
    pub primary: String,
    pub secondary: String,
    pub secondary_position: u8,
}

/// A line of them placed over the view: `top` counts from the upper edge.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HostSubtitleLine {
    pub text: String,
    pub size: f64,
    pub top: f64,
    pub height: f64,
}

/// Where the lines go in a view `height` tall whose bar takes `strip` and is `shown` (0 to 1).
#[uniffi::export]
pub fn host_subtitle_lines(
    subtitles: HostSubtitles,
    height: f64,
    strip: f64,
    shown: f64,
) -> Vec<HostSubtitleLine> {
    lc::HostSubtitles {
        primary: subtitles.primary,
        secondary: subtitles.secondary,
        secondary_position: subtitles.secondary_position,
    }
    .lines(height, strip, shown)
    .into_iter()
    .map(|line| HostSubtitleLine {
        text: line.text,
        size: line.size,
        top: line.top,
        height: line.height,
    })
    .collect()
}

/// The largest volume the controls reach in percent: 130 while playing here, 100 while the window controls a TV.
#[uniffi::export]
pub fn volume_limit(casting: bool) -> f64 {
    lc::volume_limit(casting)
}

/// A volume to set from a step of the keys or the wheel, and whether it also ends a mute.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct VolumeChange {
    pub volume: f64,
    pub unmute: bool,
}

/// The volume after `steps` steps of `step` percent from `current`, kept within the limit of the target.
#[uniffi::export]
pub fn volume_change(current: f64, steps: i32, step: u32, casting: bool) -> VolumeChange {
    let change = lc::volume_change(current, steps, step, casting);
    VolumeChange {
        volume: change.volume,
        unmute: change.unmute,
    }
}

/// Whether setting the volume to `volume` also ends a mute: turning it up does, turning it down does not.
#[uniffi::export]
pub fn volume_unmutes(volume: f64, raising: bool) -> bool {
    lc::volume_unmutes(volume, raising)
}

/// Whether the mute cannot be turned on: only the receiver sets the volume while the sound goes to it undecoded.
/// A mute that is on can still be turned off.
#[uniffi::export]
pub fn mute_locked(passthrough: bool, casting: bool, muted: bool) -> bool {
    lc::mute_locked(passthrough, casting, muted)
}

/// How many files the Recent menu lists.
#[uniffi::export]
pub fn offered_recent_menu_limit() -> u32 {
    lc::settings::choices::RECENT_MENU_LIMIT as u32
}

/// Milliseconds one press of the subtitle delay keys moves the subtitles.
#[uniffi::export]
pub fn subtitle_delay_step() -> i64 {
    lc::settings::choices::DELAY_STEP_SUB_MS
}

/// Milliseconds one press of the audio delay keys moves the sound.
#[uniffi::export]
pub fn audio_delay_step() -> i64 {
    lc::settings::choices::DELAY_STEP_AUDIO_MS
}

/// ISO 639-1 codes of the languages offered for the preferred audio and subtitle languages, in list order.
#[uniffi::export]
pub fn preferred_languages() -> Vec<String> {
    lc::media::tracks::PREFERRED_LANGUAGES
        .iter()
        .map(|c| c.to_string())
        .collect()
}

/// File name of a screenshot: `<title> <timestamp>.png`, the title made safe for a file name by the
/// same rule as on Windows and Linux (`fallback` when nothing is left).
#[uniffi::export]
pub fn screenshot_file_name(title: String, fallback: String, timestamp: String) -> String {
    lc::media::formats::screenshot_name(&title, &fallback, &timestamp)
}

/// Full path of a new screenshot in `directory`: the file name of [`screenshot_file_name`], or with
/// ` (2)`, ` (3)`... before `.png` when that name is taken (or was just handed out), so that two shots
/// in one second do not overwrite each other.
#[uniffi::export]
pub fn screenshot_file_path(
    directory: String,
    title: String,
    fallback: String,
    timestamp: String,
) -> String {
    lc::media::formats::screenshot_path(
        std::path::Path::new(&directory),
        &title,
        &fallback,
        &timestamp,
    )
    .to_string_lossy()
    .into_owned()
}

/// Seconds before the end from which a file counts as watched to the end.
#[uniffi::export]
pub fn resume_end_margin() -> f64 {
    lc::ResumeRules::default().end_margin
}

/// The repeat mode the repeat command switches to: off, the file, the folder, off again.
#[uniffi::export]
pub fn repeat_next(mode: Repeat) -> Repeat {
    match lc::Repeat::from(mode).next() {
        lc::Repeat::Off => Repeat::Off,
        lc::Repeat::File => Repeat::File,
        lc::Repeat::Folder => Repeat::Folder,
    }
}

/// Whether a file can be stepped to from place `index` of `count` in the folder playlist: the folder
/// repeat always allows it (the playlist wraps), otherwise the ends have no neighbour.
#[uniffi::export]
pub fn can_step_in_folder(index: u32, count: u32, forward: bool, repeat: Repeat) -> bool {
    lc::library::playlist::can_step(
        Some((index as usize, count as usize)),
        forward,
        repeat.into(),
    )
}

fn continue_policy(end_margin: f64) -> lc::library::recent::ContinuePolicy {
    // The watched fraction is compared as the Rust apps do, so an entry right at the threshold is
    // classified the same on every platform.
    lc::library::recent::ContinuePolicy {
        end_margin,
        ..Default::default()
    }
}

impl From<RecentEntry> for lc::RecentEntry {
    fn from(e: RecentEntry) -> Self {
        lc::RecentEntry {
            path: e.path.into(),
            position: e.position,
            duration: e.duration,
            opened_at: e.opened_at,
        }
    }
}

/// Whether a recent file was watched to the end (or within `end_margin` seconds of it): it has
/// nothing to continue and stays in the menu only.
#[uniffi::export]
pub fn recent_is_finished(entry: RecentEntry, end_margin: f64) -> bool {
    lc::library::recent::is_finished(&entry.into(), continue_policy(end_margin))
}

/// Where "Continue watching" resumes a recent file; `None` when it starts from the beginning.
#[uniffi::export]
pub fn recent_continue_position(entry: RecentEntry, end_margin: f64) -> Option<f64> {
    lc::library::recent::continue_position(&entry.into(), continue_policy(end_margin))
}

/// The rows of "Continue watching": the first unfinished files, in the order given.
#[uniffi::export]
pub fn recent_continue_entries(entries: Vec<RecentEntry>, end_margin: f64) -> Vec<RecentEntry> {
    let entries: Vec<lc::RecentEntry> = entries.into_iter().map(Into::into).collect();
    lc::library::recent::continue_entries(&entries, continue_policy(end_margin))
        .iter()
        .map(Into::into)
        .collect()
}

/// What opening a set of files does.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum OpenSelection {
    /// One file: it plays and its folder is the playlist.
    Single { path: String },
    /// An explicit playlist, in the order received.
    Playlist { paths: Vec<String> },
}

/// Decides what to open from file paths in the order received: the media files when there are any
/// (several become a playlist), else the first file. Folders and missing files are not filtered.
#[uniffi::export]
pub fn prepare_open_files(paths: Vec<String>) -> OpenSelection {
    let policy = lc::library::playlist::OpenSelectionPolicy {
        media_first: true,
        ..Default::default()
    };
    match lc::library::playlist::prepare_open(paths.into_iter().map(Into::into).collect(), policy) {
        lc::library::playlist::OpenSelection::Single(path) => OpenSelection::Single {
            path: path_string(&path),
        },
        lc::library::playlist::OpenSelection::Playlist(paths) => OpenSelection::Playlist {
            paths: paths.iter().map(|p| path_string(p)).collect(),
        },
    }
}

/// A request told apart into the address it opens or the files it opens, as on Windows and Linux.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenSplit {
    /// The one address that opens; set only when the request holds no file.
    pub address: Option<String>,
    /// The files of the request, in the order received.
    pub files: Vec<String>,
    /// What was left out, in words, when something was.
    pub notice: Option<String>,
}

/// Tells addresses from files in an open request: files win over addresses, several addresses open
/// the first.
#[uniffi::export]
pub fn split_open_request(paths: Vec<String>) -> OpenSplit {
    let (target, notice) =
        lc::library::playlist::split_addresses(paths.into_iter().map(Into::into).collect());
    let notice = notice.map(|n| n.to_string());
    match target {
        lc::library::playlist::OpenTarget::Nothing => OpenSplit {
            address: None,
            files: Vec::new(),
            notice,
        },
        lc::library::playlist::OpenTarget::Address(address) => OpenSplit {
            address: Some(path_string(&address)),
            files: Vec::new(),
            notice,
        },
        lc::library::playlist::OpenTarget::Files(files) => OpenSplit {
            address: None,
            files: files.iter().map(|p| path_string(p)).collect(),
            notice,
        },
    }
}

#[cfg(test)]
mod tests;
