//! Geometry of the open panel: scrolling, hit testing and keyboard stops.

use super::*;

impl GearPanel {
    pub(super) fn view_top(&self) -> f32 {
        if self.view == GearView::Root {
            theme::GEAR_PAD
        } else {
            HEADER_TOP + theme::GEAR_ROW_H + 1.0 + HEADER_GAP
        }
    }

    pub fn content_height(&self) -> f32 {
        let items_h = self.offsets.last().copied().unwrap_or_default();
        self.view_top() + items_h + theme::GEAR_PAD
    }

    pub fn height(&self) -> f32 {
        self.content_height().min(self.max_height).max(0.0)
    }

    pub(super) fn viewport_height(&self) -> f32 {
        (self.height() - self.view_top() - theme::GEAR_PAD).max(0.0)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - self.height()).max(0.0)
    }

    pub fn scroll_by(&mut self, delta: f32) {
        self.scroll = (self.scroll + delta).clamp(0.0, self.max_scroll());
    }

    pub fn scroll_key(&mut self, key: Scroll) {
        let page = (self.viewport_height() - WHEEL_STEP).max(WHEEL_STEP);
        match key {
            Scroll::Line(d) => self.scroll_by(d as f32 * WHEEL_STEP),
            Scroll::Page(d) => self.scroll_by(d as f32 * page),
            Scroll::Home => self.scroll = 0.0,
            Scroll::End => self.scroll = self.max_scroll(),
        }
    }

    pub fn back_rect(&self) -> Option<Rect> {
        (self.view != GearView::Root).then(|| {
            Rect::new(
                theme::GEAR_PAD,
                HEADER_TOP,
                theme::GEAR_W - 2.0 * theme::GEAR_PAD,
                theme::GEAR_ROW_H,
            )
        })
    }

    pub fn item_rect(&self, index: usize) -> Rect {
        let y_off = self.offsets[index];
        let h = self.items.get(index).map_or(0.0, GearItem::height);
        Rect::new(
            theme::GEAR_PAD,
            self.view_top() + y_off - self.scroll,
            theme::GEAR_W - 2.0 * theme::GEAR_PAD,
            h,
        )
    }

    /// Visible rectangle of item `index` clipped to the scroll viewport, or `None` when scrolled
    /// offscreen.
    pub fn visible_item_rect(&self, index: usize) -> Option<Rect> {
        let item = self.items.get(index)?;
        if item.is_divider() {
            return None;
        }
        let r = self.item_rect(index);
        let top = r.y.max(self.view_top());
        let bottom = r.bottom().min(self.height() - theme::GEAR_PAD);
        (bottom > top).then(|| Rect::new(r.x, top, r.w, bottom - top))
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if let Some(back) = self.back_rect()
            && back.contains(x, y)
        {
            return Some(Part::Back);
        }
        let view_top = self.view_top();
        let view_bottom = self.height() - theme::GEAR_PAD;
        if y < view_top || y >= view_bottom {
            return None;
        }
        let offset = y - view_top + self.scroll;
        let i = self
            .offsets
            .partition_point(|&top| top <= offset)
            .saturating_sub(1);
        self.items
            .get(i)
            .filter(|item| item.is_interactive() && self.item_rect(i).contains(x, y))
            .map(|_| Part::Item(i))
    }

    pub(super) fn visible_range(&self) -> Range<usize> {
        let start = self
            .offsets
            .partition_point(|&top| top <= self.scroll)
            .saturating_sub(1);
        let end = self
            .offsets
            .partition_point(|&top| top < self.scroll + self.viewport_height());
        start..end.min(self.items.len())
    }

    pub fn stops(&self) -> Vec<Stop> {
        let mut out = Vec::new();
        if self.view != GearView::Root {
            out.push(Stop::Back);
        }
        for (i, item) in self.items.iter().enumerate() {
            if item.is_interactive() {
                out.push(Stop::Item(i));
            }
        }
        out
    }

    pub(super) fn scroll_to_focus(&mut self) {
        if let Stop::Item(i) = self.focus
            && i < self.items.len()
        {
            let y_off: f32 = self.items[..i].iter().map(GearItem::height).sum();
            let h = self.items[i].height();
            let top = self.view_top() + y_off;
            let view_top = self.view_top();
            let view_bottom = self.height() - theme::GEAR_PAD;
            if top - self.scroll < view_top {
                self.scroll = top - view_top;
            } else if top + h - self.scroll > view_bottom {
                self.scroll = top + h - view_bottom;
            }
            self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        }
    }

    pub(super) fn move_focus(&mut self, delta: i32) {
        let stops = self.stops();
        if stops.is_empty() {
            return;
        }
        let at = stops.iter().position(|s| *s == self.focus).unwrap_or(0) as i32;
        let n = stops.len() as i32;
        self.focus = stops[(at + delta).rem_euclid(n) as usize];
        self.focus_visible = true;
        self.scroll_to_focus();
    }

    pub fn focus_stop(&mut self, stop: Stop) -> bool {
        if !self.stop_valid(stop) {
            return false;
        }
        self.focus = stop;
        self.focus_visible = true;
        self.scroll_to_focus();
        true
    }
}
