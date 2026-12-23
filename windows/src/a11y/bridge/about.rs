//! UI Automation: the About panel.

use crate::a11y::uia::{ElemId, Info, Role};
use crate::app::App;
use crate::input::text_of;
use crate::panels::about::about_panel;
use crate::platform::util::Rect;
use crate::strings;

impl App {
    /// The list entry under a client-pixel point of the About panel.
    pub(crate) fn about_item_at(&self, x: i32, y: i32) -> Option<ElemId> {
        let a = self.about_ref()?;
        let (lx, ly) = self.ui.as_ref()?.overlay_local_point(x, y);
        (0..a.item_count())
            .find(|i| a.item_rect(*i).contains(lx, ly) && a.is_visible(a.item_rect(*i)))
            .map(ElemId::AboutItem)
    }

    pub(crate) fn about_info(&mut self, id: ElemId) -> Option<Info> {
        let ui = self.ui.as_ref()?;
        let a = ui.settings.as_ref()?.about.as_ref()?;
        let to_screen = |r: Rect| self.screen_rect(ui.overlay_rect_to_px(r));
        let spec = match id {
            ElemId::AboutPane => {
                let mut i = Info::new(strings::menu_about(), Role::Pane, "AboutPanel");
                i.rect = self.screen_rect(ui.settings_rect_px());
                return Some(i);
            }
            ElemId::AboutVersion => {
                let r = a.version_rect();
                let mut i = Info::new(
                    strings::about_version_label(&a.version),
                    Role::Text,
                    "AboutVersion",
                );
                i.rect = to_screen(r);
                i.offscreen = !a.is_visible(r);
                return Some(i);
            }
            ElemId::AboutItem(n) => {
                let r = a.item_rect(n);
                let mut i = Info::new(
                    a.item_texts(&text_of).get(n)?.clone(),
                    Role::Text,
                    format!("AboutItem{n}"),
                );
                i.rect = to_screen(r);
                i.offscreen = !a.is_visible(r);
                return Some(i);
            }
            ElemId::AboutClose => (
                about_panel::Part::Close,
                strings::about_close(),
                "AboutClose",
            ),
            ElemId::AboutLicences => (
                about_panel::Part::Licences,
                strings::about_open_licenses(),
                "AboutLicences",
            ),
            ElemId::AboutNotices => (
                about_panel::Part::Notices,
                strings::about_open_notices(),
                "AboutNotices",
            ),
            _ => return None,
        };
        let (part, name, auto) = spec;
        let r = a.part_rect(part)?;
        let mut i = Info::new(name, Role::Button, auto);
        i.rect = to_screen(r);
        i.offscreen = part != about_panel::Part::Close && !a.is_visible(r);
        i.invoke = true;
        i.focusable = true;
        i.focused = a.focus == part;
        Some(i)
    }
}
