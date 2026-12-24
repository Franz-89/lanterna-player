//! Where the keyboard is, and how it walks through the parts. A group of choices is one stop, on the chosen one.

use super::actions::{choice, group};
use super::{EditPanel, PartId};

/// Kept free above and below the focused part when it is scrolled into view.
const MARGIN: f32 = 4.0;

impl PartId {
    /// It takes the pointer and the keyboard; the others only say something.
    pub const fn is_interactive(self) -> bool {
        !matches!(
            self,
            PartId::Title
                | PartId::ShapeLabel
                | PartId::LevelsLabel
                | PartId::PickGrayHint
                | PartId::Saving
                | PartId::Refusal
                | PartId::Message
                | PartId::PageText
                | PartId::Losses
        )
    }
}

impl EditPanel {
    /// The part the keyboard is on. [`PartId::CropFrame`] is the frame over the picture.
    pub fn focus(&self) -> PartId {
        self.focus
    }

    /// Moves the keyboard to a part, as a screen reader does; on a group it goes to the chosen one.
    pub fn focus_part(&mut self, id: PartId) {
        let id = self.stop_of(id);
        if self.stops().contains(&id) {
            self.focus = id;
            self.show_focus();
        }
    }

    pub(super) fn has(&self, id: PartId) -> bool {
        self.layout().place(id).is_some()
    }

    /// The parts the keyboard can be on, also the disabled ones, in their order.
    fn stops(&self) -> Vec<PartId> {
        let mut stops: Vec<PartId> = self
            .layout()
            .places
            .iter()
            .map(|place| place.id)
            .filter(|id| id.is_interactive() && self.stop_of(*id) == *id)
            .collect();
        if self.crop_frame().is_some() {
            let after_tabs = stops.iter().position(|id| *id == PartId::TabCrop);
            stops.insert(after_tabs.map_or(0, |at| at + 1), PartId::CropFrame);
        }
        stops
    }

    /// The part that stands for `id` when the keyboard walks: the chosen one of its group.
    fn stop_of(&self, id: PartId) -> PartId {
        group(id)
            .into_iter()
            .flatten()
            .copied()
            .find(|member| choice(*member).is_some_and(|c| self.chosen(c)))
            .unwrap_or(id)
    }

    /// Walks to the next stop that can be used, round the ends.
    pub(super) fn walk(&mut self, backwards: bool) {
        let stops = self.stops();
        let n = stops.len();
        let at = stops.iter().position(|id| *id == self.focus).unwrap_or(0);
        let next = (1..=n)
            .map(|k| stops[(if backwards { at + n - k } else { at + k }) % n])
            .find(|id| self.enabled(*id));
        if let Some(id) = next {
            self.focus = id;
            self.show_focus();
        }
    }

    /// Scrolls until the focused part shows.
    pub(super) fn show_focus(&mut self) {
        let layout = self.layout();
        let Some(place) = layout.place(self.focus).filter(|p| p.scrolled) else {
            return;
        };
        let (rect, view) = (place.rect, layout.viewport);
        let above = rect.y - MARGIN - view.y;
        let below = rect.bottom() + MARGIN - view.bottom();
        if above < 0.0 {
            self.scroll_by(above);
        } else if below > 0.0 {
            self.scroll_by(below.min(above));
        }
    }

    /// The keyboard never stays on what is gone: it goes to what took its place.
    pub(super) fn keep_focus(&mut self) {
        let id = self.stop_of(self.focus);
        let stops = self.stops();
        let kept = match id {
            _ if stops.contains(&id) => Some(id),
            PartId::CancelSave => Some(PartId::SaveCopy),
            PartId::CropFrame => Some(self.stop_of(PartId::ShapeFree)),
            _ => None,
        };
        let next = kept
            .filter(|id| stops.contains(id))
            .or_else(|| stops.iter().copied().find(|stop| *stop as i32 > id as i32))
            .or_else(|| stops.last().copied());
        if let Some(next) = next {
            let moved = next != self.focus;
            self.focus = next;
            if moved {
                self.show_focus();
            }
        }
    }
}
