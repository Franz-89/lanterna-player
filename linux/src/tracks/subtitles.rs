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

    /// Subtitles off when on (both the primary and the second one, which are remembered); otherwise
    /// the last ones used, or the first track.
    pub(crate) fn toggle_subtitles(self: &Rc<Self>) {
        let tracks = self.tracks_of(TrackKind::Subtitle);
        if tracks.is_empty() {
            self.osd(|| i18n::no_subtitles().to_owned(), theme::OSD_HOLD);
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

/// Chooses the `(primary, secondary)` subtitle track ids when toggling the subtitles: off clears
/// both when either is active; on restores the previously used primary (or the first track) and,
/// if a second track was active before, restores it when it is still valid and distinct.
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
        // A track that vanished falls back to the first available one.
        assert_eq!(
            pick_toggle_subtitles(&[10, 20], None, None, Some(99), None),
            (Some(10), None)
        );
    }

    #[test]
    fn toggle_subtitles_hides_and_restores_primary_and_secondary() {
        assert_eq!(
            pick_toggle_subtitles(&[10, 20, 30], Some(10), Some(20), None, None),
            (None, None)
        );
        assert_eq!(
            pick_toggle_subtitles(&[10, 20, 30], None, Some(20), Some(10), None),
            (None, None)
        );
        assert_eq!(
            pick_toggle_subtitles(&[10, 20, 30], None, None, Some(10), Some(20)),
            (Some(10), Some(20))
        );
        assert_eq!(
            pick_toggle_subtitles(&[10, 30], None, None, Some(10), Some(20)),
            (Some(10), None)
        );
        // The primary vanished: a valid second track stays and the primary is another one.
        assert_eq!(
            pick_toggle_subtitles(&[20, 30], None, None, Some(10), Some(20)),
            (Some(30), Some(20))
        );
        // Falling back onto the only remaining track does not select it twice.
        assert_eq!(
            pick_toggle_subtitles(&[20], None, None, Some(10), Some(20)),
            (Some(20), None)
        );
    }
}
