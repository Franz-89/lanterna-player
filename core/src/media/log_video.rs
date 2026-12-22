//! Log video: footage that cameras record flat and grey, converted to Rec.709 for viewing.
//!
//! The built-in conversions are computed here from the curves and gamuts the makers publish
//! (`curves`, `gamut`, `rec709`) and reach mpv as a small GLSL hook (`shader`). A user's `.cube` file
//! is validated and parsed here (`cube`) and reaches mpv the same way, as a texture inside a hook.
//! Applying the choice to a playing file is `engine/player/log_colors.rs`.

use std::path::{Path, PathBuf};

pub mod cache;
pub mod cube;
pub mod curves;
pub mod gamut;
pub mod rec709;
pub mod shader;

pub use curves::LogProfile;

/// Which conversion the picture of a file goes through.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LogColors {
    /// The picture is shown as recorded.
    #[default]
    Off,
    /// One of the conversions built into the player.
    Profile(LogProfile),
    /// A `.cube` file of the user.
    Lut(PathBuf),
}

impl LogColors {
    /// Stable text for the settings files and for menus: `off`, a profile id, or `lut:<path>`.
    pub fn id(&self) -> String {
        match self {
            LogColors::Off => "off".into(),
            LogColors::Profile(p) => p.id().into(),
            LogColors::Lut(path) => format!("lut:{}", path.to_string_lossy()),
        }
    }

    /// Reads [`LogColors::id`] back. Anything unknown is `None`, so a file written by a later version
    /// does not break an older one.
    pub fn from_id(id: &str) -> Option<LogColors> {
        if id == "off" {
            return Some(LogColors::Off);
        }
        if let Some(path) = id.strip_prefix("lut:") {
            return (!path.is_empty()).then(|| LogColors::Lut(PathBuf::from(path)));
        }
        LogProfile::from_id(id).map(LogColors::Profile)
    }

    /// The `.cube` file of a user conversion.
    pub fn lut_path(&self) -> Option<&Path> {
        match self {
            LogColors::Lut(path) => Some(path),
            _ => None,
        }
    }

    pub fn is_off(&self) -> bool {
        matches!(self, LogColors::Off)
    }
}

/// The reason a failed log colour request is shown with: the text of the problem with the table, empty for
/// a file that is not there (the apps then use their own translated words).
pub fn reason_of(error: &crate::error::CoreError) -> String {
    match error {
        crate::error::CoreError::InvalidArgument(reason) => reason.clone(),
        other => other.to_string(),
    }
}

/// The Rec.709 signal a built-in conversion gives for a recorded signal (code value divided by 1023, each
/// channel). This is what the GLSL hook computes, in double precision.
pub fn convert(profile: LogProfile, signal: [f64; 3]) -> [f64; 3] {
    let linear = signal.map(|s| profile.decode(s));
    let linear = gamut::apply(&profile.gamut().to_rec709(), linear);
    rec709::display_signal(linear)
}

#[cfg(test)]
mod tests;
