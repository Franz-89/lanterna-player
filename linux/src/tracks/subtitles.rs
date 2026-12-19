//! Turning the subtitles on and off, and the message about the chosen track.

use crate::app::state::Inner;
use crate::{i18n, theme};
use lanterna_core::TrackKind;
use std::rc::Rc;

/// Renders a message about a track (`make` wraps the label) and keeps what it needs to render it
/// again in another language.
pub(crate) fn track_osd(
    make: fn(&str) -> String,
    track: &lanterna_core::Track,
) -> impl Fn() -> String + 'static {
    let (title, lang, id) = (track.title.clone(), track.lang.clone(), track.id);
    move || make(&i18n::track_label(title.as_deref(), lang.as_deref(), id))
}

impl Inner {
    /// The tracks of one kind in the loaded file.
    pub(crate) fn tracks_of(&self, kind: TrackKind) -> Vec<lanterna_core::Track> {
        let mut tracks = self.controller.tracks();
        tracks.retain(|t| t.kind == kind);
        tracks
    }

    /// Subtitles off when on; otherwise the last track used, or the first one.
    pub(crate) fn toggle_subtitles(self: &Rc<Self>) {
        let tracks = self.tracks_of(TrackKind::Subtitle);
        if tracks.is_empty() {
            self.osd(|| i18n::no_subtitles().to_owned(), theme::OSD_HOLD);
            return;
        }
        self.auto_user_chose_subtitle();
        if let Some(current) = self.controller.state().subtitle_track {
            self.s.borrow_mut().last_subtitle = Some(current);
            self.controller.select_subtitle(None);
            self.cast_tracks_changed();
            self.osd(|| i18n::subtitles_off().to_owned(), theme::OSD_HOLD);
            return;
        }
        let last = self.s.borrow().last_subtitle;
        let track = last
            .and_then(|id| tracks.iter().find(|t| t.id == id))
            .unwrap_or(&tracks[0]);
        self.controller.select_subtitle(Some(track.id));
        self.cast_tracks_changed();
        self.osd(track_osd(i18n::subtitle_track, track), theme::OSD_HOLD);
    }
}
