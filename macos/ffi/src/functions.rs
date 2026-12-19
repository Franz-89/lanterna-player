use std::path::Path;

use lanterna_core as lc;

use crate::*;

/// Loads `<dir>/settings.toml`, creating it with defaults when missing. `language` is the user's
/// interface language (a BCP-47 tag such as "it-IT"); it only picks the first-run audio and
/// subtitle languages, an existing file is left as it is. `None` falls back to the environment.
#[uniffi::export]
pub fn load_settings(dir: String, language: Option<String>) -> Res<Settings> {
    let core = lc::Settings::load_with_language(Path::new(&dir), language.as_deref())?;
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
    let _file = SETTINGS_FILE.lock().unwrap_or_else(|e| e.into_inner());
    let base = if dir.join(lc::settings::SETTINGS_FILE).is_file() { lc::Settings::load(dir).ok() } else { None };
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
    clean_saved_keys_with(Path::new(&dir), &speech::keychain::legacy_prefix(), speech::keychain::delete_legacy_keys)
}

fn clean_saved_keys_with(dir: &Path, prefix: &str, delete: impl FnOnce(&str) -> Result<usize, String>) -> u32 {
    {
        let _file = SETTINGS_FILE.lock().unwrap_or_else(|e| e.into_inner());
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
        let _file = SETTINGS_FILE.lock().unwrap_or_else(|e| e.into_inner());
        match lc::Settings::load(dir) {
            Ok(mut settings) => {
                settings.credentials_cleaned = true;
                match settings.save(dir) {
                    Ok(()) => {
                        if let Some(last) = LAST_CORE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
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

/// The other lens file of an Insta360 pair (`_00_` <-> `_10_`), whether or not it exists; `None` for any other file.
#[uniffi::export]
pub fn insta360_twin_of(path: String) -> Option<String> {
    lc::insta360::twin_of(Path::new(&path)).map(|p| p.to_string_lossy().into_owned())
}

/// Two-letter language code of the operating system.
#[uniffi::export]
pub fn os_language() -> String {
    lc::os_language()
}

/// Extensions treated as video, lowercase without the dot.
#[uniffi::export]
pub fn video_extensions() -> Vec<String> {
    lc::formats::VIDEO_EXTENSIONS.iter().map(|e| e.to_string()).collect()
}

/// Extensions treated as audio, lowercase without the dot.
#[uniffi::export]
pub fn audio_extensions() -> Vec<String> {
    lc::formats::AUDIO_EXTENSIONS.iter().map(|e| e.to_string()).collect()
}

/// Kind of media a path is by its extension, `None` when it is not a media file.
#[uniffi::export]
pub fn media_kind_of_path(path: String) -> Option<MediaKind> {
    lc::formats::kind_of_path(Path::new(&path)).map(Into::into)
}

/// Whether the path has a video or audio extension.
#[uniffi::export]
pub fn is_media_file(path: String) -> bool {
    lc::formats::is_media_file(Path::new(&path))
}

/// Seconds before the end from which a file counts as watched to the end.
#[uniffi::export]
pub fn resume_end_margin() -> f64 {
    lc::ResumeRules::default().end_margin
}

/// Whether two paths name the same file the way the recent list compares them.
#[uniffi::export]
pub fn same_recent_file(a: String, b: String) -> bool {
    lc::recent::same_recent_file(Path::new(&a), Path::new(&b))
}

#[cfg(test)]
mod tests;
