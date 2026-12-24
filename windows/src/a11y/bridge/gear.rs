//! UI Automation: the gear panel and its in-place submenus.

use crate::a11y::uia::{ElemId, Info, Role};
use crate::app::App;
use crate::panels::gear::gear_panel::{GearPanel, GearRowKind, Part, Stop};
use crate::platform::util::Rect;
use crate::strings::{self, Key};
use lanterna_core::menu::ItemKind;

impl App {
    pub(crate) fn gear_info(&self, id: ElemId) -> Option<Info> {
        if !self.gear_open {
            return None;
        }
        let ui = self.ui.as_ref()?;
        let (mut info, local_rect) = gear_elem_info(ui.gear_ref()?, id)?;
        if let Some(rect) = local_rect {
            info.rect = self.screen_rect(ui.overlay_rect_to_px(rect));
        } else if id == ElemId::GearPane {
            info.rect = self.screen_rect(ui.settings_rect_px());
        }
        Some(info)
    }

    pub fn uia_focus_gear(&mut self, id: ElemId) -> bool {
        if !self.gear_open {
            return false;
        }
        let Some(stop) = self.gear_ref().and_then(|g| match gear_part(g, id)? {
            Part::Back => Some(Stop::Back),
            Part::Item(i) => Some(Stop::Item(i)),
        }) else {
            return false;
        };
        let done = self.gear_model().is_some_and(|g| g.focus_stop(stop));
        if done {
            self.dirty_settings = true;
            self.flush();
            self.notify_focus_changed();
        }
        done
    }

    pub fn uia_invoke_gear(&mut self, id: ElemId) -> bool {
        let Some(part) = self.gear_ref().and_then(|g| gear_part(g, id)) else {
            return false;
        };
        self.gear_click(part)
    }

    pub fn uia_expand(&mut self, id: ElemId) -> bool {
        match self
            .gear_info(id)
            .filter(|info| info.enabled)
            .and_then(|info| info.expand_collapse)
        {
            Some(true) => true,
            Some(false) if self.uia_invoke_gear(id) => {
                self.flush();
                true
            }
            _ => false,
        }
    }

    pub fn uia_collapse(&mut self, id: ElemId) -> bool {
        let ElemId::GearRow(id) = id else {
            return false;
        };
        if !self.gear_open {
            return false;
        }
        let Some(panel) = self.gear_ref() else {
            return false;
        };
        if let Some(target) = panel
            .owners
            .iter()
            .find(|(owner, _)| *owner == id)
            .and_then(|(_, item)| item.page())
        {
            let done = self.gear_input(|g, state| g.close_subpanel(target, state));
            self.flush();
            done
        } else {
            gear_elem_info(panel, ElemId::GearRow(id))
                .is_some_and(|(info, _)| info.expand_collapse == Some(false))
        }
    }
}

pub(crate) fn gear_part_id(panel: &GearPanel, part: Part) -> Option<ElemId> {
    match part {
        Part::Back => Some(ElemId::GearBack(panel.back_id)),
        Part::Item(i) => panel.item_id(i).map(ElemId::GearRow),
    }
}

pub(super) fn gear_part(panel: &GearPanel, id: ElemId) -> Option<Part> {
    match id {
        ElemId::GearBack(id) if id == panel.back_id && panel.back_rect().is_some() => {
            Some(Part::Back)
        }
        ElemId::GearRow(id) => panel
            .item_index(id)
            .filter(|&i| panel.items[i].is_interactive())
            .map(Part::Item),
        _ => None,
    }
}

pub(crate) fn gear_elem_children(panel: &GearPanel, id: ElemId) -> Vec<ElemId> {
    let owner = if id == ElemId::GearPane {
        0
    } else if let ElemId::GearRow(id) = id
        && let Some(i) = panel.owners.iter().position(|(owner, _)| *owner == id)
    {
        i + 1
    } else {
        return Vec::new();
    };
    if let Some((id, _)) = panel.owners.get(owner) {
        return vec![ElemId::GearRow(*id)];
    }
    let mut out = Vec::new();
    if panel.back_rect().is_some() {
        out.push(ElemId::GearBack(panel.back_id));
    }
    out.extend((0..panel.items.len()).filter_map(|i| panel.item_id(i).map(ElemId::GearRow)));
    out
}

pub(crate) fn gear_elem_parent(panel: &GearPanel, id: ElemId) -> Option<ElemId> {
    let owner = match id {
        ElemId::GearBack(id) if id == panel.back_id && panel.back_rect().is_some() => {
            panel.owners.last()
        }
        ElemId::GearRow(id) if panel.item_index(id).is_some() => panel.owners.last(),
        ElemId::GearRow(id) => panel
            .owners
            .iter()
            .position(|(owner, _)| *owner == id)?
            .checked_sub(1)
            .and_then(|i| panel.owners.get(i)),
        _ => return None,
    };
    Some(owner.map_or(ElemId::GearPane, |(id, _)| ElemId::GearRow(*id)))
}

pub(crate) fn gear_elem_info(panel: &GearPanel, id: ElemId) -> Option<(Info, Option<Rect>)> {
    match id {
        ElemId::GearPane => Some((
            Info::new(strings::settings_title(), Role::Menu, "GearPanel"),
            None,
        )),
        ElemId::GearBack(id) if id == panel.back_id => {
            let rect = panel.back_rect()?;
            let mut info = Info::new(strings::text(Key::GearBack), Role::Button, "GearBack");
            info.value = panel.title.clone();
            info.invoke = true;
            info.focusable = true;
            info.focused = panel.focus == Stop::Back;
            Some((info, Some(rect)))
        }
        ElemId::GearRow(id) => {
            let index = panel.item_index(id);
            let item = match index {
                Some(i) => &panel.items[i],
                None => &panel.owners.iter().find(|(owner, _)| *owner == id)?.1,
            };
            let name = item.value().map_or_else(
                || item.label.clone(),
                |value| strings::accessibility_time(&item.label, value),
            );
            let mut info = Info::new(name, Role::MenuItem, format!("GearRow{id}"));
            let rect = index.and_then(|i| panel.visible_item_rect(i));
            info.offscreen = rect.is_none();
            info.enabled = item.enabled;
            info.focusable = item.enabled && index.is_some();
            info.focused = info.focusable && index.is_some_and(|i| panel.focus == Stop::Item(i));
            info.invoke = info.focusable;
            info.value = item.value().map(str::to_string);
            // A switch is announced as on or off; a choice among others as selected.
            match item.kind {
                GearRowKind::Action {
                    kind: ItemKind::Check,
                    checked,
                    ..
                } => info.toggle = Some(checked),
                _ => info.selected = item.checked(),
            }
            info.expand_collapse = item.page().map(|_| index.is_none());
            Some((info, rect))
        }
        _ => None,
    }
}
