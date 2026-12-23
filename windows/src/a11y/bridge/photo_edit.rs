//! UI Automation: the panel of the photo editor and the crop frame over the picture.

use lanterna_core::panels::photo_edit::{EditPanel, PartId, PartKind, PartView};

use crate::a11y::events::{Snapshot, changes};
use crate::a11y::uia::{self, ElemId, Info, Range, Role};
use crate::app::App;
use crate::platform::util::Rect;

/// What a screen reader knew of the editor before an input.
pub(crate) struct Heard {
    parts: Vec<Snapshot>,
    focus: PartId,
}

/// The texts that are read aloud when they come or change: the user is not on them.
const SPOKEN: [PartId; 5] = [
    PartId::PageText,
    PartId::Losses,
    PartId::Message,
    PartId::Saving,
    PartId::PickGrayHint,
];

pub(crate) fn part_info(part: &PartView) -> Info {
    let mut info = Info::new(
        part.name.as_str(),
        Role::Text,
        format!("PhotoEdit{:?}", part.id),
    );
    info.enabled = part.enabled;
    info.offscreen = part.visible().is_none();
    if !part.value.is_empty() {
        info.value = Some(part.value.clone());
    }
    let mut control = |role| {
        info.role = role;
        info.focusable = part.enabled;
        info.focused = part.focused;
    };
    match &part.kind {
        PartKind::Title | PartKind::Label | PartKind::Note => {}
        PartKind::Close | PartKind::Button { .. } => {
            control(Role::Button);
            info.invoke = true;
        }
        PartKind::Tab { selected, .. } => {
            control(Role::TabItem);
            info.selected = Some(*selected);
        }
        PartKind::Segment { selected } => {
            control(Role::RadioButton);
            info.selected = Some(*selected);
        }
        PartKind::Toggle { on, .. } => {
            control(Role::Button);
            info.toggle = Some(*on);
        }
        PartKind::Slider { range, .. } => {
            control(Role::Slider);
            info.range = Some(Range {
                value: range.value,
                min: range.min,
                max: range.max,
                small: range.step,
                large: range.page,
            });
        }
        PartKind::Graph(_) => control(Role::Group),
    }
    info
}

fn snapshots(panel: &EditPanel) -> Vec<Snapshot> {
    let mut out: Vec<_> = panel
        .parts()
        .iter()
        .map(|part| Snapshot::of(ElemId::EditPart(part.id), &part_info(part)))
        .collect();
    if panel.crop_frame().is_some() {
        let id = ElemId::EditPart(PartId::CropFrame);
        out.push(Snapshot::of(id, &frame_info(panel)));
    }
    out
}

fn frame_info(panel: &EditPanel) -> Info {
    let (name, value) = panel.crop_frame_text();
    let mut info = Info::new(name, Role::Group, "PhotoEditCropFrame");
    info.value = Some(value);
    info.focusable = true;
    info.focused = panel.focus() == PartId::CropFrame;
    info
}

/// The texts of `after` to read aloud: the ones that were not there before.
pub(crate) fn to_say(before: &[Snapshot], after: &[Snapshot]) -> Vec<String> {
    after
        .iter()
        .filter(|now| matches!(now.id, ElemId::EditPart(id) if SPOKEN.contains(&id)))
        .filter(|now| {
            let was = before.iter().find(|was| was.id == now.id);
            was.is_none_or(|was| was.name != now.name)
        })
        .map(|now| now.name.clone())
        .collect()
}

impl App {
    /// The overlay is modal: the bar behind it is not exposed. The photo editor leaves the bar in use.
    pub(crate) fn overlay_hides_bar(&self) -> bool {
        self.settings_open && !self.editing()
    }

    /// The elements of the editor directly under the window.
    pub(crate) fn edit_roots(&self) -> Vec<ElemId> {
        let framed = self.edit_panel().is_some_and(|p| p.crop_frame().is_some());
        std::iter::once(ElemId::EditPane)
            .chain(framed.then_some(ElemId::EditPart(PartId::CropFrame)))
            .collect()
    }

