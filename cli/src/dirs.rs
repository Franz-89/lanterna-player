//! Where the app of this system keeps its settings, its models and its caches.

use std::path::{Path, PathBuf};

use lanterna_core::speech::run;

/// The folders a command reads and writes, those of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    /// Holds `settings.toml`, which is only read.
    pub config: PathBuf,
    /// The data of the app, where the speech servers write their logs.
    pub data: PathBuf,
    /// The speech and translation models.
    pub models: PathBuf,
    /// The cache of the generated subtitles.
    pub subtitles: PathBuf,
    /// The cache conversions work in.
    pub cache: PathBuf,
}

impl Dirs {
    /// The folders of the app, or all inside `profile` when one is given (`--profile-dir`).
    pub fn of(profile: Option<&Path>) -> Dirs {
        if let Some(profile) = profile {
            let profile = std::path::absolute(profile).unwrap_or_else(|_| profile.to_path_buf());
            return Dirs {
                config: profile.clone(),
                data: profile.clone(),
                models: profile.join("models"),
                subtitles: profile.join("subtitles"),
                cache: profile,
            };
        }
        let app = lanterna_core::default_dirs();
        let speech = run::Dirs::resolve();
        Dirs {
            config: app.config_dir,
            // `%LOCALAPPDATA%`, `~/Library/Caches` or `~/.cache`, as each app asks its system.
            cache: ::dirs::cache_dir()
                .map_or_else(|| app.data_dir.clone(), |dir| dir.join("Lanterna")),
            data: app.data_dir,
            models: speech.models,
            subtitles: speech.subtitles,
        }
    }

    /// The folders a speech run takes.
    pub fn speech(&self) -> run::Dirs {
        run::Dirs {
            models: self.models.clone(),
            subtitles: self.subtitles.clone(),
            data: self.data.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
