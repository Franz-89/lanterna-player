//! The panel being laid out from the top: what places its texts, buttons and rows.

use super::*;

/// The panel being laid out, from the top.
pub(super) struct Page<'a> {
    pub(super) texts: &'a PanelTexts,
    pub(super) heights: &'a mut NoteHeights,
    pub(super) widths: &'a mut HashMap<String, f32>,
    pub(super) setting: NoteSetting,
    /// Width of the content.
    pub(super) width: f32,
    pub(super) y: f32,
    pub(super) parts: Vec<PartView>,
    pub(super) blocks: Vec<Block>,
}

impl Page<'_> {
    pub(super) fn text(&self, id: &'static str) -> String {
        (self.texts.text)(id).to_owned()
    }

    pub(super) fn counted(&self, id: &'static str, count: usize) -> String {
        fill(&self.texts.text, id, &[("count", &count.to_string())])
    }

    /// The spoken names of the groups a part is in, then its own.
    pub(super) fn spoken(&self, names: &[&str]) -> String {
        names.join((self.texts.text)("about_spoken_separator"))
    }

    /// The next rectangle `h` tall, as wide as the content.
    pub(super) fn take(&mut self, h: f32) -> Rect {
        let rect = Rect::new(SETTINGS_PAD, self.y, self.width, h);
        self.y += h;
        rect
    }

    /// Adds a button and gives it back to be changed.
    pub(super) fn push(
        &mut self,
        part: Part,
        rect: Rect,
        text: String,
        name: String,
    ) -> Option<&mut PartView> {
        self.parts.push(PartView {
            part,
            rect,
            text,
            detail: String::new(),
            name,
            selected: None,
            enabled: true,
            primary: false,
            joined: false,
        });
        self.parts.last_mut()
    }

    /// A button as wide as the content, with the space that follows it.
    pub(super) fn button(&mut self, part: Part, id: &'static str) -> Option<&mut PartView> {
        let rect = self.take(SETTINGS_CONTROL_H);
        self.y += GAP;
        let text = self.text(id);
        self.push(part, rect, text.clone(), text)
    }

    pub(super) fn block(&mut self, id: BlockId, kind: BlockKind, h: f32, text: String) {
        let rect = self.take(h);
        self.blocks.push(Block {
            id,
            kind,
            rect,
            text,
        });
    }

    pub(super) fn measure(&mut self, text: &str) -> f32 {
        let (width, note_height) = (self.width, &self.texts.note_height);
        let height = self
            .heights
            .get(text, width, self.setting, || note_height(text, width));
        (height + 2.0).max(NOTE_MIN_H)
    }

    /// The narrowest a button with `text` on one line can be. The apps only say how tall a text
    /// is in a width, so the width is searched for.
    pub(super) fn button_width(&mut self, text: &str) -> f32 {
        let note_height = &self.texts.note_height;
        let natural = *self.widths.entry(text.to_owned()).or_insert_with(|| {
            let line = note_height("x", UNWRAPPED_W);
            let (mut wraps, mut fits) = (0.0, UNWRAPPED_W);
            while fits - wraps > 1.0 {
                let mid = (wraps + fits) / 2.0;
                if note_height(text, mid) > line {
                    wraps = mid;
                } else {
                    fits = mid;
                }
            }
            fits
        });
        natural * BUTTON_SCALE + 2.0 * BUTTON_INSET
    }

    /// The widths of buttons side by side, `gap` apart: equal when every text fits that way,
    /// else each as wide as its own needs and an equal part of what is left. `None` when they do
    /// not fit on one line.
    pub(super) fn share(&mut self, texts: &[String], gap: f32) -> Option<Vec<f32>> {
        let count = texts.len() as f32;
        let room = self.width - gap * (count - 1.0);
        let needs: Vec<f32> = texts.iter().map(|text| self.button_width(text)).collect();
        if needs.iter().all(|&need| need <= room / count) {
            return Some(vec![room / count; texts.len()]);
        }
        let left = room - needs.iter().sum::<f32>();
        (left >= 0.0).then(|| needs.iter().map(|need| need + left / count).collect())
    }

    /// Buttons on one line, or one under the other when their texts do not fit on one, with the
    /// space that follows them.
    pub(super) fn row(
        &mut self,
        buttons: Vec<(Part, String, String)>,
        gap: f32,
    ) -> &mut [PartView] {
        let texts: Vec<String> = buttons.iter().map(|(_, text, _)| text.clone()).collect();
        let widths = self.share(&texts, gap);
        let (first, mut x) = (self.parts.len(), SETTINGS_PAD);
        for (i, (part, text, name)) in buttons.into_iter().enumerate() {
            let rect = match &widths {
                Some(widths) => {
                    let w = widths.get(i).copied().unwrap_or_default();
                    let rect = Rect::new(x, self.y, w, SETTINGS_CONTROL_H);
                    x += w + gap;
                    rect
                }
                None => {
                    let rect = self.take(SETTINGS_CONTROL_H);
                    self.y += GAP;
                    rect
                }
            };
            self.push(part, rect, text, name);
        }
        if widths.is_some() {
            self.y += SETTINGS_CONTROL_H + GAP;
        }
        &mut self.parts[first..]
    }

    pub(super) fn note(&mut self, id: BlockId, kind: BlockKind, text: String) {
        let h = self.measure(&text);
        self.block(id, kind, h, text);
    }

    /// Whether a line of plain text `width` wide shows `text` whole.
    pub(super) fn line_fits(&mut self, text: &str, width: f32) -> bool {
        self.button_width(text) - 2.0 * BUTTON_INSET <= width
    }

    /// A line of plain text; wrapped in the small font when it would be cut.
    pub(super) fn line_or_note(&mut self, id: BlockId, text: String) {
        if self.line_fits(&text, self.width) {
            self.block(id, BlockKind::Line, LINE_H, text);
        } else {
            self.note(id, BlockKind::Note, text);
        }
    }

    /// How many cells at least `min_w` wide stand on a line.
    pub(super) fn columns(&self, min_w: f32) -> usize {
        ((self.width + GAP) / (min_w + GAP)).max(1.0) as usize
    }

    /// `count` cells `h` tall, `columns` to a line.
    pub(super) fn grid(
        &mut self,
        h: f32,
        columns: usize,
        count: usize,
        mut cell: impl FnMut(&mut Self, usize, Rect),
    ) {
        let w = ((self.width - GAP * (columns - 1) as f32) / columns as f32).max(0.0);
        for i in 0..count {
            let (line, column) = (i / columns, i % columns);
            let rect = Rect::new(
                SETTINGS_PAD + column as f32 * (w + GAP),
                self.y + line as f32 * (h + GAP),
                w,
                h,
            );
            cell(self, i, rect);
        }
        self.y += count.div_ceil(columns) as f32 * (h + GAP);
    }
}
