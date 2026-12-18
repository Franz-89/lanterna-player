//! The playlist panel (Ctrl+P): opening it from the files the player holds, keeping it in step with
//! the playlist, and what its rows and keys do. Port of windows/src/app/playlist_ui.rs.

use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::WidgetExt;

use super::Inner;
use super::panel::Panel;
use super::playlist::{Outcome, PanelKey, PlaylistPanel};
use crate::theme;

impl Inner {
    /// Ctrl+P and the menu: opens the playlist, or closes it when it is the panel showing.
    pub(super) fn toggle_playlist(self: &Rc<Self>) {
        let showing = self.panel_open()
            && self
                .layer
                .read(|m| matches!(m.panel, Some(Panel::Playlist(_))));
        if showing {
            self.close_panel();
        } else {
            self.open_playlist();
        }
    }

    pub(super) fn open_playlist(self: &Rc<Self>) {
        if crate::window::is_pip() || !self.s.borrow().wanted {
            return;
        }
        let Some(list) = self
            .controller
            .player()
            .and_then(|p| p.playlist())
            .filter(|list| !list.items().is_empty())
        else {
            return;
        };
        let (paths, current) = (list.items().to_vec(), list.index());
        self.show_panel(|height| {
            Panel::Playlist(PlaylistPanel::new(
                theme::SETTINGS_W,
                height,
                paths,
                current,
            ))
        });
    }

    /// Reads the playlist back from the player: its order, the file that plays and, while the panel
    /// is open, the rows. Called when a file loads and when the order changes.
    pub(super) fn sync_playlist(self: &Rc<Self>) {
        let player = self.controller.player();
        let shuffled = player.as_ref().is_some_and(|p| p.is_shuffled());
        let list = player.and_then(|p| p.playlist());
        {
            let mut s = self.s.borrow_mut();
            s.shuffled = shuffled;
            s.folder = list.as_ref().map(|l| (l.index(), l.items().len()));
        }
        if let Some(list) = list {
            let changed = self.layer.with(|m| match &mut m.panel {
                Some(Panel::Playlist(panel)) => panel.replace(list.items().to_vec(), list.index()),
                _ => false,
            });
            if changed {
                self.layer.queue_draw();
            }
        }
        self.sync_bar();
    }

    pub(super) fn playlist_outcome(self: &Rc<Self>, outcome: Outcome) {
        match outcome {
            Outcome::None => {}
            Outcome::Close => self.close_panel(),
            Outcome::Play(index) => self.play_playlist_row(index),
        }
    }

    /// Plays a row of the panel. The file is the one the row showed: a list that changed meanwhile
    /// makes the player ignore the request.
    fn play_playlist_row(self: &Rc<Self>, index: usize) {
        let path = self.layer.read(|m| match &m.panel {
            Some(Panel::Playlist(panel)) => panel.path(index).map(ToOwned::to_owned),
            _ => None,
        });
        let Some(path) = path else { return };
        self.cast_leave_for_new_file();
        self.clear_ab_loop();
        let at_end = self.controller.state().eof_reached;
        self.controller.play_playlist_item(index, path, at_end);
    }

    /// A key while the playlist panel is open. Only the keys of a list are taken; Space and Enter
    /// act on a row only once the keyboard ring is showing (otherwise Space keeps pausing).
    pub(super) fn playlist_key(self: &Rc<Self>, key: gdk::Key, shift: bool) -> bool {
        let key = match key {
            gdk::Key::Up | gdk::Key::KP_Up => PanelKey::Line(-1),
            gdk::Key::Down | gdk::Key::KP_Down => PanelKey::Line(1),
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => PanelKey::Page(-1),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => PanelKey::Page(1),
            gdk::Key::Home | gdk::Key::KP_Home => PanelKey::Home,
            gdk::Key::End | gdk::Key::KP_End => PanelKey::End,
            gdk::Key::Tab => PanelKey::Tab { backwards: shift },
            gdk::Key::ISO_Left_Tab => PanelKey::Tab { backwards: true },
            gdk::Key::space | gdk::Key::Return | gdk::Key::KP_Enter => {
                let ring = self.layer.read(
                    |m| matches!(&m.panel, Some(Panel::Playlist(panel)) if panel.focus_visible),
                );
                if !ring {
                    return false;
                }
                PanelKey::Activate
            }
            _ => return false,
        };
        let outcome = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Playlist(panel)) => panel.key(key),
            _ => Outcome::None,
        });
        self.playlist_outcome(outcome);
        self.layer.queue_draw();
        true
    }
}
