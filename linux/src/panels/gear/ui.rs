//! The application side of the gear panel: opening and closing it over the bar's gear button,
//! keeping it in step with the player, the keyboard, and what a choice does. Port of
//! windows/src/panels/gear/gear_ui.rs.

use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gtk::gdk;
use lanterna_core::TrackKind;

use super::{GearAction, GearKey, GearPanel, GearState, Outcome, Part, RefreshResult};
use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::i18n;
use crate::menus::{MenuState, TrackItem};
use crate::panels::about::Scroll;
use crate::panels::panel::Panel;
use crate::theme;

/// What the open panel was last built from: it is rebuilt only when this changes (or when the
/// track list or the language does).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GearStatus {
    speed: f64,
    audio: Option<i64>,
    subtitle: Option<i64>,
    secondary: Option<i64>,
    chapter: Option<usize>,
    casting: bool,
    rotation: u32,
    projection: Option<lanterna_core::ProjectionOverride>,
    is_360: bool,
    slideshow_interval_secs: u32,
}

impl Inner {
    /// The gear button: opens the panel, or closes it when it is the panel showing.
    pub(crate) fn toggle_gear(self: &Rc<Self>) {
        self.toggle_panel(|p| matches!(p, Panel::Gear(_)), Self::open_gear);
    }

    fn open_gear(self: &Rc<Self>) {
        if crate::pip::is_pip() || self.is_audio() {
            return;
        }
        let Some(load) = self.current_gear_load() else {
            return;
        };
        // Opened from the keyboard (the button has the focus ring), the rows show theirs too.
        let by_keyboard = self.s.borrow().focus == Some(WidgetId::Settings);
        let state = self.gear_state();
        self.s.borrow_mut().gear_status = Some(self.gear_status());
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        self.show_panel(|_| {
            let room = self.layer.read(|m| {
                crate::controls::layout::gear_max_height(h, m.bar_rect(w, h).y, self.panel_top())
            });
            Panel::Gear(GearPanel::new(&state, room, Some(load), by_keyboard))
        });
    }

    /// The load counter of the file that plays, when a file is open and settled.
    fn current_gear_load(&self) -> Option<u64> {
        let s = self.s.borrow();
        (s.wanted && s.loading == 0).then_some(s.load_serial)
    }

    fn gear_status(&self) -> GearStatus {
        let st = self.controller.state();
        GearStatus {
            speed: st.speed,
            audio: st.audio_track,
            subtitle: st.subtitle_track,
            secondary: st.secondary_subtitle_track,
            chapter: self.gear_chapter(st.position),
            casting: self.cast_active(),
            rotation: self
                .controller
                .file_preferences()
                .rotation
                .unwrap_or_default(),
            projection: self.s.borrow().proj_choice,
            is_360: self.is_360(),
            slideshow_interval_secs: self.controller.settings().slideshow_interval_secs,
        }
    }

    /// The chapter at `position`, when the file has any.
    fn gear_chapter(&self, position: f64) -> Option<usize> {
        let s = self.s.borrow();
        if s.chapters.is_empty() {
            return None;
        }
        Some(
            s.chapters
                .iter()
                .rposition(|&start| start <= position + 0.05)
                .unwrap_or(0),
        )
    }

    /// The player's state as the panel needs it.
    fn gear_state(self: &Rc<Self>) -> GearState {
        let st = self.controller.state();
        let tracks = self.controller.tracks();
        let of = |kind: TrackKind| -> Vec<TrackItem> {
            tracks
                .iter()
                .filter(|t| t.kind == kind)
                .map(|t| TrackItem {
                    id: t.id,
                    label: i18n::track_label(t.title.as_deref(), t.lang.as_deref(), t.id),
                })
                .collect()
        };
        let position = self
            .cast_bar_overrides()
            .map_or(st.position, |tv| tv.position);
        let chapter_current = self.gear_chapter(position);
        let s = self.s.borrow();
        let chapters = s
            .chapters
            .iter()
            .enumerate()
            .map(|(i, start)| {
                (
                    i,
                    s.chapter_titles.get(i).cloned().unwrap_or_default(),
                    *start,
                )
            })
            .collect();
        GearState {
            menu: MenuState {
                has_media: s.wanted,
                audio: of(TrackKind::Audio),
                audio_current: st.audio_track,
                subtitles: of(TrackKind::Subtitle),
                subtitle_current: st.subtitle_track,
                secondary: self.secondary_menu_state(),
                speed: st.speed,
                is_360: s.projection.is_360() && s.profile.view360,
                projection: s.proj_choice,
                rotation: self
                    .controller
                    .file_preferences()
                    .rotation
                    .unwrap_or_default(),
                slideshow_interval_secs: self.controller.settings().slideshow_interval_secs,
                pip: crate::pip::is_pip(),
                profile: s.profile,
                loading: s.loading > 0,
                sleep: self.sleep_menu_state(),
                playlist_count: s.folder.map_or(0, |(_, count)| count),
                ..MenuState::default()
            },
            chapters,
            chapter_current,
            load: s.wanted.then_some(s.load_serial),
            casting: self.cast_active(),
        }
    }

