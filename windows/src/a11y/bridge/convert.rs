//! UI Automation: the panel that converts files.

use lanterna_core::convert::Kind;

use crate::a11y::events::{Snapshot, changes};
use crate::a11y::uia::{self, ElemId, Info, Range, Role};
use crate::app::App;
use crate::panels::convert::{BlockId, BlockKind, ConvertPanel, Item, Part};
use crate::platform::util::Rect;
use crate::theme;

/// The number of a part inside the runtime ids of the panel.
pub(crate) fn part_code(part: Part) -> i32 {
    let group = |kind| match kind {
        Kind::Audio => 0,
        Kind::Picture => 1,
        Kind::Video => 2,
    };
    let at = |i: usize| i32::try_from(i).unwrap_or(99);
    match part {
        Part::Close => 0,
        Part::AddFiles => 1,
        Part::AddFolder => 2,
        Part::Beside => 3,
        Part::ChooseFolder => 4,
        Part::Convert => 5,
        Part::Cancel => 6,
        Part::ShowFolder => 7,
        Part::Again => 8,
        Part::Format(kind, i) => 100 + group(kind) * 100 + at(i),
        Part::Quality(kind, i) => 500 + group(kind) * 100 + at(i),
        Part::Size(kind, i) => 800 + group(kind) * 10 + at(i),
        Part::SizeStep(kind, larger) => 850 + group(kind) * 10 + i32::from(larger),
        Part::Failure(i) => 1000 + at(i),
    }
}

/// The number of a text inside the runtime ids of the panel.
pub(crate) fn block_code(id: BlockId) -> i32 {
    let group = |kind| match kind {
        Kind::Audio => 0,
        Kind::Picture => 1,
        Kind::Video => 2,
    };
    match id {
        BlockId::Empty => 0,
        BlockId::SaveIn => 1,
        BlockId::Folder => 2,
        BlockId::CannotWrite => 3,
        BlockId::Preparing => 4,
        BlockId::Count => 5,
        BlockId::Progress => 6,
        BlockId::Current => 7,
        BlockId::DiskFull => 8,
        BlockId::Made => 9,
        BlockId::Skipped => 10,
        BlockId::NotSmaller => 11,
        BlockId::Left => 12,
        BlockId::FailedHeading => 13,
        BlockId::More => 14,
        BlockId::Copied => 15,
        BlockId::WithoutCard => 16,
        BlockId::Group(kind) => 20 + group(kind),
        BlockId::GroupNote(kind) => 30 + group(kind),
        BlockId::SoundOnly(kind) => 40 + group(kind),
        BlockId::Quality(kind) => 50 + group(kind),
        BlockId::Size(kind) => 60 + group(kind),
        BlockId::SizeLongest(kind) => 70 + group(kind),
        BlockId::Warning(loss) => 100 + loss as i32,
        BlockId::Lost(loss) => 200 + loss as i32,
    }
}

/// The automation id of a text: what it is, as `ConvertTextGroupAudio`.
fn block_id(id: BlockId) -> String {
    let name: String = format!("{id:?}")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!("ConvertText{name}")
}

/// The name of a part that does not depend on where it stands or on its texts.
fn part_id(part: Part) -> String {
    let group = |kind| match kind {
        Kind::Audio => "Audio",
        Kind::Picture => "Picture",
        Kind::Video => "Video",
    };
    match part {
        Part::Format(kind, i) => format!("ConvertFormat{}{i}", group(kind)),
        Part::Quality(kind, i) => format!("ConvertQuality{}{i}", group(kind)),
        Part::Size(kind, i) => format!("ConvertSize{}{i}", group(kind)),
        Part::SizeStep(kind, larger) => {
            let way = if larger { "Larger" } else { "Smaller" };
            format!("ConvertSize{way}{}", group(kind))
        }
        Part::Failure(i) => format!("ConvertFailure{i}"),
        other => format!("Convert{other:?}"),
    }
}

/// What the pane holds: everything in reading order, the failed files inside their list.
fn pane_children(panel: &ConvertPanel) -> Vec<ElemId> {
    let (parts, blocks) = (panel.parts(), panel.blocks());
    let mut out = Vec::new();
    for item in panel.reading_order() {
        match item {
            Item::Block(i) => out.extend(blocks.get(i).map(|b| ElemId::ConvertBlock(b.id))),
            Item::Part(i) => match parts.get(i).map(|p| p.part) {
                Some(Part::Failure(_)) => {
                    if !out.contains(&ElemId::ConvertList) {
                        out.push(ElemId::ConvertList);
                    }
                }
                Some(part) => out.push(ElemId::ConvertPart(part)),
                None => {}
            },
        }
    }
    out
}

fn failures(panel: &ConvertPanel) -> Vec<ElemId> {
    panel
        .parts()
        .iter()
        .filter(|p| matches!(p.part, Part::Failure(_)))
        .map(|p| ElemId::ConvertPart(p.part))
        .collect()
}

impl App {
    pub(crate) fn convert_panel(&self) -> Option<&ConvertPanel> {
        self.ui.as_ref()?.convert_ref()
    }

    pub(crate) fn convert_elem_children(&self, id: ElemId) -> Vec<ElemId> {
        let Some(panel) = self.convert_panel().filter(|_| self.convert_open) else {
            return Vec::new();
        };
        match id {
            ElemId::ConvertPane => pane_children(panel),
            ElemId::ConvertList => failures(panel),
            _ => Vec::new(),
        }
    }

