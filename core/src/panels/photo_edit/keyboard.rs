//! The keyboard: on the focused part, and the shortcuts of the whole editor.

use super::actions::{choice, group};
use super::pointer::Held;
use super::sliders::Slider;
use super::{EditPanel, EditRequest, PartId};
use crate::input::{Key, Mods, Platform};
use crate::panels::{Scroll, WHEEL_STEP, scroll_key_offset};

/// How far an arrow key and a page key move a point of the curve.
const POINT_STEP: f32 = 0.01;
const POINT_PAGE: f32 = 0.1;
/// Pieces the curve is looked at in when the keyboard adds a point on it.
const CURVE_STEPS: usize = 256;
/// What Shift makes of an arrow key on the frame of the crop.
const FRAME_SHIFT: f64 = 10.0;

/// A key the panel knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    Left,
    Right,
    Up,
    Down,
    Tab {
        backwards: bool,
    },
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Space,
    /// Delete, and Backspace where it is the key that deletes.
    Delete,
    Escape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub key: EditKey,
    pub shift: bool,
    /// Alt, or Option on a Mac.
    pub alt: bool,
    /// The key is being held.
    pub repeat: bool,
}

impl From<EditKey> for KeyPress {
    fn from(key: EditKey) -> Self {
        Self {
            key,
            shift: false,
            alt: false,
            repeat: false,
        }
    }
}

impl EditPanel {
    /// A key while the panel, or the frame over the picture, has the keyboard.
    pub fn key(&mut self, press: KeyPress) -> Vec<EditRequest> {
        let key = press.key;
        let once = matches!(
            key,
            EditKey::Enter | EditKey::Space | EditKey::Delete | EditKey::Escape
        );
        if once && press.repeat {
            return Vec::new();
        }
        if key == EditKey::Escape {
            return self.escape();
        }
        let mut out = self.release();
        self.focus_visible = true;
        if let EditKey::Tab { backwards } = key {
            out.extend(self.settle());
            self.walk(backwards);
            return out;
        }
        let id = self.focus;
        let handled = if !self.enabled(id) {
            None
        } else if id == PartId::CropFrame {
            self.frame_key(press)
        } else if id == PartId::Graph {
            self.graph_key(press)
        } else if let Some(slider) = Slider::of(id) {
            self.slider_key(id, slider, key)
        } else {
            self.part_key(id, key)
        };
        out.extend(match handled {
            Some(requests) => requests,
            None => self.panel_key(key),
        });
        self.show_focus_after(key);
        out
    }

    /// A shortcut of the whole editor, wherever the keyboard is; `None` when the key is not one of them. The app asks
    /// this first while the editor is open.
    pub fn editor_key(
        &mut self,
        platform: Platform,
        key: Key,
        mods: Mods,
    ) -> Option<Vec<EditRequest>> {
        if key == Key::Escape && mods == Mods::default() {
            return Some(self.escape());
        }
        if !mods.primary || mods.control || mods.alt {
            return None;
        }
        let id = match (key, mods.shift) {
            (Key::Char('z'), false) => PartId::Undo,
            (Key::Char('z'), true) => PartId::Redo,
            (Key::Char('y'), false) if platform != Platform::MacOs => PartId::Redo,
            (Key::Char('s'), false) => PartId::SaveCopy,
            _ => return None,
        };
        // A question is answered before anything else: its page has none of these parts.
        Some(self.press(id))
    }

    /// Leaves the innermost of what is open: a drag, the gray point, a question, the editor.
    fn escape(&mut self) -> Vec<EditRequest> {
        if let Some(before) = self.gesture.take() {
            self.held = Held::Nothing;
            self.last_click = None;
            self.state.adjustments = before;
            self.keep_valid();
            return vec![EditRequest::Undo];
        }
        let mut out = self.finish();
        if self.picking {
            self.pick_gray(false, &mut out);
        } else if self.page.is_some() {
            self.close_page();
        } else {
            out.extend(self.request_close());
        }
        out
    }

    fn slider_key(&mut self, id: PartId, slider: Slider, key: EditKey) -> Option<Vec<EditRequest>> {
        let scale = slider.scale();
        let now = slider.get(&self.state.adjustments);
        let value = match key {
            EditKey::Left => scale.moved(now, -scale.step),
            EditKey::Right => scale.moved(now, scale.step),
            EditKey::PageDown => scale.moved(now, -scale.page),
            EditKey::PageUp => scale.moved(now, scale.page),
            EditKey::Home => scale.min,
            EditKey::End => scale.max,
            EditKey::Delete => return Some(self.set_slider(slider, scale.neutral)),
            _ => return None,
        };
        let a = self.with_slider(slider, value);
        Some(self.nudge(id, a))
    }

