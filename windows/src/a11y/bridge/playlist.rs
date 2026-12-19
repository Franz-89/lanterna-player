//! UI Automation: the playlist panel.

use crate::a11y::uia::{ElemId, Info, Role};
use crate::app::App;
use crate::panels::playlist::playlist_panel;
use crate::platform::util::Rect;
use crate::strings;

impl App {
    pub(crate) fn playlist_info(&self, id: ElemId) -> Option<Info> {
        use playlist_panel::Part;
        let ui = self.ui.as_ref()?;
        let panel = ui.playlist_ref()?;
        let to_screen = |r: Rect| self.screen_rect(ui.overlay_rect_to_px(r));
        let title = strings::text(strings::Key::PlaylistTitle);
        let info = match id {
            ElemId::PlaylistPane => {
                let mut i = Info::new(title, Role::Pane, "PlaylistPanel");
                i.rect = self.screen_rect(ui.settings_rect_px());
                i
            }
            ElemId::PlaylistList => {
                let mut i = Info::new(title, Role::List, "PlaylistList");
                i.rect = to_screen(panel.list_rect());
                i
            }
            ElemId::PlaylistClose => {
                let mut i = Info::new(
                    strings::text(strings::Key::PlaylistClose),
                    Role::Button,
                    "PlaylistClose",
                );
                i.rect = to_screen(panel.close_rect());
                i.invoke = true;
                i.focusable = true;
                i.focused = panel.focus == Part::Close;
                i
            }
            ElemId::PlaylistItem(index) => {
                let mut i = Info::new(
                    panel.names().get(index)?.as_str(),
                    Role::ListItem,
                    format!("PlaylistItem{index}"),
                );
                let rect = panel.visible_row_rect(index);
                i.rect = rect.map_or([0.0; 4], to_screen);
                i.offscreen = rect.is_none();
                i.invoke = true;
                i.focusable = true;
                i.focused = panel.focus == Part::File(index);
                i.selected = Some(index == panel.current);
                i
            }
            _ => return None,
        };
        Some(info)
    }
}
