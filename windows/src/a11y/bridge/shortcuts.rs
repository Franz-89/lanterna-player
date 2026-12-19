//! UI Automation: the shortcuts panel.

use crate::app::App;
use crate::a11y::uia::{ElemId, Info, Role};
use crate::panels::shortcuts::shortcuts_panel;
use crate::platform::util::Rect;
use crate::strings;

impl App {
    /// The line of the shortcuts panel under a client-pixel point.
    pub(crate) fn shortcuts_item_at(&self, x: i32, y: i32) -> Option<ElemId> {
        let p = self.shortcuts_ref()?;
        let r = self.ui.as_ref()?.settings_rect_px();
        let (lx, ly) = ((x as f32 - r.x) / self.scale, (y as f32 - r.y) / self.scale);
        p.items()
            .iter()
            .position(|i| i.rect.contains(lx, ly) && p.is_visible(i.rect))
            .map(ElemId::ShortcutsItem)
    }

    pub(crate) fn shortcuts_info(&mut self, id: ElemId) -> Option<Info> {
        let ui = self.ui.as_ref()?;
        let p = ui.shortcuts_ref()?;
        let to_screen = |r: Rect| self.screen_rect(ui.about_local_to_px(r));
        let mut i = match id {
            ElemId::ShortcutsPane => {
                let mut i = Info::new(strings::shortcuts_title(), Role::Pane, "ShortcutsPanel");
                i.rect = self.screen_rect(ui.settings_rect_px());
                return Some(i);
            }
            ElemId::ShortcutsItem(n) => {
                let item = p.items().into_iter().nth(n)?;
                let mut i = Info::new(item.name, Role::Text, format!("ShortcutsItem{n}"));
                i.rect = to_screen(item.rect);
                i.offscreen = !p.is_visible(item.rect);
                return Some(i);
            }
            ElemId::ShortcutsClose => {
                Info::new(strings::shortcuts_close(), Role::Button, "ShortcutsClose")
            }
            _ => return None,
        };
        i.rect = to_screen(p.part_rect(shortcuts_panel::Part::Close));
        i.invoke = true;
        i.focusable = true;
        i.focused = p.focus_visible;
        Some(i)
    }
}
