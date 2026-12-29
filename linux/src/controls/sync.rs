//! From the player's state to what the layer shows.

use crate::app::state::Inner;
use crate::controls::model::AbLoop;
use crate::controls::model::BarView;
use crate::theme;
use adw::prelude::*;
use lanterna_core::controls::BarFacts;
use lanterna_core::{PlaybackState, TrackKind};
use std::rc::Rc;

impl Inner {
    // ------------------------------------------------------------------ model -> layer

    /// What the controls of the bar and their tooltips depend on.
    pub(crate) fn bar_facts(&self) -> BarFacts {
        let st = self.controller.state();
        // While casting the bar shows the TV: its position, state and volume.
        let tv = self.cast_bar_overrides();
        let (cast_available, casting) = self.cast_bar_flags();
        let has_subtitles = !self.tracks_of(TrackKind::Subtitle).is_empty();
        let can_generate_subtitles = self.can_generate_subtitles();
        let gear_open = self.gear_showing();
        let image_info_open = self.image_info_showing();
        let image_zoomed = self.image_view_state().is_some_and(|v| !v.fit);
        let can_motion = self.motion_offered();
        let model = self
            .controller
            .player()
            .and_then(|player| player.model_state());
        let profile = self.profile();
        let edit_open = self.editing();
        let s = self.s.borrow();
        BarFacts {
            has_media: s.wanted,
            loading: s.loading > 0,
            profile,
            is_360: s.projection.is_360() && profile.view360,
            has_duration: tv.as_ref().and_then(|t| t.duration).unwrap_or(st.duration) > 0.0,
            paused: tv.as_ref().map_or(st.paused, |t| t.paused),
            ended: st.eof_reached && !casting,
            muted: tv.as_ref().map_or(st.muted, |t| t.muted),
            has_previous: self.can_step_file(false),
            has_next: self.can_step_file(true),
            has_subtitles,
            subtitles_on: st.subtitle_track.is_some(),
            can_generate_subtitles,
            image_zoomed,
            can_slideshow: s.folder.is_some_and(|(_, count)| count > 1),
            slideshow: st.slideshow,
            can_motion,
            motion: st.motion,
            image_info_open,
            edit_open,
            model,
            gear_open,
            cast_available,
            casting,
            transcript_open: crate::audio_mode::audio_panel_open(),
            fullscreen: self.window.is_fullscreen(),
            show_remaining: s.show_remaining,
        }
    }

    fn bar_view(&self) -> BarView {
        let facts = self.bar_facts();
        let casting = facts.casting;
        let st = self.controller.state();
        let position = self.shown_position(&st);
        let tv = self.cast_bar_overrides();
        let s = self.s.borrow();
        BarView {
            facts,
            position,
            duration: tv.as_ref().and_then(|t| t.duration).unwrap_or(st.duration),
            buffered: if casting { 0.0 } else { st.buffered },
            volume: tv.as_ref().map_or(st.volume, |t| t.volume),
            passthrough: lanterna_core::volume_locked(st.audio_passthrough, casting),
            chapters: s.chapters.clone(),
            // The marks are the local file's: the bar shows the TV while casting.
            ab_loop: if casting { AbLoop::Off } else { s.ab_loop },
        }
    }

    /// The position the bar shows: the pointer while scrubbing, then the target until the player
    /// has caught up (or 1.2 s have passed).
    fn shown_position(&self, st: &PlaybackState) -> f64 {
        let tv = self.cast_bar_overrides().map(|t| t.position);
        let mut s = self.s.borrow_mut();
        if let Some(t) = s.scrub {
            return t;
        }
        if let Some(position) = tv {
            return position;
        }
        if let Some((t, at)) = s.seek_shown {
            if at.elapsed() < theme::SEEK_SETTLE && (st.position - t).abs() > 0.75 {
                return t;
            }
            s.seek_shown = None;
        }
        st.position
    }

    pub(crate) fn sync_bar(self: &Rc<Self>) {
        let view = self.bar_view();
        let status = self.cast_status_text();
        let changed = self.layer.with(|m| {
            let status_changed = m.status != status;
            if status_changed {
                m.status = status;
            }
            m.bar.apply_view(&view) || status_changed
        });
        // A focused control that is now hidden or disabled (last file reached, Picture-in-Picture,
        // cast) must not keep the keyboard focus, or Space and Enter would act on it unseen.
        let lost = self
            .s
            .borrow()
            .focus
            .is_some_and(|id| !self.layer.read(|m| m.bar.can_focus(id)));
        if lost && let Some(id) = self.s.borrow_mut().focus.take() {
            self.layer.with(|m| {
                if let Some(w) = m.bar.widget_mut(id) {
                    w.focused = false;
                }
            });
            // A focused volume slider was held open: let it close, or it keeps the bar on screen.
            self.sync_volume_expand();
        }
        if changed {
            self.redraw();
        }
        // The open gear panel follows the speed, the tracks, the chapter and the cast.
        self.refresh_gear_if_changed();
        // A button tooltip that is showing says what the button does now (Space, F, M changed it).
        if self.s.borrow().bar_tooltip_for.is_some() && self.s.borrow().tooltip_visible {
            self.update_tooltip();
        }
    }

    /// Redraws the layer, only when something of it is on screen.
    pub(crate) fn redraw(&self) {
        let shown = self.layer.read(|m| {
            (m.wanted && m.controls_t > 0.0)
                || m.osd_alpha > 0.0
                || m.glyph_progress < 1.0
                || m.panel_t > 0.0
                || !m.status.is_empty()
                || m.working.is_some()
        });
        let empty = self.layer.read(|m| m.empty);
        if shown && (empty || self.s.borrow().ready || !self.profile().picture) {
            self.layer.queue_draw();
        }
    }

    /// Header opacity and input follow the controls; without a file the header stays as it is.
    pub(crate) fn apply_controls(&self) {
        let (wanted, t) = self.layer.read(|m| (m.wanted, m.controls_t));
        let visible = self.s.borrow().controls_visible;
        self.header
            .set_opacity(if wanted { f64::from(t) } else { 1.0 });
        self.header.set_can_target(!wanted || visible);
        let header_visible = !self.window.is_fullscreen() && !crate::pip::is_pip();
        self.layer.with(|m| m.header_visible = header_visible);
        self.sync_panel_geometry();
    }
}