    pub(crate) fn gear_showing(&self) -> bool {
        self.panel_open() && self.layer.read(|m| matches!(m.panel, Some(Panel::Gear(_))))
    }

    /// Rebuilds the open panel when what it shows changed in the player.
    pub(crate) fn refresh_gear_if_changed(self: &Rc<Self>) {
        if !self.gear_showing() || !self.gear_load_is_current() {
            return;
        }
        let status = self.gear_status();
        if self.s.borrow().gear_status.as_ref() != Some(&status) {
            self.s.borrow_mut().gear_status = Some(status);
            self.update_gear();
        }
    }

    /// A track list or language change can change labels with the same selected ids.
    pub(crate) fn refresh_gear(self: &Rc<Self>) {
        if self.gear_showing() && self.gear_load_is_current() {
            self.s.borrow_mut().gear_status = Some(self.gear_status());
            self.update_gear();
        }
    }

    /// False, and the panel closed, when the file it was built for is gone.
    fn gear_load_is_current(self: &Rc<Self>) -> bool {
        let load = self.current_gear_load();
        let current = self.layer.read(|m| match &m.panel {
            Some(Panel::Gear(g)) => !g.is_stale(load),
            _ => false,
        });
        if !current {
            self.close_panel();
        }
        current
    }

    fn update_gear(self: &Rc<Self>) {
        let state = self.gear_state();
        let result = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Gear(g)) => g.refresh(&state),
            _ => RefreshResult::Unchanged,
        });
        // A press on a row that was replaced is over.
        let released = self.layer.read(|m| match &m.panel {
            Some(Panel::Gear(g)) => g.pressed.is_none(),
            _ => true,
        });
        if released
            && matches!(
                self.s.borrow().panel_pressed,
                Some(crate::panels::ui::PanelPart::Gear(_))
            )
        {
            self.s.borrow_mut().panel_pressed = None;
        }
        if result != RefreshResult::Unchanged {
            self.layer.queue_draw();
        }
    }

    /// The panel belongs to the file that was open: it closes when another loads or the player
    /// goes. Called on every such change; it does nothing when the gear is not showing.
    pub(crate) fn close_gear(self: &Rc<Self>) {
        if self.gear_showing() {
            self.close_panel();
        }
    }

    /// Puts the keyboard ring back on the gear button after the panel closed from the keyboard.
    pub(crate) fn focus_gear_button(self: &Rc<Self>) {
        if !self.layer.read(|m| m.bar.can_focus(WidgetId::Settings)) {
            return;
        }
        self.focus_clear();
        self.s.borrow_mut().focus = Some(WidgetId::Settings);
        self.layer.with(|m| {
            if let Some(w) = m.bar.widget_mut(WidgetId::Settings) {
                w.focused = true;
            }
        });
        self.layer.queue_draw();
    }

    /// Runs what a click or key on the panel decided.
    pub(crate) fn gear_outcome(self: &Rc<Self>, outcome: Outcome, load: Option<u64>) {
        match outcome {
            Outcome::None => {}
            Outcome::Close => self.close_panel(),
            // The screen reader reads the new page from the rebuilt rows.
            Outcome::Navigated => self.layer.queue_draw(),
            Outcome::Pick(action) => {
                self.close_panel();
                if load.is_some() && self.current_gear_load() == load {
                    self.gear_pick(action);
                }
            }
        }
    }

    fn gear_pick(self: &Rc<Self>, action: GearAction) {
        match action {
            GearAction::Speed(speed) => {
                self.controller.set_speed(speed);
                self.osd(move || i18n::speed(speed), theme::OSD_HOLD);
            }
            GearAction::Audio(id) => {
                self.pick_audio(id);
            }
            GearAction::Subtitle(id) => {
                self.pick_subtitle(id);
            }
            GearAction::LoadSubtitles => self.load_subtitles_dialog(),
            GearAction::SecondarySubtitle(id) => {
                self.pick_secondary(id);
            }
            GearAction::ShowOriginal(original) => {
                if self.secondary_menu_state().original == Some(original) {
                    self.toggle_original_subtitle();
                }
            }
            GearAction::Chapter { index, .. } => self.seek_to_chapter(index),
            GearAction::SleepSetting(setting) => self.set_sleep_timer(setting),
            GearAction::SleepAction(action) => self.set_sleep_action(action),
            GearAction::Rotate(degrees) => self.rotate_video(degrees),
            GearAction::Projection(choice) => self.set_projection_choice(choice),
            GearAction::ResetView => self.reset_view(),
            GearAction::SlideshowInterval(secs) => self.set_slideshow_interval(secs),
        }
    }

    /// Jumps to the start of chapter `index` and says which one it is.
    fn seek_to_chapter(self: &Rc<Self>, index: usize) {
        if self.cast_active() {
            return;
        }
        let (start, title) = {
            let s = self.s.borrow();
            let Some(start) = s.chapters.get(index).copied() else {
                return;
            };
            (
                start,
                s.chapter_titles.get(index).cloned().unwrap_or_default(),
            )
        };
        self.controller.seek_exact(start);
        self.s.borrow_mut().seek_shown = Some((start, Instant::now()));
        self.osd(move || i18n::chapter(index, &title), theme::OSD_HOLD);
        self.sync_bar();
    }

    /// The load of the panel that is open, to hand back with its outcome.
    fn gear_load(&self) -> Option<u64> {
        self.layer.read(|m| match &m.panel {
            Some(Panel::Gear(g)) => g.loaded_at,
            _ => None,
        })
    }

    /// A click on a part of the panel.
    pub(crate) fn gear_click(self: &Rc<Self>, part: Part) {
        let state = self.gear_state();
        let load = self.gear_load();
        let outcome = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Gear(g)) => g.click(part, &state),
            _ => Outcome::None,
        });
        self.gear_outcome(outcome, load);
    }

    /// A key while the gear panel is open. Returns true when the panel took it.
    pub(crate) fn gear_key(self: &Rc<Self>, key: gdk::Key, shift: bool, repeat: bool) -> bool {
        let (key, once) = match key {
            gdk::Key::Escape => (GearKey::Escape, true),
            gdk::Key::BackSpace => (GearKey::Back, true),
            gdk::Key::Left | gdk::Key::KP_Left => (GearKey::Left, false),
            gdk::Key::Right | gdk::Key::KP_Right => (GearKey::Right, true),
            gdk::Key::Up | gdk::Key::KP_Up => (GearKey::Up, false),
            gdk::Key::Down | gdk::Key::KP_Down => (GearKey::Down, false),
            gdk::Key::Tab => (GearKey::Tab { backwards: shift }, true),
            gdk::Key::ISO_Left_Tab => (GearKey::Tab { backwards: true }, true),
            gdk::Key::space | gdk::Key::Return | gdk::Key::KP_Enter => (GearKey::Activate, true),
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => (GearKey::Scroll(Scroll::Page(-1)), false),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => {
                (GearKey::Scroll(Scroll::Page(1)), false)
            }
            gdk::Key::Home | gdk::Key::KP_Home => (GearKey::Scroll(Scroll::Home), false),
            gdk::Key::End | gdk::Key::KP_End => (GearKey::Scroll(Scroll::End), false),
            _ => return false,
        };
        // Keys that act once per press do not repeat while held.
        if repeat && once {
            return true;
        }
        if !self.gear_load_is_current() {
            return false;
        }
        let state = self.gear_state();
        let load = self.gear_load();
        let outcome = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Gear(g)) => g.key(key, &state),
            _ => Outcome::None,
        });
        self.gear_outcome(outcome, load);
        self.layer.queue_draw();
        true
    }
}
