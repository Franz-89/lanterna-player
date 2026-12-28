use std::path::Path;

use super::Dirs;

#[test]
fn a_profile_holds_everything() {
    let profile = std::env::temp_dir().join("profile");
    let dirs = Dirs::of(Some(&profile));
    assert_eq!(dirs.config, profile);
    assert_eq!(dirs.data, profile);
    assert_eq!(dirs.cache, profile);
    assert_eq!(dirs.models, profile.join("models"));
    assert_eq!(dirs.subtitles, profile.join("subtitles"));
}

#[test]
fn a_relative_profile_is_made_whole() {
    let dirs = Dirs::of(Some(Path::new("here")));
    assert!(dirs.config.is_absolute() && dirs.config.ends_with("here"));
}

#[test]
fn without_a_profile_they_are_those_of_the_app() {
    let dirs = Dirs::of(None);
    let app = lanterna_core::default_dirs();
    let speech = lanterna_core::speech::run::Dirs::resolve();
    assert_eq!(dirs.config, app.config_dir);
    assert_eq!(dirs.data, app.data_dir);
    assert_eq!(dirs.models, speech.models);
    assert_eq!(dirs.subtitles, speech.subtitles);
    // The folder each app keeps its conversion cache in.
    #[cfg(target_os = "macos")]
    assert!(dirs.cache.ends_with("Library/Caches/Lanterna"));
    #[cfg(windows)]
    assert!(dirs.cache.ends_with(r"AppData\Local\Lanterna"));
    #[cfg(target_os = "linux")]
    {
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(&std::env::var_os("HOME").unwrap()).join(".cache"));
        assert_eq!(dirs.cache, cache.join("Lanterna"));
    }
}
