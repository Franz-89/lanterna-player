//! Audio and subtitle tracks: loading, toggling and cycling.

use crate::app::App;
use crate::controls::osd::Osd;
use crate::strings::Key;
use lanterna_core::media::tracks::next_track_id;
use lanterna_core::{Track, TrackKind};
use std::path::PathBuf;

/// Chooses the `(primary, secondary)` subtitle track ids when toggling CC: off hides both when
/// either is active; on restores the previously used primary (or first available) track and, if a
/// secondary track was active before CC turned off, restores it when valid and distinct.
pub(crate) fn pick_toggle_subtitles(
    ids: &[i64],
    current_primary: Option<i64>,
    current_secondary: Option<i64>,
    last_primary: Option<i64>,
    last_secondary: Option<i64>,
) -> (Option<i64>, Option<i64>) {
    if current_primary.is_some() || current_secondary.is_some() || ids.is_empty() {
        return (None, None);
    }
    let remembered_primary = last_primary.filter(|id| ids.contains(id));
    let secondary = last_secondary.filter(|id| ids.contains(id) && Some(*id) != remembered_primary);
    let primary = remembered_primary.or_else(|| {
        ids.iter()
            .copied()
            .find(|id| Some(*id) != secondary)
            .or_else(|| ids.first().copied())
    });
    let secondary = secondary.filter(|id| Some(*id) != primary);
    (primary, secondary)
}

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

    pub(crate) fn run_track_choice(
        &self,
        what: &'static str,
        apply: impl FnOnce(&lanterna_core::Player) -> lanterna_core::Result<()> + Send + 'static,
    ) {
        let Some(info) = self.info.as_ref() else {
            return;
        };
        let (load, path, events) = (info.loaded_at, info.path.clone(), self.events.clone());
        self.engine.run(what, move |p| {
            if events.matches_load(p, load, &path) {
                apply(p)
            } else {
                Ok(())
            }
        });
    }

    fn apply_primary_subtitle(&mut self, track: Option<Track>) {
        let target = track.as_ref().map(|t| t.id);
        if let Some(id) = self.st.subtitle_track {
            self.last_subtitle_track = Some(id);
        }
        if let Some(id) = target {
            self.last_subtitle_track = Some(id);
        }
        self.cancel_subtitle_sync(false);
        self.speech_tell(crate::speech::Input::UserChoseSubtitle);
        self.st.subtitle_track = target;
        self.speech_state();
        self.run_track_choice("subtitle track", move |p| p.select_subtitle(target));
        self.sync_bar();
        self.cast_tracks_changed();
        match track {
            Some(track) => self.osd(Osd::SubtitleTrack(Some(track))),
            None => self.osd(Key::SubtitlesOff),
        }
    }

    pub(crate) fn set_subtitle_track(&mut self, track: Option<Track>) {
        self.last_secondary_subtitle_track = None;
        self.apply_primary_subtitle(track);
    }

    pub(crate) fn toggle_subtitles(&mut self) {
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
        let ids: Vec<i64> = subs.iter().map(|t| t.id).collect();
        let (primary_id, secondary_id) = pick_toggle_subtitles(
            &ids,
            self.st.subtitle_track,
            self.st.secondary_subtitle_track,
            self.last_subtitle_track,
            self.last_secondary_subtitle_track,
        );
        if primary_id.is_none() && secondary_id.is_none() {
            self.last_secondary_subtitle_track = self.st.secondary_subtitle_track;
            if self.st.secondary_subtitle_track.is_some() {
                self.st.secondary_subtitle_track = None;
                self.select_secondary(None);
            }
            self.apply_primary_subtitle(None);
        } else {
            let track = primary_id
                .and_then(|id| subs.iter().find(|t| t.id == id))
                .map(|t| (*t).clone());
            self.last_secondary_subtitle_track = None;
            self.apply_primary_subtitle(track);
            if let Some(sec) = secondary_id {
                self.st.secondary_subtitle_track = Some(sec);
                self.select_secondary(Some(sec));
                self.sync_bar();
            }
        }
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
        self.set_subtitle_track(track);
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
        self.speech_state();
        self.engine.run("audio track", move |p| p.select_audio(id));
        self.cast_tracks_changed();
        self.osd(Osd::AudioTrack(Some(track)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_subtitles_remembers_last_used_and_falls_back_to_first() {
        assert_eq!(
            pick_toggle_subtitles(&[], None, None, None, None),
            (None, None)
        );
        assert_eq!(
            pick_toggle_subtitles(&[10, 20], None, None, None, None),
            (Some(10), None)
        );
        assert_eq!(
            pick_toggle_subtitles(&[10, 20], Some(20), None, Some(10), None),
            (None, None)
        );
        assert_eq!(
            pick_toggle_subtitles(&[10, 20], None, None, Some(20), None),
            (Some(20), None)
        );
        // Vanished track falls back to the first available track.
        assert_eq!(
            pick_toggle_subtitles(&[10, 20], None, None, Some(99), None),
            (Some(10), None)
        );
    }

    #[test]
    fn toggle_subtitles_hides_and_restores_primary_and_secondary() {
        // Active secondary (with or without primary) turns both off.
        assert_eq!(
            pick_toggle_subtitles(&[10, 20, 30], Some(10), Some(20), None, None),
            (None, None)
        );
        assert_eq!(
            pick_toggle_subtitles(&[10, 20, 30], None, Some(20), Some(10), None),
            (None, None)
        );
        // Turning CC back on restores both when still valid and distinct.
        assert_eq!(
            pick_toggle_subtitles(&[10, 20, 30], None, None, Some(10), Some(20)),
            (Some(10), Some(20))
        );
        // Vanished secondary is omitted while primary restores.
        assert_eq!(
            pick_toggle_subtitles(&[10, 30], None, None, Some(10), Some(20)),
            (Some(10), None)
        );
        // Vanished primary keeps a valid secondary (even when it is first in the list) and picks
        // the primary fallback among the other tracks.
        assert_eq!(
            pick_toggle_subtitles(&[20, 30], None, None, Some(10), Some(20)),
            (Some(30), Some(20))
        );
        // Vanished primary falling back onto the only remaining track avoids selecting it twice.
        assert_eq!(
            pick_toggle_subtitles(&[20], None, None, Some(10), Some(20)),
            (Some(20), None)
        );
    }
}
