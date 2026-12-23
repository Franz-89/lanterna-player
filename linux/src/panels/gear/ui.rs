//! The application side of the gear panel: opening and closing it over the bar's gear button,
//! keeping it in step with the player, the keyboard, and what a choice does. Port of
//! windows/src/panels/gear/gear_ui.rs.

use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use gtk::gdk;

use super::{GearKey, Outcome, Part, RefreshResult, gear_panel};
use crate::app::state::Inner;
use crate::controls::layout::WidgetId;
use crate::i18n;
use crate::menus::Action;
use crate::panels::panel::Panel;
use crate::theme;
use lanterna_core::model3d::ModelLayers;
use lanterna_core::panels::Scroll;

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
    /// The layers a model has on: they change from the keys and the menu while the panel is open.
    model_layers: Option<ModelLayers>,
}

impl Inner {
    /// The gear button: opens the panel, or closes it when it is the panel showing.
    pub(crate) fn toggle_gear(self: &Rc<Self>) {
        self.toggle_panel(|p| matches!(p, Panel::Gear(_)), Self::open_gear);
    }

    fn open_gear(self: &Rc<Self>) {
        if crate::pip::is_pip() || !self.profile().gear {
            return;
        }
        if self.leave_editor_for(|i| i.open_gear()) {
            return;
        }
        // The gear of a model lists its layers: a file with none has nothing to show.
        if self.model_open() && self.model_layers_available().is_empty() {
            return;
        }
        let Some(load) = self.current_gear_load() else {
            return;
        };
        // Opened from the keyboard (the button has the focus ring), the rows show theirs too.
        let by_keyboard = self.s.borrow().focus == Some(WidgetId::Settings);
        let state = self.gear_menu_state();
        self.s.borrow_mut().gear_status = Some(self.gear_status());
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        self.show_panel(|_| {
            let room = self.layer.read(|m| {
                crate::controls::layout::gear_max_height(h, m.bar_rect(w, h).y, self.panel_top())
            });
            Panel::Gear(gear_panel(&state, room, load, by_keyboard))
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
            model_layers: self
                .controller
                .player()
                .and_then(|player| player.model_state())
                .map(|state| state.layers),
        }
    }

    /// The chapter at `position`, when the file has any.
    pub(crate) fn gear_chapter(&self, position: f64) -> Option<usize> {
        lanterna_core::media::chapters::playing_at(&self.s.borrow().chapters, position)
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
        let state = self.gear_menu_state();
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
            // A switch of a model: the action runs, the panel stays and `sync_bar` rebuilds its rows in place (the
            // focus stays on the row; the accessibility tree reports the new state).
            Outcome::Switch(action) => {
                if load.is_some() && self.current_gear_load() == load {
                    self.gear_pick(action);
                }
            }
            Outcome::Pick(action) => {
                self.close_panel();
                if load.is_some() && self.current_gear_load() == load {
                    self.gear_pick(action);
                }
            }
        }
    }

    fn gear_pick(self: &Rc<Self>, action: Action) {
        match action {
            Action::Speed(speed) => {
                self.controller.set_speed(speed);
                self.osd(move || i18n::speed(speed), theme::OSD_HOLD);
            }
            Action::Audio(id) => {
                self.pick_audio(id);
            }
            Action::Subtitle(id) => {
                self.pick_subtitle(id);
            }
            Action::LoadSubtitles => self.load_subtitles_dialog(),
            Action::SecondarySubtitle(id) => {
                self.pick_secondary(id);
            }
            Action::ShowOriginalSubtitle(original) => {
                if self.secondary_menu_state().original == Some(original) {
                    self.toggle_original_subtitle();
                }
            }
            Action::Chapter(index) => self.seek_to_chapter(index),
            Action::SleepSetting(setting) => self.set_sleep_timer(setting),
            Action::SleepAction(action) => self.set_sleep_action(action),
            Action::Rotate(degrees) => self.rotate_video(degrees),
            Action::Projection(choice) => self.set_projection_choice(choice),
            Action::ResetView => self.reset_view(),
            Action::SlideshowInterval(secs) => self.set_slideshow_interval(secs),
            Action::ToggleModelLayer(layer) => self.model_toggle_layer(layer),
            // No page of the panel lists the others.
            _ => {}
        }
    }

    /// Jumps to the start of chapter `index` and says which one it is.
    pub(crate) fn seek_to_chapter(self: &Rc<Self>, index: usize) {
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
        let state = self.gear_menu_state();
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
        let state = self.gear_menu_state();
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
