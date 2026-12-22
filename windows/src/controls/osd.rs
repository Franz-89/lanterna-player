//! Transient playback messages retain their data so they can be rendered in any UI language.

use lanterna_core::{Repeat, Track};
use lanterna_kit::notice::Severity;

use crate::menus::menu::Aspect;
use crate::platform::util::fmt_time;
use crate::strings::{self, Key};

use crate::panels::settings::preferences::AbLoop;
use crate::speech::Part;

pub(crate) enum Osd {
    Text(Key),
    UpdatedTo(String),
    Resume(f64),
    Volume(f64),
    SeekOffset(f64),
    Speed(f64),
    FieldOfView(u32),
    Chapter(usize, String),
    Aspect(Aspect),
    AudioTrack(Option<Track>),
    SubtitleTrack(Option<Track>),
    Delay {
        audio: bool,
        ms: i64,
    },
    Repeat(Repeat),
    AbLoop(AbLoop),
    Rotation(u32),
    /// Image zoom percentage, or `None` for Fit.
    ImageZoom(Option<u32>),
    /// Downloading a speech component; the percent of the whole download.
    SpeechDownload(Part, u8),
    /// Downloading the translation model; the percent of the whole download.
    TranslateDownload(u8),
    /// A message already in words (a failure with its reason).
    Message(String),
    /// An unsupported camera RAW file was opened (maker name, e.g. RED, ARRI).
    UnsupportedRaw(String),
    /// Another message that is a problem rather than a change.
    Flagged(Severity, Box<Osd>),
}

impl Osd {
    /// Something works, but degraded or only in part.
    pub(crate) fn warning(message: impl Into<Osd>) -> Osd {
        Osd::Flagged(Severity::Warning, Box::new(message.into()))
    }

    /// An action failed.
    pub(crate) fn error(message: impl Into<Osd>) -> Osd {
        Osd::Flagged(Severity::Error, Box::new(message.into()))
    }

    pub(crate) fn severity(&self) -> Severity {
        match self {
            Self::Flagged(severity, _) => *severity,
            _ => Severity::Info,
        }
    }

    pub(crate) fn text(&self) -> String {
        let track_label = |track: &Option<Track>| {
            track.as_ref().map_or_else(String::new, |t| {
                strings::track_label(t.title.as_deref(), t.lang.as_deref(), t.id)
            })
        };
        match self {
            Self::Text(key) => strings::text(*key).into(),
            Self::UpdatedTo(version) => strings::updated_to(version),
            Self::Resume(position) => strings::resume(*position),
            Self::Volume(volume) => strings::volume(*volume),
            Self::SeekOffset(seconds) => strings::seek_offset(*seconds),
            Self::Speed(speed) => strings::speed(*speed),
            Self::FieldOfView(degrees) => strings::field_of_view(*degrees),
            Self::Chapter(index, title) => {
                let trimmed = title.trim();
                let effective = if lanterna_core::media::chapters::is_generic_title(trimmed) {
                    ""
                } else {
                    trimmed
                };
                strings::chapter(*index, effective)
            }
            Self::Aspect(aspect) => strings::aspect_ratio(aspect.label()),
            Self::AudioTrack(track) => strings::audio_track(&track_label(track)),
            Self::SubtitleTrack(track) => strings::subtitle_track(&track_label(track)),
            Self::Delay { audio, ms } => {
                let key = if *audio {
                    Key::OsdAudioDelay
                } else {
                    Key::OsdSubtitleDelay
                };
                strings::text_with(key, &[("value", &strings::delay_ms(*ms))])
            }
            Self::Repeat(mode) => strings::text_with(
                Key::OsdRepeat,
                &[("value", crate::menus::menu::repeat_label(*mode))],
            ),
            Self::AbLoop(AbLoop::Off) => strings::text(Key::AbCleared).into(),
            Self::AbLoop(AbLoop::Point(a)) => {
                strings::text_with(Key::AbPoint, &[("a", &fmt_time(*a))])
            }
            Self::AbLoop(AbLoop::Range(a, b)) => {
                strings::text_with(Key::AbRange, &[("a", &fmt_time(*a)), ("b", &fmt_time(*b))])
            }
            Self::Rotation(degrees) => {
                strings::text_with(Key::OsdRotation, &[("degrees", &degrees.to_string())])
            }
            Self::ImageZoom(Some(percent)) => strings::zoom_percent(*percent),
            Self::ImageZoom(None) => strings::text(Key::ZoomFit).into(),
            Self::TranslateDownload(percent) => strings::text_with(
                Key::OsdTranslateDownloading,
                &[("percent", &percent.to_string())],
            ),
            Self::Message(text) => text.clone(),
            Self::UnsupportedRaw(maker) => {
                strings::text_with(Key::ErrorUnsupportedRaw, &[("maker", maker)])
            }
            Self::Flagged(_, inner) => inner.text(),
            Self::SpeechDownload(part, percent) => {
                let key = if *part == Part::Engine {
                    Key::OsdSpeechDownloadingEngine
                } else {
                    Key::OsdSpeechDownloadingModel
                };
                strings::text_with(key, &[("percent", &percent.to_string())])
            }
        }
    }
}

impl From<Key> for Osd {
    fn from(key: Key) -> Self {
        Self::Text(key)
    }
}

#[cfg(test)]
mod tests;
