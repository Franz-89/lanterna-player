//! Install and uninstall options, language choice and the rollback error.

use lanterna_kit::strings::{Key, Lang, text_in};
use std::io;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallOptions {
    pub desktop_shortcut: bool,
    pub auto_update: bool,
    pub language: String,
    pub file_type_video: String,
    pub file_type_audio: String,
    pub file_type_video_360: String,
    pub file_type_image: String,
    pub file_type_image_360: String,
    pub file_type_model: String,
    pub app_description: String,
    /// Replace a newer install with this older version. Off unless the user confirmed it
    /// (interactive) or passed `/ALLOW-DOWNGRADE` (silent).
    pub allow_downgrade: bool,
}

impl InstallOptions {
    /// Options whose registry texts are written in `texts`, the association language.
    pub fn localized(language: &str, texts: Lang) -> Self {
        Self {
            desktop_shortcut: false,
            auto_update: true,
            language: language.into(),
            file_type_video: text_in(texts, Key::FileTypeVideo).into(),
            file_type_audio: text_in(texts, Key::FileTypeAudio).into(),
            file_type_video_360: text_in(texts, Key::FileTypeVideo360).into(),
            file_type_image: text_in(texts, Key::FileTypeImage).into(),
            file_type_image_360: text_in(texts, Key::FileTypeImage360).into(),
            file_type_model: text_in(texts, Key::FileTypeModel).into(),
            app_description: text_in(texts, Key::AppDescription).into(),
            allow_downgrade: false,
        }
    }
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self::localized("en", Lang::En)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SilentOptions {
    pub install: InstallOptions,
    /// Language for the eventual localized association text. Keep the saved installer choice separately.
    pub association_language: String,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UninstallOptions {
    pub remove_user_data: bool,
}

#[derive(Default)]
pub(crate) struct PreviousChoices {
    pub(crate) desktop: bool,
    pub(crate) auto_update: Option<bool>,
    pub(crate) registry_language: Option<String>,
    pub(crate) app_language: Option<String>,
}

#[derive(Debug)]
pub(crate) struct RolledBack(io::Error);

impl std::fmt::Display for RolledBack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for RolledBack {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// Exit code of a silent setup that refused to install an older version over a newer one.
pub const EXIT_DOWNGRADE_REFUSED: u8 = 3;

/// Setup stopped before changing anything: the install on disk is newer than this setup.
#[derive(Debug)]
pub struct DowngradeRefused {
    pub installed: String,
    pub offered: String,
}

impl std::fmt::Display for DowngradeRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Lanterna {} is already installed and this setup is the older {}. Nothing was changed. \
             Run it with /ALLOW-DOWNGRADE to install the older version anyway.",
            self.installed, self.offered
        )
    }
}

impl std::error::Error for DowngradeRefused {}

pub(crate) fn downgrade_refused(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<DowngradeRefused>())
}

/// `major.minor.patch` of a version text; anything after a `-` or `+` is ignored.
fn version_parts(text: &str) -> Option<[u64; 3]> {
    let core = text.trim().split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let mut out = [0u64; 3];
    for slot in &mut out {
        *slot = parts.next()?.trim().parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// True only when both versions are readable and `offered` is strictly older than `installed`.
pub fn is_downgrade(offered: &str, installed: &str) -> bool {
    matches!((version_parts(offered), version_parts(installed)), (Some(o), Some(i)) if o < i)
}

pub(crate) fn with_rollback(error: io::Error, restored: bool) -> io::Error {
    if restored {
        io::Error::new(error.kind(), RolledBack(error))
    } else {
        error
    }
}

pub(crate) fn rolled_back(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<RolledBack>())
}

/// The kit's matching, plus the language names Inno Setup accepts for `/LANG`.
pub(crate) fn match_language(tag: &str) -> Option<Lang> {
    let named = match tag.trim().to_ascii_lowercase().as_str() {
        "italian" => Some("it"),
        "english" => Some("en"),
        _ => None,
    };
    lanterna_kit::strings::match_language(named.unwrap_or(tag))
}

pub(crate) fn choose_silent(
    previous: PreviousChoices,
    requested: Option<&str>,
    windows: &[String],
) -> SilentOptions {
    let system = || {
        windows
            .iter()
            .find_map(|tag| match_language(tag))
            .unwrap_or(Lang::En)
    };
    let requested = requested.and_then(match_language);
    let installer = previous
        .registry_language
        .filter(|tag| !tag.trim().is_empty());
    let language = installer
        .clone()
        .unwrap_or_else(|| requested.unwrap_or_else(system).code().into());
    let association = previous
        .app_language
        .as_deref()
        .and_then(match_language)
        .or_else(|| installer.as_deref().and_then(match_language))
        .or(requested)
        .unwrap_or_else(system);
    SilentOptions {
        install: InstallOptions {
            desktop_shortcut: previous.desktop,
            auto_update: previous.auto_update.unwrap_or(true),
            ..InstallOptions::localized(&language, association)
        },
        association_language: association.code().into(),
    }
}
