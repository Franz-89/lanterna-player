//! Turning the subtitles on and off, and the message about the chosen track.

use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::panels::gear::GearPage;
use crate::{i18n, theme};
use lanterna_core::TrackKind;
use lanterna_core::media::tracks::pick_toggle_subtitles;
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

    /// Subtitles off when on (both the primary and the second one, which are remembered); otherwise
    /// the last ones used, or the first track.
    pub(crate) fn toggle_subtitles(self: &Rc<Self>) {
        let tracks = self.tracks_of(TrackKind::Subtitle);
        if tracks.is_empty() {
            // The button works without a track only when subtitles can be generated.
            if self.bar_facts().enabled(WidgetId::Subtitles) && !crate::pip::is_pip() {
                self.toggle_gear(GearPage::Subtitles);
            } else {
                self.osd(|| i18n::no_subtitles().to_owned(), theme::OSD_HOLD);
            }
            return;
        }
        self.cancel_subtitle_sync(false);
        self.speech_tell(crate::speech::Input::UserChoseSubtitle);
        let ids: Vec<i64> = tracks.iter().map(|t| t.id).collect();
        let st = self.controller.state();
        let (last, last_secondary) = {
            let s = self.s.borrow();
            (s.last_subtitle, s.last_secondary_subtitle)
        };
        let (primary, secondary) = pick_toggle_subtitles(
            &ids,
            st.subtitle_track,
            st.secondary_subtitle_track,
            last,
            last_secondary,
        );
        if primary.is_none() && secondary.is_none() {
            {
                let mut s = self.s.borrow_mut();
                if let Some(current) = st.subtitle_track {
                    s.last_subtitle = Some(current);
                }
                s.last_secondary_subtitle = st.secondary_subtitle_track;
            }
            if st.secondary_subtitle_track.is_some() {
                self.controller.select_secondary(None);
            }
            self.controller.select_subtitle(None);
            self.cast_tracks_changed();
            self.osd(|| i18n::subtitles_off().to_owned(), theme::OSD_HOLD);
            return;
        }
        let track = primary
            .and_then(|id| tracks.iter().find(|t| t.id == id))
            .unwrap_or(&tracks[0]);
        {
            let mut s = self.s.borrow_mut();
            s.last_subtitle = Some(track.id);
            s.last_secondary_subtitle = None;
        }
        self.controller.select_subtitle(Some(track.id));
        if let Some(second) = secondary {
            self.controller.select_secondary(Some(second));
        }
        self.cast_tracks_changed();
        self.osd(track_osd(i18n::subtitle_track, track), theme::OSD_HOLD);
    }
}
