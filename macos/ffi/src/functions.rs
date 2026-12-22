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

/// Two-letter language code of the operating system.
#[uniffi::export]
pub fn os_language() -> String {
    lc::os_language()
}

/// Extensions treated as video, lowercase without the dot.
#[uniffi::export]
pub fn video_extensions() -> Vec<String> {
    lc::media::formats::VIDEO_EXTENSIONS
        .iter()
        .map(|e| e.to_string())
        .collect()
}

/// Extensions of subtitle files, lowercase without the dot (the list every app's picker offers).
#[uniffi::export]
pub fn subtitle_extensions() -> Vec<String> {
    lc::media::formats::SUBTITLE_EXTENSIONS
        .iter()
        .map(|e| e.to_string())
        .collect()
}

/// Extensions treated as audio, lowercase without the dot.
#[uniffi::export]
pub fn audio_extensions() -> Vec<String> {
    lc::media::formats::AUDIO_EXTENSIONS
        .iter()
        .map(|e| e.to_string())
        .collect()
}

/// Extensions treated as images, lowercase without the dot.
#[uniffi::export]
pub fn image_extensions() -> Vec<String> {
    lc::media::formats::IMAGE_EXTENSIONS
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

/// Whether a shortcut bound in `binding` acts while `active` is the current scope.
#[uniffi::export]
pub fn key_scope_matches(binding: KeyScope, active: KeyScope) -> bool {
    lc::media::profile::KeyScope::from(binding).matches(active.into())
}

/// Whether shortcuts bound in `a` and `b` can both act at the same time.
#[uniffi::export]
pub fn key_scope_overlaps(a: KeyScope, b: KeyScope) -> bool {
    lc::media::profile::KeyScope::from(a).overlaps(b.into())
}

/// The bar set the window shows: the compact bar only in a framed compact window, the timeline bar otherwise.
#[uniffi::export]
pub fn bar_set_shown(bar: BarSet, framed: bool) -> BarSet {
    lc::media::profile::BarSet::from(bar).shown(framed).into()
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

/// Which playback commands a menu offers for `context`.
#[uniffi::export]
pub fn command_capabilities(context: CommandContext) -> CommandCapabilities {
    lc::media::commands::capabilities(&context.into()).into()
}

/// A log recording format the player converts, for the Log colors menu.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LogColorFormat {
    /// The text `Player::set_log_colors` takes.
    pub id: String,
    /// The name in the menu, the same in every language.
    pub label: String,
}

/// The log recording formats, in menu order.
#[uniffi::export]
pub fn log_color_formats() -> Vec<LogColorFormat> {
    lc::media::log_video::LogProfile::ALL
        .into_iter()
        .map(|p| LogColorFormat {
            id: p.id().into(),
            label: p.label().into(),
        })
        .collect()
}

/// Whether the path has a video or audio extension.
#[uniffi::export]
pub fn is_media_file(path: String) -> bool {
    lc::media::formats::is_media_file(Path::new(&path))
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

/// The largest volume the controls reach in percent: 130 while playing here, 100 while the window controls a TV.
#[uniffi::export]
pub fn volume_limit(casting: bool) -> f64 {
    lc::volume_limit(casting)
}

/// Seconds the seek step row offers.
#[uniffi::export]
pub fn offered_seek_steps() -> Vec<u32> {
    lc::settings::choices::SEEK_STEPS.to_vec()
}

/// Percent the volume step row offers.
#[uniffi::export]
pub fn offered_volume_steps() -> Vec<u32> {
    lc::settings::choices::VOLUME_STEPS.to_vec()
}

/// The slideshow interval choices in seconds, with `current` added in its sorted place when it is not on the list.
#[uniffi::export]
pub fn offered_slideshow_intervals(current: u32) -> Vec<u32> {
    lc::settings::choices::slideshow_choices(current).0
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

/// The subtitle mode choices in display order.
#[uniffi::export]
pub fn offered_subtitle_modes() -> Vec<SubtitleMode> {
    lc::settings::choices::SUBTITLE_MODES
        .map(Into::into)
        .to_vec()
}

/// The skip-intro choices in display order.
#[uniffi::export]
pub fn offered_skip_modes() -> Vec<SkipMode> {
    lc::settings::choices::SKIP_MODES.map(Into::into).to_vec()
}

/// The window-size choices in display order.
#[uniffi::export]
pub fn offered_window_sizes() -> Vec<WindowSize> {
    lc::settings::choices::WINDOW_SIZES.map(Into::into).to_vec()
}

/// The speech model choices in display order.
#[uniffi::export]
pub fn offered_speech_models() -> Vec<SpeechModel> {
    lc::settings::choices::SPEECH_MODELS
        .map(Into::into)
        .to_vec()
}

/// The translation model choices in display order.
#[uniffi::export]
pub fn offered_translation_models() -> Vec<TranslationChoice> {
    lc::settings::choices::TRANSLATION_MODELS
        .map(Into::into)
        .to_vec()
}

/// The playback speeds the menus offer, in order.
#[uniffi::export]
pub fn offered_speeds() -> Vec<f64> {
    lc::media::commands::SPEEDS.to_vec()
}

/// The rotations the Rotate menu offers, in degrees clockwise.
#[uniffi::export]
pub fn offered_rotations() -> Vec<u32> {
    lc::media::commands::ROTATIONS.to_vec()
}

/// ISO 639-1 codes of the languages offered for the preferred audio and subtitle languages, in list order.
#[uniffi::export]
pub fn preferred_languages() -> Vec<String> {
    lc::media::tracks::PREFERRED_LANGUAGES
        .iter()
        .map(|c| c.to_string())
        .collect()
}

/// The choices of a preferred-language row: the language codes in display order (a current language that
/// is not offered comes first, in lowercase), then the app adds its "no preference" option.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LanguageOptions {
    pub codes: Vec<String>,
    /// The option matching the current language; `codes.len()` (the "no preference" option) when none.
    pub selected: u32,
}

/// Choices of a preferred-language row and the one matching `current` (the first preferred language).
#[uniffi::export]
pub fn preferred_language_options(current: Option<String>) -> LanguageOptions {
    let options = lc::media::tracks::preferred_language_options(current.as_deref());
    LanguageOptions {
        selected: u32::try_from(options.selected).unwrap_or(u32::MAX),
        codes: options.codes,
    }
}

/// Preferred-language list after choosing option `index` of a row built from `preferred_language_options`
/// for `list`: the choice goes first, the other entries stay as fall-backs (at most three in all).
#[uniffi::export]
pub fn apply_preferred_language(list: Vec<String>, index: u32) -> Vec<String> {
    lc::media::tracks::apply_preferred_language(&list, index as usize)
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

/// Whether two paths name the same file the way the recent list compares them.
#[uniffi::export]
pub fn same_recent_file(a: String, b: String) -> bool {
    lc::library::recent::same_recent_file(Path::new(&a), Path::new(&b))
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
