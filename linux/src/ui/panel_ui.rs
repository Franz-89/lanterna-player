//! The side panel on the controls' side: opening and closing the settings and about panels, the
//! pointer and keyboard routing while one is open, persisting what the user changes, and keeping the
//! subtitles above the bar (windows/src/app/settings_ui.rs and about_ui.rs are the models).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio};

use super::about::{self, AboutPanel, Component};
use super::anim::Target;
use super::layout::{self, Rect};
use super::paint::{self, Font};
use super::panel::Panel;
use super::playlist;
use super::settings::{self, PanelKey, SettingsPanel};
use super::shortcuts::{self, ShortcutsPanel};
use super::{Inner, theme};
use crate::input::Key;
use crate::strings;

/// Pixels scrolled per wheel notch.
const WHEEL_STEP: f32 = 48.0;
/// Height of the header bar when it has not been measured yet.
const HEADER_FALLBACK: f32 = 47.0;
/// Name of the third-party notices file installed next to the licences folder.
pub const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt";

/// A clickable part of whichever panel is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PanelPart {
    Settings(settings::Part),
    About(about::Part),
    Shortcuts(shortcuts::Part),
    Playlist(playlist::Part),
}

/// Where the licence texts of the bundled libraries were found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Licences {
    pub components: Vec<Component>,
    /// The `licenses` folder.
    pub folder: Option<PathBuf>,
    pub notices: Option<PathBuf>,
}

/// Looks for `licenses/README.txt` and the notices file in each of `bases`; the first one that has
/// any of them wins. Nothing is found in a build that ships none (a distribution package installs
/// them under `/usr/share/lanterna`), and the panel then says so and offers no buttons.
pub(super) fn discover_licences(bases: &[PathBuf]) -> Licences {
    for base in bases {
        let folder = base.join("licenses");
        let found = Licences {
            components: std::fs::read(folder.join("README.txt"))
                .map(|b| about::parse_components(&String::from_utf8_lossy(&b)))
                .unwrap_or_default(),
            folder: folder.is_dir().then_some(folder),
            notices: Some(base.join(NOTICES_FILE)).filter(|f| f.is_file()),
        };
        if found != Licences::default() {
            return found;
        }
    }
    Licences::default()
}

/// Folders searched for the licences: next to the executable (a portable build), then the
/// installed data folders.
fn licence_bases() -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        bases.push(dir.join("../share/lanterna"));
        bases.push(dir);
    }
    bases.push(PathBuf::from("/usr/local/share/lanterna"));
    bases.push(PathBuf::from("/usr/share/lanterna"));
    bases
}

fn open_path(path: &Path) {
    let uri = gio::File::for_path(path).uri();
    if let Err(e) = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE) {
        eprintln!("lanterna: cannot open {}: {e}", path.display());
    }
}

impl Inner {
    pub(super) fn panel_open(&self) -> bool {
        self.s.borrow().panel_open
    }

    /// Where the panel sits when fully shown, in layer coordinates.
    fn panel_at(&self) -> Rect {
        let top = self.layer.read(|m| m.panel_top);
        let w = self.layer.width() as f32;
        let panel_w = self.layer.read(|m| m.panel_width(w));
        layout::panel_rect(w, self.layer.height() as f32, top, panel_w)
    }

    /// Top of the panel: below the header bar while that is on screen.
    pub(super) fn panel_top(&self) -> f32 {
        if self.window.is_fullscreen() {
            return 0.0;
        }
        let h = self.header.height() as f32;
        if h > 1.0 { h } else { HEADER_FALLBACK }
    }

    /// Brings the bar width and the panel height in line with the layer after any change.
    pub(super) fn sync_panel_geometry(&self) {
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let top = self.panel_top();
        self.layer.with(|m| {
            m.panel_top = top;
            m.sync_geometry(w, h);
        });
    }

    // ------------------------------------------------------------------ opening and closing

    pub(super) fn toggle_settings(self: &Rc<Self>) {
        let showing_settings = self.panel_open()
            && self
                .layer
                .read(|m| matches!(m.panel, Some(Panel::Settings(_))));
        if showing_settings {
            self.close_panel();
        } else {
            self.open_settings();
        }
    }