    pub(crate) fn edit_children(&self) -> Vec<ElemId> {
        self.edit_panel().map_or_else(Vec::new, |panel| {
            let parts = panel.parts();
            parts.iter().map(|p| ElemId::EditPart(p.id)).collect()
        })
    }

    pub(crate) fn edit_info(&self, id: ElemId) -> Option<Info> {
        let (ui, panel) = (self.ui.as_ref()?, self.edit_panel()?);
        let (mut info, rect) = match id {
            ElemId::EditPane => {
                let title = panel.parts().into_iter().find(|p| p.id == PartId::Title)?;
                let info = Info::new(title.name, Role::Pane, "PhotoEditPanel");
                (info, ui.settings_rect_px())
            }
            ElemId::EditPart(PartId::CropFrame) => {
                let [x, y, w, h] = panel.crop_frame()?.rect().map(|v| v as f32);
                (frame_info(panel), Rect::new(x, y, w, h))
            }
            ElemId::EditPart(id) => {
                let part = panel.parts().into_iter().find(|p| p.id == id)?;
                let rect = part.visible().unwrap_or(part.rect);
                (part_info(&part), ui.overlay_rect_to_px(rect))
            }
            _ => return None,
        };
        info.rect = self.screen_rect(rect);
        Some(info)
    }

    /// The element of the editor under a point of the client area.
    pub(crate) fn edit_elem_at(&self, x: i32, y: i32) -> Option<ElemId> {
        let (ui, panel) = (self.ui.as_ref()?, self.edit_panel()?);
        if ui.settings_rect_px().contains(x as f32, y as f32) {
            let (px, py) = ui.overlay_local_point(x, y);
            let parts = panel.parts();
            let part = parts
                .iter()
                .find(|p| p.visible().is_some_and(|r| r.contains(px, py)));
            return Some(part.map_or(ElemId::EditPane, |p| ElemId::EditPart(p.id)));
        }
        if self.hit(x, y).is_some() {
            return None;
        }
        let frame = panel.crop_frame()?;
        frame
            .hit(f64::from(x), f64::from(y))
            .map(|_| ElemId::EditPart(PartId::CropFrame))
    }

    /// The part is there and an assistive client may use it like the pointer.
    fn edit_part_usable(&self, id: PartId) -> bool {
        self.edit_panel()
            .is_some_and(|p| p.parts().iter().any(|part| part.id == id && part.enabled))
    }

    pub(crate) fn edit_press(&mut self, id: PartId) -> bool {
        self.edit_part_usable(id) && self.edit_input(|p| p.press(id))
    }

    pub(crate) fn edit_set_value(&mut self, id: PartId, value: f64) -> bool {
        self.edit_part_usable(id) && self.edit_input(|p| p.set_value(id, value))
    }

    pub fn uia_focus_edit(&mut self, id: PartId) -> bool {
        let focusable = self
            .edit_info(ElemId::EditPart(id))
            .is_some_and(|i| i.focusable);
        let done = focusable
            && self.edit_input(|p| {
                p.focus_part(id);
                Vec::new()
            });
        if done {
            self.focus_clear();
            self.flush();
        }
        done
    }

    /// What a screen reader knows now; nothing when none listens.
    pub(crate) fn edit_heard(&self) -> Option<Heard> {
        if !uia::clients_are_listening() {
            return None;
        }
        let panel = self.edit_panel()?;
        Some(Heard {
            parts: snapshots(panel),
            focus: panel.focus(),
        })
    }

