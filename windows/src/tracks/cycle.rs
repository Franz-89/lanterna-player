//! Audio and subtitle tracks: loading, toggling and cycling.

use crate::app::App;
use crate::controls::osd::Osd;
use crate::draw::widgets::WidgetId;
use crate::panels::gear::gear_panel::GearPage;
use crate::strings::Key;
use lanterna_core::media::tracks::{next_track_id, pick_toggle_subtitles};
use lanterna_core::{Track, TrackKind};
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
            // The button works without a track only when subtitles can be generated.
            let offers = self
                .bar_facts(&self.playback_view())
                .enabled(WidgetId::Subtitles);
            if offers && !self.win.is_pip() {
                self.toggle_gear(GearPage::Subtitles, self.focus == Some(WidgetId::Subtitles));
            } else {
                self.osd(Key::NoSubtitles);
            }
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
        self.engine.run("audio track", move |p| p.select_audio(id));
        self.cast_tracks_changed();
        self.osd(Osd::AudioTrack(Some(track)));
    }
}