    pub(super) fn open_settings(self: &Rc<Self>) {
        if crate::window::is_pip() {
            return;
        }
        self.hardware_wanted();
        let rows = settings::rows_with(
            &self.controller.settings(),
            self.speech_space(),
            &self.models_view(),
        );
        self.show_panel(|height| Panel::Settings(SettingsPanel::new(rows, height)));
        self.measure_footnote();
    }

    /// Builds the rows of the open settings panel again (the space the speech models use changed).
    pub(super) fn refresh_settings_rows(self: &Rc<Self>) {
        let (settings, speech_bytes) = (self.controller.settings(), self.speech_space());
        let view = self.models_view();
        let refreshed = self.layer.with(|m| {
            if let Some(Panel::Settings(s)) = &mut m.panel {
                s.refresh(&settings, speech_bytes, &view);
                true
            } else {
                false
            }
        });
        if refreshed {
            self.layer.queue_draw();
        }
    }

    /// Measures the wrapped settings footnote in the active language and gives its height to the
    /// panel, so that the scroll extent includes all of it.
    fn measure_footnote(self: &Rc<Self>) {
        let height = paint::wrapped_height(
            self.layer.upcast_ref(),
            strings::settings_footnote(),
            Font::NOTE,
            SettingsPanel::inner_w(),
        );
        self.layer.with(|m| {
            if let Some(Panel::Settings(s)) = &mut m.panel {
                s.set_footnote_height(height);
            }
        });
    }

    /// F1 and Ctrl+?: opens the shortcuts panel, or closes it when it is the one showing.
    pub(super) fn toggle_shortcuts(self: &Rc<Self>) {
        let showing = self.panel_open()
            && self
                .layer
                .read(|m| matches!(m.panel, Some(Panel::Shortcuts(_))));
        if showing {
            self.close_panel();
        } else {
            self.open_shortcuts();
        }
    }

    pub(super) fn open_shortcuts(self: &Rc<Self>) {
        if crate::window::is_pip() {
            return;
        }
        // The widths come from Pango, once, so the long texts of other languages fit.
        let widget = self.layer.upcast_ref::<gtk::Widget>().clone();
        let measure = |text: &str, face: shortcuts::Face| match face {
            shortcuts::Face::Cap => paint::text_width(&widget, text, Font::BUTTON),
            shortcuts::Face::Desc => paint::text_width(&widget, text, Font::NOTE),
        };
        let width = ShortcutsPanel::width_for(self.layer.width() as f32);
        self.show_panel(|height| Panel::Shortcuts(ShortcutsPanel::new(width, height, &measure)));
    }

    pub(super) fn open_about(self: &Rc<Self>) {
        if crate::window::is_pip() {
            return;
        }
        // Looked up once: the files do not change while the app runs.
        let cached = self.s.borrow().licences.clone();
        let found = cached.unwrap_or_else(|| discover_licences(&licence_bases()));
        let (has_folder, has_notices) = (found.folder.is_some(), found.notices.is_some());
        self.s.borrow_mut().licences = Some(found.clone());
        self.show_panel(|height| {
            Panel::About(AboutPanel::new(
                found.components,
                has_folder,
                has_notices,
                height,
            ))
        });
    }

    /// Puts a panel in the side slot. From another panel it replaces it without a new animation.
    pub(super) fn show_panel(self: &Rc<Self>, make: impl FnOnce(f32) -> Panel) {
        let was_open = std::mem::replace(&mut self.s.borrow_mut().panel_open, true);
        self.focus_clear();
        self.set_hot(None);
        self.hide_tooltip();
        self.s.borrow_mut().panel_pressed = None;
        let (w, h) = (self.layer.width() as f32, self.layer.height() as f32);
        let top = self.panel_top();
        let height = layout::panel_rect(w, h, top, theme::SETTINGS_W).h;
        self.layer.start_a11y();
        self.layer.with(|m| {
            m.panel_top = top;
            m.panel = Some(make(height));
            m.panel_open = true;
        });
        if !was_open {
            self.animate(Target::Panel, 1.0, theme::SETTINGS_FADE);
        }
        self.sync_panel_geometry();
        self.show_controls();
        self.layer.queue_draw();
    }

