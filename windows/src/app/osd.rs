//! Transient playback messages retain their data so they can be rendered in any UI language.

use lanterna_core::Track;

use crate::menu::Aspect;
use crate::strings::{self, Key};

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
}