    pub(crate) fn convert_info(&self, id: ElemId) -> Option<Info> {
        let ui = self.ui.as_ref()?;
        let panel = ui.convert_ref()?;
        let to_screen = |r: Rect| self.screen_rect(ui.overlay_rect_to_px(r));
        // Scrolled away: nothing of it is below the header and above the bottom edge.
        let offscreen = |r: Rect| r.bottom() <= theme::SETTINGS_HEADER_H || r.y >= panel.height;
        let info = match id {
            ElemId::ConvertPane => {
                let mut i = Info::new(panel.title(), Role::Pane, "ConvertPanel");
                i.rect = self.screen_rect(ui.settings_rect_px());
                i
            }
            ElemId::ConvertList => {
                let mut i = Info::new(panel.failures_name(), Role::List, "ConvertFailures");
                let rows: Vec<Rect> = panel
                    .parts()
                    .iter()
                    .filter(|p| matches!(p.part, Part::Failure(_)))
                    .map(|p| p.rect)
                    .collect();
                let (first, last) = (rows.first()?, rows.last()?);
                let all = Rect::new(first.x, first.y, first.w, last.bottom() - first.y);
                i.rect = to_screen(all);
                i.offscreen = offscreen(all);
                i
            }
            ElemId::ConvertBlock(id) => {
                let block = panel.blocks().into_iter().find(|b| b.id == id)?;
                let mut i = match block.kind {
                    BlockKind::Progress(share) => {
                        let mut i = Info::new(block.text, Role::ProgressBar, "ConvertProgress");
                        i.range = Some(Range {
                            value: f64::from(share.clamp(0.0, 1.0)) * 100.0,
                            min: 0.0,
                            max: 100.0,
                            small: 0.0,
                            large: 0.0,
                        });
                        i
                    }
                    _ => Info::new(block.text, Role::Text, block_id(id)),
                };
                i.rect = to_screen(block.rect);
                i.offscreen = offscreen(block.rect);
                i
            }
            ElemId::ConvertPart(part) => {
                let view = panel.parts().into_iter().find(|p| p.part == part)?;
                let failure = matches!(part, Part::Failure(_));
                let role = if failure {
                    Role::ListItem
                } else if view.selected.is_some() {
                    Role::RadioButton
                } else {
                    Role::Button
                };
                let mut i = Info::new(view.name, role, part_id(part));
                i.rect = to_screen(view.rect);
                i.offscreen = part != Part::Close && offscreen(view.rect);
                i.enabled = view.enabled;
                i.focusable = view.enabled;
                i.focused = panel.focus == part;
                i.selected = view.selected;
                // A choice is selected; the folder one also opens the picker when asked to.
                i.invoke = !failure && (view.selected.is_none() || part == Part::ChooseFolder);
                i
            }
            _ => return None,
        };
        Some(info)
    }

    pub(crate) fn convert_elem_at(&self, x: i32, y: i32) -> Option<ElemId> {
        let ui = self.ui.as_ref()?;
        // Only a point on the panel.
        ui.convert_hit(x, y)?;
        let panel = ui.convert_ref()?;
        let (x, y) = ui.overlay_local_point(x, y);
        // A greyed part takes no click, and is still what is there.
        if let Some(part) = panel.under(x, y) {
            return Some(ElemId::ConvertPart(part));
        }
        let block = panel
            .blocks()
            .into_iter()
            .find(|b| y > theme::SETTINGS_HEADER_H && b.rect.contains(x, y));
        Some(block.map_or(ElemId::ConvertPane, |b| ElemId::ConvertBlock(b.id)))
    }

    pub(crate) fn convert_press(&mut self, part: Part) -> bool {
        let Some(info) = self.convert_info(ElemId::ConvertPart(part)) else {
            return false;
        };
        if !info.enabled || matches!(part, Part::Failure(_)) {
            return false;
        }
        let Some(outcome) = self.convert_model().map(|m| m.click(part)) else {
            return false;
        };
        self.convert_outcome(outcome);
        self.notify_focus_changed();
        true
    }

    pub fn uia_focus_convert(&mut self, id: ElemId) -> bool {
        let ElemId::ConvertPart(part) = id else {
            return false;
        };
        let done = self.convert_open && self.convert_model().is_some_and(|p| p.focus_part(part));
        if done {
            self.dirty_settings = true;
            self.flush();
            self.notify_focus_changed();
        }
        done
    }

    /// What a screen reader can observe of the panel, before it changes.
    pub(crate) fn convert_snapshots(&mut self) -> Vec<Snapshot> {
        let mut out = Vec::new();
        let mut pending = self.convert_elem_children(ElemId::ConvertPane);
        while let Some(id) = pending.pop() {
            if let Some(info) = self.convert_info(id) {
                out.push(Snapshot::of(id, &info));
            }
            pending.extend(self.convert_elem_children(id));
        }
        out
    }

    /// Raises what changed in the panel since `before`.
    pub(crate) fn convert_raise(&mut self, before: &[Snapshot]) {
        let after = self.convert_snapshots();
        let same =
            before.len() == after.len() && before.iter().zip(&after).all(|(a, b)| a.id == b.id);
        if !same {
            uia::raise_convert_changed(self.hwnd);
            // The part that had the focus may have gone.
            self.notify_focus_changed();
        }
        self.uia_raise(&changes(before, &after));
    }
}

#[cfg(test)]
mod tests;