    pub(super) fn close_panel(self: &Rc<Self>) {
        if !std::mem::replace(&mut self.s.borrow_mut().panel_open, false) {
            return;
        }
        self.s.borrow_mut().panel_pressed = None;
        self.layer.with(|m| m.panel_open = false);
        self.animate(Target::Panel, 0.0, theme::SETTINGS_FADE);
        self.schedule_idle();
        self.layer.queue_draw();
        // The question waited for the panel to close.
        self.auto_check();
    }

    // ------------------------------------------------------------------ pointer

    /// What lies under a point of the layer while a panel is open: `None` outside the panel, the part
    /// (if any) inside it.
    fn panel_hit(&self, x: f32, y: f32) -> Option<Option<PanelPart>> {
        if !self.panel_open() {
            return None;
        }
        let at = self.panel_at();
        if !at.contains(x, y) {
            return None;
        }
        let (lx, ly) = (x - at.x, y - at.y);
        Some(self.layer.read(|m| match &m.panel {
            Some(Panel::Settings(s)) => s.hit(lx, ly).map(PanelPart::Settings),
            Some(Panel::About(a)) => a.hit(lx, ly).map(PanelPart::About),
            Some(Panel::Shortcuts(s)) => s.hit(lx, ly).map(PanelPart::Shortcuts),
            Some(Panel::Playlist(l)) => l.hit(lx, ly).map(PanelPart::Playlist),
            None => None,
        }))
    }

