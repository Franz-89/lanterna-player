use lanterna_core as lc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SeekPrecision {
    Default,
    Keyframes,
    Exact,
}

impl From<SeekPrecision> for lc::SeekPrecision {
    fn from(p: SeekPrecision) -> Self {
        match p {
            SeekPrecision::Default => lc::SeekPrecision::Default,
            SeekPrecision::Keyframes => lc::SeekPrecision::Keyframes,
            SeekPrecision::Exact => lc::SeekPrecision::Exact,
        }
    }
}

/// The playlist the player is going through, in playback order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlaylistInfo {
    pub items: Vec<String>,
    /// Position of the current file in `items` (from 0).
    pub index: u64,
}

/// An audio output device as mpv lists it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AudioDevice {
    /// The mpv name (`coreaudio/...`), what the setting stores.
    pub name: String,
    pub description: String,
}

/// One extra mpv option (`key=value`), applied after the defaults.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MpvOption {
    pub key: String,
    pub value: String,
}
