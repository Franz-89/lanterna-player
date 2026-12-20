//! Audio and subtitle tracks: loading and cycling.

use crate::app::App;
use crate::controls::osd::Osd;
use crate::strings::Key;
use lanterna_core::TrackKind;
use lanterna_core::media::tracks::next_track_id;
use std::path::PathBuf;

impl App {
    pub(crate) fn load_subtitles(&mut self, path: PathBuf) {
        self.cancel_subtitle_sync(false);
        self.engine.run_notify(
            "load subtitles",
            Key::SubtitlesLoaded,
            Key::SubtitlesFailed,
            move |p| p.add_subtitle_file(&path),
        );
    }

    pub(crate) fn cycle_subtitles(&mut self) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let subs: Vec<_> = info
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .collect();
        if subs.is_empty() {
            self.osd(Key::NoSubtitles);
            return;
        }
        // off -> first -> ... -> last -> off
        let ids: Vec<i64> = subs.iter().map(|t| t.id).collect();
        let next = next_track_id(&ids, self.st.subtitle_track, true);
        let track = next
            .and_then(|id| subs.iter().find(|t| t.id == id))
            .map(|t| (*t).clone());
        let target = track.as_ref().map(|t| t.id);
        self.cancel_subtitle_sync(false);
        self.auto_user_chose_subtitle();
        self.st.subtitle_track = target;
        self.engine
            .run("subtitle track", move |p| p.select_subtitle(target));
        self.sync_bar();
        self.cast_tracks_changed();
        match track {
            Some(track) => self.osd(Osd::SubtitleTrack(Some(track))),
            None => self.osd(Key::SubtitlesOff),
        }
    }

    pub(crate) fn cycle_audio(&mut self) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let audio: Vec<_> = info
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .collect();
        if audio.is_empty() {
            self.osd(Key::NoAudioTracks);
            return;
        }
        let ids: Vec<i64> = audio.iter().map(|t| t.id).collect();
        let next = next_track_id(&ids, self.st.audio_track, false);
        let track = next
            .and_then(|id| audio.iter().find(|t| t.id == id))
            .map_or_else(|| audio[0].clone(), |t| (*t).clone());
        let id = track.id;
        self.cancel_subtitle_sync(false);
        self.st.audio_track = Some(id);
        self.engine.run("audio track", move |p| p.select_audio(id));
        self.cast_tracks_changed();
        self.osd(Osd::AudioTrack(Some(track)));
    }
}
