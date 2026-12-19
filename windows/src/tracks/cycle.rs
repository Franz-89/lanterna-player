//! Audio and subtitle tracks: loading and cycling.

use crate::controls::osd::Osd;
use crate::app::App;
use std::path::PathBuf;
use lanterna_core::TrackKind;
use crate::strings::Key;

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
        let next = match current {
            None => Some(0),
            Some(i) if i + 1 < subs.len() => Some(i + 1),
            Some(_) => None,
        };
        let track = next.map(|i| subs[i].clone());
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
        let track = audio[current.map_or(0, |i| (i + 1) % audio.len())].clone();
        let id = track.id;
        self.st.audio_track = Some(id);
        self.engine.run("audio track", move |p| p.select_audio(id));
        self.cast_tracks_changed();
        self.osd(Osd::AudioTrack(Some(track)));
    }
}
