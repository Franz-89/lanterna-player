//! Audio and subtitle tracks: loading and cycling.

use crate::controls::osd::Osd;
use crate::app::App;
use std::path::PathBuf;
use lanterna_core::TrackKind;
use crate::strings::Key;

/// What follows the last track of a cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CycleEnd {
    /// Back to the first track.
    Wrap,
    /// To no track at all (subtitles off).
    Off,
}

/// The track after `current` among `len` tracks (`None` current: nothing selected, so the first one); `None`
/// when the cycle ends on "off".
fn next_index(len: usize, current: Option<usize>, end: CycleEnd) -> Option<usize> {
    match current {
        None => Some(0),
        Some(i) if i + 1 < len => Some(i + 1),
        Some(_) => match end {
            CycleEnd::Wrap => Some(0),
            CycleEnd::Off => None,
        },
    }
}

impl App {
    pub(crate) fn load_subtitles(&mut self, path: PathBuf) {
        self.engine.run_notify(
            "load subtitles",
            Key::SubtitlesLoaded,
            Key::SubtitlesFailed,
            move |p| p.add_subtitle_file(&path),
        );
    }

    pub(crate) fn cycle_subtitles(&mut self) {
        let Some(info) = self.info.as_ref() else { return };
        let subs: Vec<_> = info.tracks.iter().filter(|t| t.kind == TrackKind::Subtitle).collect();
        if subs.is_empty() {
            self.osd(Key::NoSubtitles);
            return;
        }
        let current = self.st.subtitle_track.and_then(|id| subs.iter().position(|t| t.id == id));
        // off -> first -> ... -> last -> off
        let track = next_index(subs.len(), current, CycleEnd::Off).map(|i| subs[i].clone());
        let target = track.as_ref().map(|t| t.id);
        self.auto_user_chose_subtitle();
        self.st.subtitle_track = target;
        self.engine.run("subtitle track", move |p| p.select_subtitle(target));
        self.sync_bar();
        self.cast_tracks_changed();
        match track {
            Some(track) => self.osd(Osd::SubtitleTrack(Some(track))),
            None => self.osd(Key::SubtitlesOff),
        }
    }

    pub(crate) fn cycle_audio(&mut self) {
        let Some(info) = self.info.as_ref() else { return };
        let audio: Vec<_> = info.tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
        if audio.is_empty() {
            self.osd(Key::NoAudioTracks);
            return;
        }
        let current = self.st.audio_track.and_then(|id| audio.iter().position(|t| t.id == id));
        let track = audio[next_index(audio.len(), current, CycleEnd::Wrap).unwrap_or(0)].clone();
        let id = track.id;
        self.st.audio_track = Some(id);
        self.engine.run("audio track", move |p| p.select_audio(id));
        self.cast_tracks_changed();
        self.osd(Osd::AudioTrack(Some(track)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unselected_cycle_starts_at_the_first_track() {
        assert_eq!(next_index(3, None, CycleEnd::Off), Some(0));
        assert_eq!(next_index(3, None, CycleEnd::Wrap), Some(0));
    }

    #[test]
    fn the_cycle_walks_the_tracks_in_order() {
        assert_eq!(next_index(3, Some(0), CycleEnd::Off), Some(1));
        assert_eq!(next_index(3, Some(1), CycleEnd::Wrap), Some(2));
    }

    #[test]
    fn the_last_track_wraps_or_ends_on_off() {
        assert_eq!(next_index(3, Some(2), CycleEnd::Wrap), Some(0));
        assert_eq!(next_index(3, Some(2), CycleEnd::Off), None);
        assert_eq!(next_index(1, Some(0), CycleEnd::Wrap), Some(0));
        assert_eq!(next_index(1, Some(0), CycleEnd::Off), None);
    }
}
