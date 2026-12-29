//! Keeps the bottom bar in step with the player state.

use crate::app::App;
use crate::app::{TIMER_WORKING, WORKING_INTERVAL_MS};
use crate::controls::bottom_bar::BarView;
use crate::draw::Ui;
use crate::panels::settings::preferences::AbLoop;
use crate::strings::{self, Key};
use lanterna_core::TrackKind;
use lanterna_core::cast::machine::Phase;
use lanterna_core::controls::BarFacts;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, KillTimer, SetTimer};

/// What the bar shows of the playback: the local player, or the TV while casting. The bar and
/// the screen reader tree both read it, so they agree.
pub(crate) struct Playback {
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
}

impl App {
    pub(crate) fn playback_view(&self) -> Playback {
        // While casting the bar shows the TV: its position, state and volume.
        let tv = self.cast.mode.view();
        let local_pos = self
            .scrub
            .or_else(|| self.seek_shown.map(|(t, _)| t))
            .unwrap_or(self.st.position);
        let position = match tv {
            Some(a) => self.scrub.unwrap_or(a.position),
            None => local_pos,
        };
        Playback {
            position,
            duration: self.view_duration(),
            paused: tv.map_or(self.st.paused, |a| a.phase == Phase::Paused),
            volume: tv.map_or(self.st.volume, |a| a.volume),
            muted: tv.map_or(self.st.muted, |a| a.muted),
        }
    }

    pub(crate) fn current_chapter_index(&self, pos: f64) -> Option<usize> {
        let chapters = &self.info.as_ref()?.chapters;
        let starts: Vec<f64> = chapters.iter().map(|c| c.start).collect();
        lanterna_core::media::chapters::playing_at(&starts, pos)
    }

    /// What the controls of the bar, their names and their tooltips depend on.
    pub(crate) fn bar_facts(&self, playback: &Playback) -> BarFacts {
        let casting = self.cast_active();
        BarFacts {
            has_media: self.has_media,
            loading: self.loading,
            profile: self.profile_now(),
            is_360: self.is_360(),
            has_duration: playback.duration > 0.0,
            paused: playback.paused,
            ended: self.st.eof_reached && !casting,
            muted: playback.muted,
            has_previous: self.can_step_file(false),
            has_next: self.can_step_file(true),
            has_subtitles: self
                .info
                .as_ref()
                .is_some_and(|i| i.tracks.iter().any(|t| t.kind == TrackKind::Subtitle)),
            subtitles_on: self.st.subtitle_track.is_some()
                || self.st.secondary_subtitle_track.is_some(),
            can_generate_subtitles: self.speech.can_generate(),
            image_zoomed: self.image_view_state().is_some_and(|s| !s.fit),
            can_slideshow: self.folder.is_some_and(|(_, count)| count > 1),
            slideshow: self.st.slideshow,
            can_motion: self.motion_offered(),
            motion: self.st.motion,
            image_info_open: self.image_info_poll.is_some(),
            edit_open: self.editing(),
            model: self.model_state(),
            gear_open: self.gear_open,
            cast_available: self.cast_available(),
            casting,
            transcript_open: self.win.panel_height.is_some(),
            fullscreen: self.win.fullscreen,
            show_remaining: self.show_remaining,
        }
    }

    fn bar_view(&self) -> BarView {
        let playback = self.playback_view();
        let facts = self.bar_facts(&playback);
        BarView {
            facts,
            position: playback.position,
            duration: playback.duration,
            buffered: if facts.casting { 0.0 } else { self.st.buffered },
            volume: playback.volume,
            chapters: self
                .info
                .as_ref()
                .map_or_else(Vec::new, |i| i.chapters.iter().map(|c| c.start).collect()),
            ab_loop: if facts.casting {
                AbLoop::Off
            } else {
                self.ab_loop
            },
        }
    }

    pub(crate) fn sync_bar(&mut self) {
        self.refresh_gear_if_changed();
        let bar_visible =
            self.controls_visible || self.ui.as_ref().is_some_and(|u| u.controls_t() > 0.0);
        if bar_visible || crate::a11y::uia::clients_are_listening() {
            let view = self.bar_view();
            if self
                .ui
                .as_mut()
                .is_some_and(|ui| ui.apply_bar_view(&view, bar_visible))
            {
                self.dirty_bar = true;
            }
            self.reconcile_focus();
        }
        let status = self.cast_status_text();
        if self.ui.as_mut().is_some_and(|ui| ui.set_status(&status)) {
            self.needs_commit = true;
        }
        self.uia_sync_bar_events();
    }

    pub(crate) fn sync_working(&mut self) {
        let syncing = self.subtitle_sync_status();
        let text =
            if self.has_media && !self.loading && self.profile.subtitles && !self.win.is_pip() {
                syncing.as_deref().or_else(|| {
                    self.speech
                        .working()
                        .then(|| strings::text(Key::TranslateWorking))
                })
            } else {
                None
            };
        if let Some(ui) = self.ui.as_mut() {
            self.needs_commit |= ui.set_working(text);
        }
        // SAFETY: timer calls and the minimized-state query use our own window.
        unsafe {
            let visible = !self.shutting_down
                && self.ui.as_ref().is_some_and(Ui::working_visible)
                && !IsIconic(self.hwnd).as_bool();
            if visible && !self.working_timer {
                self.working_timer =
                    SetTimer(Some(self.hwnd), TIMER_WORKING, WORKING_INTERVAL_MS, None) != 0;
            } else if !visible && self.working_timer {
                let _ = KillTimer(Some(self.hwnd), TIMER_WORKING);
                self.working_timer = false;
            }
        }
    }

    pub fn on_working_timer(&mut self) {
        if self.working_timer {
            if let Some(ui) = self.ui.as_mut() {
                ui.tick_working();
            }
            self.needs_commit = true;
            self.flush();
        }
    }
}