    fn frame_key(&mut self, press: KeyPress) -> Option<Vec<EditRequest>> {
        let by = if press.shift { FRAME_SHIFT } else { 1.0 };
        let (dx, dy) = match press.key {
            EditKey::Left => (-by, 0.0),
            EditKey::Right => (by, 0.0),
            EditKey::Up => (0.0, -by),
            EditKey::Down => (0.0, by),
            _ => return None,
        };
        Some(self.nudge_frame(dx, dy, press.alt))
    }

    fn graph_key(&mut self, press: KeyPress) -> Option<Vec<EditRequest>> {
        let points = &self.curve(self.channel).points;
        let last = points.len().saturating_sub(1);
        let by = if press.shift { POINT_PAGE } else { POINT_STEP };
        let (dx, dy) = match press.key {
            EditKey::Left => (-by, 0.0),
            EditKey::Right => (by, 0.0),
            EditKey::Up => (0.0, by),
            EditKey::Down => (0.0, -by),
            EditKey::PageUp => (0.0, POINT_PAGE),
            EditKey::PageDown => (0.0, -POINT_PAGE),
            EditKey::Home => return Some(self.select_point(0)),
            EditKey::End => return Some(self.select_point(last)),
            EditKey::Space => {
                let next = self.point.map_or(0, |i| (i + 1) % (last + 1));
                return Some(self.select_point(next));
            }
            EditKey::Enter => return Some(self.add_point()),
            EditKey::Delete => return Some(self.remove_point()),
            EditKey::Tab { .. } | EditKey::Escape => return None,
        };
        let Some(index) = self.point else {
            return Some(self.select_point(0));
        };
        let (x, y) = points[index];
        let curve = self
            .curve(self.channel)
            .with_point_at(index, x + dx, y + dy);
        Some(self.nudge(PartId::Graph, self.with_curve(curve)))
    }

    fn select_point(&mut self, index: usize) -> Vec<EditRequest> {
        let out = self.settle();
        self.point = Some(index);
        out
    }

    /// Puts a point on the curve, in the middle of its widest gap.
    fn add_point(&mut self) -> Vec<EditRequest> {
        let curve = self.curve(self.channel);
        let widest = curve
            .points
            .windows(2)
            .max_by(|a, b| (a[1].0 - a[0].0).total_cmp(&(b[1].0 - b[0].0)));
        let added = widest.and_then(|gap| {
            let x = (gap[0].0 + gap[1].0) / 2.0;
            let line = curve.sampled(CURVE_STEPS);
            let near = line
                .iter()
                .min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()))?;
            curve.with_point(x, near.1)
        });
        match added {
            Some((curve, index)) => {
                let out = self.step(self.with_curve(curve));
                self.point = Some(index);
                out
            }
            None => Vec::new(),
        }
    }

    /// A button acts, a group chooses.
    fn part_key(&mut self, id: PartId, key: EditKey) -> Option<Vec<EditRequest>> {
        let forward = match key {
            EditKey::Enter | EditKey::Space => return Some(self.activate(id)),
            EditKey::Right => true,
            EditKey::Left => false,
            _ => return None,
        };
        let group = group(id)?;
        let at = group.iter().position(|member| *member == id)?;
        let n = group.len();
        let next = group[(if forward { at + 1 } else { at + n - 1 }) % n];
        let mut out = Vec::new();
        if self.run != Some(group[0]) {
            out = self.settle();
        }
        if let Some(a) = self.choose(choice(next)?, &mut out) {
            out.extend(self.nudge(group[0], a));
        }
        self.focus = next;
        Some(out)
    }

    /// The keys no part took: the arrows walk, the others scroll.
    fn panel_key(&mut self, key: EditKey) -> Vec<EditRequest> {
        let scroll = match key {
            EditKey::Left | EditKey::Up | EditKey::Right | EditKey::Down => {
                let out = self.settle();
                self.walk(matches!(key, EditKey::Left | EditKey::Up));
                return out;
            }
            EditKey::PageUp => Scroll::Page(-1),
            EditKey::PageDown => Scroll::Page(1),
            EditKey::Home => Scroll::Home,
            EditKey::End => Scroll::End,
            _ => return Vec::new(),
        };
        let layout = self.layout();
        self.scroll = scroll_key_offset(
            self.scroll,
            scroll,
            layout.viewport.h,
            layout.max_scroll(),
            WHEEL_STEP,
        );
        Vec::new()
    }

    /// What a key changes is brought into view, unless the key was there to scroll.
    fn show_focus_after(&mut self, key: EditKey) {
        let scrolls = matches!(
            key,
            EditKey::PageUp | EditKey::PageDown | EditKey::Home | EditKey::End
        );
        let takes_them = self.focus == PartId::Graph || Slider::of(self.focus).is_some();
        if !scrolls || takes_them {
            self.show_focus();
        }
    }
}