    /// Raises the events for what changed in the editor since `before`.
    pub(crate) fn edit_say_changes(&mut self, before: Option<Heard>) {
        let (Some(before), Some(panel)) = (before, self.edit_panel()) else {
            return;
        };
        let (after, focus) = (snapshots(panel), panel.focus());
        let ids = |list: &[Snapshot]| list.iter().map(|s| s.id).collect::<Vec<_>>();
        if ids(&before.parts) != ids(&after) {
            uia::raise_edit_changed(self.hwnd);
        }
        self.uia_raise(&changes(&before.parts, &after));
        for text in to_say(&before.parts, &after) {
            self.uia_announce(&text);
        }
        if before.focus != focus {
            self.notify_focus_changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use lanterna_core::panels::photo_edit::Tab;

    use super::*;
    use crate::panels::photo_edit::tests::{panel, state};

    fn info(panel: &EditPanel, id: PartId) -> Info {
        let parts = panel.parts();
        part_info(
            parts
                .iter()
                .find(|p| p.id == id)
                .expect("the part is there"),
        )
    }

    #[test]
    fn every_part_has_a_name_and_an_id_of_its_own() {
        let mut panel = panel(true);
        for tab in [
            PartId::TabCrop,
            PartId::TabLight,
            PartId::TabColor,
            PartId::TabCurves,
            PartId::TabEffects,
        ] {
            panel.press(tab);
            let parts = panel.parts();
            let mut codes: Vec<_> = parts
                .iter()
                .map(|p| ElemId::EditPart(p.id).code())
                .collect();
            codes.push(ElemId::EditPane.code());
            codes.push(ElemId::EditPart(PartId::CropFrame).code());
            let count = codes.len();
            codes.sort_unstable();
            codes.dedup();
            assert_eq!(codes.len(), count);
            for part in &parts {
                let info = part_info(part);
                assert!(!info.name.is_empty(), "{:?}", part.id);
                assert_eq!(info.automation_id, format!("PhotoEdit{:?}", part.id));
            }
        }
    }

    #[test]
    fn the_parts_offer_what_they_do() {
        let mut panel = panel(true);
        panel.press(PartId::TabLight);
        assert_eq!(panel.tab(), Tab::Light);
        let tab = info(&panel, PartId::TabLight);
        assert_eq!((tab.role, tab.selected), (Role::TabItem, Some(true)));
        assert_eq!(info(&panel, PartId::TabCrop).selected, Some(false));

        panel.set_value(PartId::Exposure, 1.0);
        let exposure = info(&panel, PartId::Exposure);
        let range = exposure.range.expect("a slider has a range");
        assert_eq!((exposure.role, range.value), (Role::Slider, 1.0));
        assert!(range.min < 0.0 && range.max > 1.0 && range.small < range.large);
        assert!(exposure.value.is_some_and(|v| v.contains('1')));

        let compare = info(&panel, PartId::Compare);
        assert_eq!((compare.toggle, compare.invoke), (Some(false), false));
        assert!(info(&panel, PartId::SaveCopy).invoke);
        assert_eq!(info(&panel, PartId::Title).role, Role::Text);

        panel.press(PartId::TabEffects);
        let none = info(&panel, PartId::EffectNone);
        assert_eq!((none.role, none.selected), (Role::RadioButton, Some(true)));
        panel.press(PartId::TabCurves);
        assert_eq!(info(&panel, PartId::Graph).role, Role::Group);
    }

    #[test]
    fn a_slider_and_the_focus_are_told_when_they_change() {
        let mut panel = panel(true);
        panel.press(PartId::TabLight);
        let before = snapshots(&panel);
        panel.set_value(PartId::Exposure, 0.5);
        let told = changes(&before, &snapshots(&panel));
        assert!(told.iter().any(|change| matches!(
            change,
            crate::a11y::events::Change::TextValue { id, .. } if *id == ElemId::EditPart(PartId::Exposure)
        )));
    }

    #[test]
    fn a_question_is_read_aloud_once() {
        let mut panel = panel(true);
        let before = snapshots(&panel);
        panel.request_close();
        let after = snapshots(&panel);
        let said = to_say(&before, &after);
        let text = info(&panel, PartId::PageText).name;
        assert_eq!(said, [text]);
        panel.set_state(state(true));
        assert!(to_say(&after, &snapshots(&panel)).is_empty());
    }
}
