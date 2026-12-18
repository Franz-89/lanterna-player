//! Transient playback messages retain their data so they can be rendered in any UI language.

use lanterna_core::{Repeat, Track};

use crate::menu::Aspect;
use crate::strings::{self, Key};
use crate::util::fmt_time;

use super::AbLoop;
use crate::speech::Part;

pub(super) enum Osd {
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
    Delay { audio: bool, ms: i64 },
    Repeat(Repeat),
    AbLoop(AbLoop),
    Rotation(u32),
    /// Downloading a speech component; the percent of the whole download.
    SpeechDownload(Part, u8),
    /// Downloading the translation model; the percent of the whole download.
    TranslateDownload(u8),
    /// A message already in words (a failure with its reason).
    Message(String),
}

impl Osd {
    pub(super) fn text(&self) -> String {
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
            Self::Chapter(index, title) => strings::chapter(*index, title),
            Self::Aspect(aspect) => strings::aspect_ratio(aspect.label()),
            Self::AudioTrack(track) => strings::audio_track(&track_label(track)),
            Self::SubtitleTrack(track) => strings::subtitle_track(&track_label(track)),
            Self::Delay { audio, ms } => {
                let key = if *audio { Key::OsdAudioDelay } else { Key::OsdSubtitleDelay };
                strings::text_with(key, &[("value", &strings::delay_ms(*ms))])
            }
            Self::Repeat(mode) => strings::text_with(Key::OsdRepeat, &[("value", crate::menu::repeat_label(*mode))]),
            Self::AbLoop(AbLoop::Off) => strings::text(Key::AbCleared).into(),
            Self::AbLoop(AbLoop::Point(a)) => strings::text_with(Key::AbPoint, &[("a", &fmt_time(*a))]),
            Self::AbLoop(AbLoop::Range(a, b)) => {
                strings::text_with(Key::AbRange, &[("a", &fmt_time(*a)), ("b", &fmt_time(*b))])
            }
            Self::Rotation(degrees) => strings::text_with(Key::OsdRotation, &[("degrees", &degrees.to_string())]),
            Self::TranslateDownload(percent) => strings::text_with(Key::OsdTranslateDownloading, &[("percent", &percent.to_string())]),
            Self::Message(text) => text.clone(),
            Self::SpeechDownload(part, percent) => {
                let key = if *part == Part::Engine { Key::OsdSpeechDownloadingEngine } else { Key::OsdSpeechDownloadingModel };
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
mod tests {
    use super::*;
    use crate::strings::Lang;

    #[test]
    fn existing_messages_render_in_the_current_language() {
        let notice = Osd::Text(Key::SubtitlesLoaded);
        let chapter = Osd::Chapter(0, "Intro".into());
        assert_eq!(chapter.text(), "Capitolo 1: Intro");
        strings::set_language(Lang::De);
        assert_eq!(notice.text(), strings::text_in(Lang::De, Key::SubtitlesLoaded));
        assert_eq!(chapter.text(), "Kapitel 1: Intro");
    }

    #[test]
    fn delay_notices_use_signed_milliseconds_and_localized_units() {
        strings::set_language(Lang::En);
        assert_eq!(Osd::Delay { audio: false, ms: 300 }.text(), "Subtitles +300 ms");
        assert_eq!(Osd::Delay { audio: true, ms: -50 }.text(), "Audio \u{2212}50 ms");
        assert_eq!(Osd::Delay { audio: true, ms: 0 }.text(), "Audio 0 ms");
        strings::set_language(Lang::Ru);
        assert_eq!(Osd::Delay { audio: true, ms: -50 }.text(), "Звук \u{2212}50 мс");
    }
}
