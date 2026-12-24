//! Cycling the subtitle and audio tracks with the keyboard.

use super::*;

impl Inner {
    /// Off, then each subtitle track in turn, then off again.
    pub(super) fn cycle_subtitles(self: &Rc<Self>) {
        let subs = self.tracks_of(TrackKind::Subtitle);
        if subs.is_empty() {
            self.osd(|| i18n::no_subtitles().to_owned(), theme::OSD_HOLD);
            return;
        }
        let current = self.controller.state().subtitle_track;
        self.cancel_subtitle_sync(false);
        self.s.borrow_mut().last_secondary_subtitle = None;
        self.speech_tell(crate::speech::Input::UserChoseSubtitle);
        let ids: Vec<i64> = subs.iter().map(|t| t.id).collect();
        let next =
            next_track_id(&ids, current, true).and_then(|id| subs.iter().find(|t| t.id == id));
        let render: Box<dyn Fn() -> String> = match next {
            Some(t) => {
                self.controller.select_subtitle(Some(t.id));
                self.s.borrow_mut().last_subtitle = Some(t.id);
                Box::new(crate::tracks::subtitles::track_osd(i18n::subtitle_track, t))
            }
            None => {
                if current.is_some() {
                    self.s.borrow_mut().last_subtitle = current;
                }
                self.controller.select_subtitle(None);
                Box::new(|| i18n::subtitles_off().to_owned())
            }
        };
        self.cast_tracks_changed();
        self.osd(render, theme::OSD_HOLD);
        self.sync_bar();
    }

    pub(super) fn cycle_audio(self: &Rc<Self>) {
        let audio = self.tracks_of(TrackKind::Audio);
        if audio.is_empty() {
            self.osd(|| i18n::no_audio_tracks().to_owned(), theme::OSD_HOLD);
            return;
        }
        let ids: Vec<i64> = audio.iter().map(|t| t.id).collect();
        let next = next_track_id(&ids, self.controller.state().audio_track, false);
        let t = next
            .and_then(|id| audio.iter().find(|t| t.id == id))
            .unwrap_or(&audio[0]);
        self.cancel_subtitle_sync(false);
        self.controller.select_audio(t.id);
        self.cast_tracks_changed();
        self.osd(
            crate::tracks::subtitles::track_osd(i18n::audio_track, t),
            theme::OSD_HOLD,
        );
    }
}