    /// Hover over the panel; true while the pointer is on it.
    pub(super) fn panel_hover(&self, x: f32, y: f32) -> bool {
        if !self.panel_open() {
            return false;
        }
        let hit = self.panel_hit(x, y);
        let hot = hit.flatten();
        let pressed = self.s.borrow().panel_pressed.is_some();
        let changed = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) => {
                let new = match hot {
                    Some(PanelPart::Settings(p)) => Some(p),
                    _ => None,
                };
                !pressed && std::mem::replace(&mut s.hot, new) != new
            }
            Some(Panel::About(a)) => {
                let new = match hot {
                    Some(PanelPart::About(p)) => Some(p),
                    _ => None,
                };
                !pressed && std::mem::replace(&mut a.hot, new) != new
            }
            Some(Panel::Shortcuts(s)) => {
                let new = match hot {
                    Some(PanelPart::Shortcuts(p)) => Some(p),
                    _ => None,
                };
                !pressed && std::mem::replace(&mut s.hot, new) != new
            }
            Some(Panel::Playlist(l)) => {
                let new = match hot {
                    Some(PanelPart::Playlist(p)) => Some(p),
                    _ => None,
                };
                !pressed && std::mem::replace(&mut l.hot, new) != new
            }
            None => false,
        });
        if changed {
            self.layer.queue_draw();
        }
        hit.is_some()
    }

    /// The pointer left the window: nothing of the panel is hot any more.
    pub(super) fn panel_hover_clear(&self) {
        self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) => s.hot = None,
            Some(Panel::About(a)) => a.hot = None,
            Some(Panel::Shortcuts(s)) => s.hot = None,
            Some(Panel::Playlist(l)) => l.hot = None,
            None => {}
        });
        self.layer.queue_draw();
    }

    /// A press while a panel is open. Returns true when it belonged to the panel (or closed it).
    pub(super) fn panel_press(self: &Rc<Self>, gesture: &gtk::GestureDrag, x: f32, y: f32) -> bool {
        if !self.panel_open() {
            return false;
        }
        match self.panel_hit(x, y) {
            None => {
                // The header bar keeps its buttons; a click anywhere else only dismisses the panel.
                if self.on_header(f64::from(x), f64::from(y)) {
                    return false;
                }
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.cancel_click();
                self.close_panel();
            }
            Some(None) => {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.cancel_click();
            }
            Some(Some(part)) => {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.cancel_click();
                self.s.borrow_mut().panel_pressed = Some(part);
                self.set_panel_pressed(Some(part));
            }
        }
        true
    }

    fn set_panel_pressed(&self, part: Option<PanelPart>) {
        self.layer.with(|m| match (&mut m.panel, part) {
            (Some(Panel::Settings(s)), Some(PanelPart::Settings(p))) => s.pressed = Some(p),
            (Some(Panel::Settings(s)), None) => s.pressed = None,
            (Some(Panel::About(a)), Some(PanelPart::About(p))) => a.pressed = Some(p),
            (Some(Panel::About(a)), None) => a.pressed = None,
            (Some(Panel::Shortcuts(s)), Some(PanelPart::Shortcuts(p))) => s.pressed = Some(p),
            (Some(Panel::Shortcuts(s)), None) => s.pressed = None,
            (Some(Panel::Playlist(l)), Some(PanelPart::Playlist(p))) => {
                l.pressed = Some(p);
                // The keyboard ring goes away while the pointer is in use.
                l.focus_visible = false;
            }
            (Some(Panel::Playlist(l)), None) => l.pressed = None,
            _ => {}
        });
        self.layer.queue_draw();
    }

    /// The button went up (or the gesture ended). Returns true when it finished a press on the panel.
    pub(super) fn panel_release(self: &Rc<Self>, x: f32, y: f32) -> bool {
        let Some(part) = self.s.borrow_mut().panel_pressed.take() else {
            return false;
        };
        self.set_panel_pressed(None);
        if self.panel_hit(x, y) == Some(Some(part)) {
            self.panel_click(part);
        }
        true
    }

    /// The press was cancelled: nothing is pressed any more.
    pub(super) fn panel_cancel(&self) {
        if self.s.borrow_mut().panel_pressed.take().is_some() {
            self.set_panel_pressed(None);
        }
    }

    fn panel_click(self: &Rc<Self>, part: PanelPart) {
        match part {
            PanelPart::Settings(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::Settings(s)) => s.click(p),
                    _ => settings::Outcome::None,
                });
                self.settings_outcome(outcome);
            }
            PanelPart::About(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::About(a)) => a.click(p),
                    _ => about::Outcome::None,
                });
                self.about_outcome(outcome);
            }
            PanelPart::Shortcuts(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::Shortcuts(s)) => s.click(p),
                    _ => shortcuts::Outcome::None,
                });
                self.shortcuts_outcome(outcome);
            }
            PanelPart::Playlist(p) => {
                let outcome = self.layer.with(|m| match &mut m.panel {
                    Some(Panel::Playlist(l)) => l.click(p),
                    _ => playlist::Outcome::None,
                });
                self.playlist_outcome(outcome);
            }
        }
        self.layer.queue_draw();
    }

    /// The wheel over the panel scrolls it. Returns true when it was used.
    pub(super) fn panel_wheel(&self, delta: f64) -> bool {
        if !self.panel_open() {
            return false;
        }
        let Some((x, y)) = self.s.borrow().mouse else {
            return false;
        };
        if self.panel_hit(x, y).is_none() {
            return false;
        }
        let by = delta as f32 * WHEEL_STEP;
        self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) => s.scroll_by(by),
            Some(Panel::About(a)) => a.scroll_by(by),
            Some(Panel::Shortcuts(s)) => s.scroll_by(by),
            Some(Panel::Playlist(l)) => l.scroll_by(by),
            None => {}
        });
        self.layer.queue_draw();
        true
    }

    // ------------------------------------------------------------------ outcomes

    /// Applies what the settings panel reported: a change goes to the player and to the file.
    fn settings_outcome(self: &Rc<Self>, outcome: settings::Outcome) {
        match outcome {
            settings::Outcome::None => {}
            settings::Outcome::Close => self.close_panel(),
            // A button, not a setting: it asks, and deletes the speech models.
            settings::Outcome::Changed(change) if change.row == settings::RowId::SpeechSpace => {
                self.speech_delete_models()
            }
            // The button of the processor check: measure it again.
            settings::Outcome::Changed(change) if change.row == settings::RowId::ProcessorCheck => {
                self.auto_run_processor_check()
            }
            // The option of the automatic translation: turning it on opts in (the engine is set up
            // and what is shown may be translated), turning it off ends the opt-in.
            settings::Outcome::Changed(change) if change.row == settings::RowId::TranslateAuto => {
                if change.index == 1 {
                    self.auto_enable_from_settings();
                } else {
                    self.auto_option_turned_off();
                    self.set_translate_auto(false);
                }
            }
            settings::Outcome::Changed(change) => {
                let mut current = self.controller.settings();
                let language_before = current.ui_language.clone();
                if settings::apply_change(&mut current, change) {
                    // First: the rows below are built in the new language.
                    if current.ui_language != language_before {
                        self.apply_language(current.ui_language.as_deref());
                    }
                    let speech_bytes = self.speech_space();
                    let view = self.models_view_for(&current);
                    self.layer.with(|m| {
                        if let Some(Panel::Settings(s)) = &mut m.panel {
                            s.refresh(&current, speech_bytes, &view);
                        }
                    });
                    self.controller.update_settings(current);
                    if change.row == settings::RowId::TranslationModel {
                        // Another model: what is installed and what is ready must be judged again.
                        self.auto_refresh_engine();
                        self.auto_check();
                    }
                    if change.row == settings::RowId::SubtitleMode {
                        self.auto_recheck_source();
                    }
                    if change.row == settings::RowId::ClearerDialogue {
                        self.clearer_dialogue_notice();
                    }
                }
            }
        }
    }

    /// Switches the interface language at once: every label that is drawn follows on the next
    /// frame, the accessible names follow the model, and the widgets that keep their own text
    /// (the menus, the menu button, the empty window) are updated here.
    fn apply_language(self: &Rc<Self>, setting: Option<&str>) {
        strings::apply_setting(setting);
        self.relabel_menus();
        self.empty.relabel();
        // The visible playback message and the seek tooltip keep text built before the switch.
        self.refresh_osd();
        self.update_tooltip();
        self.measure_footnote();
        self.layer.queue_draw();
    }

    fn shortcuts_outcome(self: &Rc<Self>, outcome: shortcuts::Outcome) {
        if outcome == shortcuts::Outcome::Close {
            self.close_panel();
        }
    }

    fn about_outcome(self: &Rc<Self>, outcome: about::Outcome) {
        let licences = self.s.borrow().licences.clone().unwrap_or_default();
        match outcome {
            about::Outcome::None => {}
            about::Outcome::Close => self.close_panel(),
            about::Outcome::OpenLicences => {
                if let Some(folder) = licences.folder {
                    open_path(&folder);
                }
            }
            about::Outcome::OpenNotices => {
                if let Some(file) = licences.notices {
                    open_path(&file);
                }
            }
        }
    }

    // ------------------------------------------------------------------ keyboard

    /// Keys the open panel consumes; everything else keeps its normal meaning. Returns true when used.
    pub(super) fn panel_key(
        self: &Rc<Self>,
        key: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
        repeat: bool,
    ) -> bool {
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        let alt = state.contains(gdk::ModifierType::ALT_MASK);
        if ctrl && !alt && super::commands::to_key(key, keycode) == Some(Key::Char(',')) {
            // On the settings it closes them, on the about panel the settings take the slot over.
            self.toggle_settings();
            return true;
        }
        if key == gdk::Key::Escape {
            self.close_panel();
            return true;
        }
        if ctrl || alt {
            return false;
        }
        if self
            .layer
            .read(|m| matches!(m.panel, Some(Panel::Playlist(_))))
        {
            return self.playlist_key(key, shift, repeat);
        }
        let scroll = match key {
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Some(about::Scroll::Page(-1)),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Some(about::Scroll::Page(1)),
            gdk::Key::Home | gdk::Key::KP_Home => Some(about::Scroll::Home),
            gdk::Key::End | gdk::Key::KP_End => Some(about::Scroll::End),
            _ => None,
        };
        if let Some(scroll) = scroll {
            self.layer.with(|m| match &mut m.panel {
                Some(Panel::About(a)) => a.scroll_key(scroll),
                Some(Panel::Shortcuts(s)) => s.scroll_key(scroll),
                Some(Panel::Playlist(_)) => {}
                Some(Panel::Settings(s)) => s.scroll_by(match scroll {
                    about::Scroll::Page(d) => d as f32 * 300.0,
                    about::Scroll::Home => -1.0e6,
                    about::Scroll::End => 1.0e6,
                    about::Scroll::Line(d) => d as f32 * 48.0,
                }),
                None => {}
            });
            self.layer.queue_draw();
            return true;
        }
        let key = match key {
            gdk::Key::Tab => PanelKey::Tab { backwards: shift },
            gdk::Key::ISO_Left_Tab => PanelKey::Tab { backwards: true },
            gdk::Key::Left | gdk::Key::KP_Left => PanelKey::Left,
            gdk::Key::Right | gdk::Key::KP_Right => PanelKey::Right,
            gdk::Key::Up | gdk::Key::KP_Up => PanelKey::Up,
            gdk::Key::Down | gdk::Key::KP_Down => PanelKey::Down,
            gdk::Key::space | gdk::Key::Return | gdk::Key::KP_Enter => PanelKey::Activate,
            _ => return false,
        };
        enum Reported {
            Settings(settings::Outcome),
            About(about::Outcome),
            Shortcuts(shortcuts::Outcome),
        }
        let reported = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) => Some(Reported::Settings(s.key(key))),
            Some(Panel::About(a)) => Some(Reported::About(a.key(key))),
            Some(Panel::Shortcuts(s)) => Some(Reported::Shortcuts(s.key(key))),
            Some(Panel::Playlist(_)) | None => None,
        });
        match reported {
            Some(Reported::Settings(outcome)) => self.settings_outcome(outcome),
            Some(Reported::About(outcome)) => self.about_outcome(outcome),
            Some(Reported::Shortcuts(outcome)) => self.shortcuts_outcome(outcome),
            None => {}
        }
        self.layer.queue_draw();
        true
    }

    // ------------------------------------------------------------------ subtitles above the bar

    /// Sends the player the strip the subtitles must stay above: the bar's footprint while it is
    /// shown, following its fade, nothing once it is gone. Only a change is sent.
    pub(super) fn sync_subtitle_inset(&self) {
        // Nothing is sent before the first frame: the first picture must not wait for it.
        if !self.s.borrow().ready {
            return;
        }
        let (wanted, t, pip) = self.layer.read(|m| (m.wanted, m.controls_t, m.pip));
        let scale = self.layer.scale_factor().max(1) as f32;
        let height_px = (self.layer.height() as f32 * scale).round() as u32;
        if height_px == 0 {
            return;
        }
        let inset = if wanted {
            layout::subtitle_inset_px(t, scale, pip)
        } else {
            None
        };
        // What mpv is told is a whole percentage: many steps of the fade give the same one.
        let pos = layout::sub_pos_for_inset(inset, height_px);
        let changed = std::mem::replace(&mut self.s.borrow_mut().sub_pos, pos) != pos;
        if changed {
            self.controller.set_subtitle_inset(inset, height_px);
        }
    }

    /// A new file replaces the player's state: send the inset again.
    pub(super) fn forget_subtitle_inset(&self) {
        self.s.borrow_mut().sub_pos = layout::SUB_POS_DEFAULT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lanterna-about-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn nothing_installed_gives_an_empty_list_and_no_buttons() {
        let empty = temp("none");
        assert_eq!(
            discover_licences(&[empty.clone(), PathBuf::from("/nonexistent/lanterna")]),
            Licences::default()
        );
        let _ = std::fs::remove_dir_all(empty);
    }

    #[test]
    fn the_first_folder_with_licences_wins() {
        let (a, b) = (temp("a"), temp("b"));
        std::fs::create_dir_all(b.join("licenses")).unwrap();
        std::fs::write(
            b.join("licenses/README.txt"),
            "libass 0.17.5 (ISC)  https://example.org/x.tar.xz\n",
        )
        .unwrap();
        std::fs::write(b.join(NOTICES_FILE), "notices").unwrap();
        let found = discover_licences(&[a.clone(), b.clone()]);
        assert_eq!(found.components.len(), 1);
        assert_eq!(found.components[0].name, "libass");
        assert_eq!(found.folder, Some(b.join("licenses")));
        assert_eq!(found.notices, Some(b.join(NOTICES_FILE)));
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }
}
