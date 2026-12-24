//! UI Automation: the settings panel.

use crate::a11y::uia::{ElemId, Info, Role};
use crate::app::App;
use crate::input::text_of;
use crate::panels::settings::settings_panel::{Control, Outcome, Part, RowId, SettingsPanel, Stop};
use crate::platform::util::Rect;
use crate::strings;

impl App {
    pub(crate) fn settings_info(&mut self, id: ElemId) -> Option<Info> {
        let (mut info, rect_px) = {
            let ui = self.ui.as_ref()?;
            let panel = &ui.settings.as_ref()?.model;
            let (info, local_rect) = settings_elem_info(panel, id)?;
            let rect_px = match local_rect {
                Some(r) => ui.overlay_rect_to_px(r),
                None => ui.settings_rect_px(),
            };
            (info, rect_px)
        };
        info.rect = self.screen_rect(rect_px);
        Some(info)
    }

    pub(crate) fn settings_row_index(&self, id: RowId) -> Option<usize> {
        self.ui
            .as_ref()?
            .settings
            .as_ref()?
            .model
            .rows()
            .iter()
            .position(|r| r.id == id)
    }

    pub(crate) fn settings_click(&mut self, part: Part) -> bool {
        if !self.settings_open {
            return false;
        }
        let Some(outcome) = self.settings_model().map(|m| m.click(part)) else {
            return false;
        };
        if outcome == Outcome::None {
            return false;
        }
        self.settings_outcome(outcome);
        true
    }
}

pub(crate) fn settings_elem_children(panel: &SettingsPanel, id: ElemId) -> Vec<ElemId> {
    match id {
        ElemId::SettingsPane => std::iter::once(ElemId::SettingsClose)
            .chain(panel.rows().iter().map(|r| ElemId::SettingRow(r.id)))
            .collect(),
        ElemId::SettingRow(row_id) => {
            let Some(row) = panel.rows().iter().find(|r| r.id == row_id) else {
                return Vec::new();
            };
            match &row.control {
                Control::Segmented { options, .. } => (0..options.len())
                    .filter_map(|j| {
                        u8::try_from(j)
                            .ok()
                            .map(|j| ElemId::SettingSegment(row_id, j))
                    })
                    .collect(),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

pub(crate) fn settings_elem_parent(panel: &SettingsPanel, id: ElemId) -> Option<ElemId> {
    match id {
        ElemId::SettingRow(row_id) => panel.rows().iter().any(|r| r.id == row_id).then_some(ElemId::SettingsPane),
        ElemId::SettingSegment(row_id, j) => panel
            .rows()
            .iter()
            .find(|r| r.id == row_id)
            .is_some_and(|r| matches!(&r.control, Control::Segmented { options, .. } if usize::from(j) < options.len()))
            .then_some(ElemId::SettingRow(row_id)),
        _ => None,
    }
}

pub(crate) fn settings_elem_info(
    panel: &SettingsPanel,
    id: ElemId,
) -> Option<(Info, Option<Rect>)> {
    match id {
        ElemId::SettingsPane => Some((
            Info::new(text_of(panel.kind.title()), Role::Pane, "SettingsPanel"),
            None,
        )),
        ElemId::SettingsClose => {
            let mut info = Info::new(strings::settings_close(), Role::Button, "SettingsClose");
            info.invoke = true;
            info.focusable = true;
            info.focused = panel.focus == Stop::Close;
            Some((info, Some(SettingsPanel::close_rect())))
        }
        ElemId::SettingRow(row_id) => {
            let i = panel.rows().iter().position(|r| r.id == row_id)?;
            let row = &panel.rows()[i];
            let label = match &row.control {
                Control::Action { button, .. }
                    if matches!(
                        row.id,
                        RowId::StatisticsCopy | RowId::RemoteStop | RowId::RemoteAddress
                    ) =>
                {
                    *button
                }
                _ => row.label,
            };
            let mut info = Info::new(label, Role::Group, format!("Setting{}", row.id as usize));
            let focused = panel.focus == Stop::Row(i);
            match &row.control {
                Control::Switch { on } => {
                    info.role = Role::CheckBox;
                    info.toggle = Some(*on);
                    info.help = row.hint_text().map(str::to_string);
                    info.focusable = true;
                    info.focused = focused;
                }
                Control::Stepper { .. } | Control::Action { .. } => {
                    info.role = Role::Button;
                    info.invoke = true;
                    info.value = Some(row.selected_label(&text_of));
                    info.help = row
                        .hint_text()
                        .map(str::to_string)
                        .or_else(|| info.value.clone());
                    info.enabled = !matches!(row.control, Control::Action { enabled: false, .. });
                    info.focusable = true;
                    info.focused = focused;
                }
                Control::Segmented { .. } => {
                    info.role = Role::Group;
                    info.help = row.hint_text().map(str::to_string);
                    info.focusable = true;
                    info.focused = focused;
                }
                Control::Info { value } => {
                    info.role = Role::Text;
                    info.value = Some(value.clone());
                    info.help = row.hint_text().map(str::to_string);
                    info.focusable = false;
                    info.focused = false;
                }
            }
            Some((info, Some(panel.control_rect(i))))
        }
        ElemId::SettingSegment(row_id, j) => {
            let i = panel.rows().iter().position(|r| r.id == row_id)?;
            let row = &panel.rows()[i];
            let Control::Segmented {
                options, selected, ..
            } = &row.control
            else {
                return None;
            };
            let idx = usize::from(j);
            let label = options.get(idx)?.clone();
            let disabled = row.is_disabled(idx);
            let mut info = Info::new(
                label,
                Role::RadioButton,
                format!("Setting{}Choice{j}", row.id as usize),
            );
            info.enabled = !disabled;
            info.focusable = !disabled;
            info.selected = Some(!disabled && *selected == idx);
            info.focused = !disabled && panel.focus == Stop::Row(i) && *selected == idx;
            info.help = row.hint_text().map(str::to_string);
            Some((info, panel.segment_rect(i, idx)))
        }
        _ => None,
    }
}
