//! The pointer over the picture beside the panel: the frame of the crop, and the gray point.

use super::pointer::Held;
use super::{CropFrame, EditPanel, EditRequest, Grab, Handle, PartId, PictureCursor, Tab};

impl EditPanel {
    /// Where the picture lies on the surface, in physical pixels
    /// ([`Player::edit_picture_rect`](crate::Player::edit_picture_rect)), and the scale of the screen: whenever one
    /// of them changes.
    pub fn set_picture(&mut self, rect: Option<[f64; 4]>, scale: f64) {
        self.picture = rect.map(|rect| (rect, scale));
        self.keep_focus();
    }

    /// The frame of the crop as it is now; `None` when the crop tool is not open.
    pub fn crop_frame(&self) -> Option<CropFrame> {
        if self.tab != Tab::Crop || self.page.is_some() {
            return None;
        }
        let (rect, scale) = self.picture?;
        CropFrame::new(
            rect,
            self.source,
            &self.state.adjustments,
            self.shape(),
            scale,
        )
    }

    /// What a screen reader says of the frame: its name, and the size in pixels of the picture it leaves.
    pub fn crop_frame_text(&self) -> (String, String) {
        (self.name(PartId::CropFrame), self.value(PartId::CropFrame))
    }

    /// What the pointer looks like at a point of the surface; `None` where the editor has nothing for it.
    pub fn picture_cursor(&self, x: f64, y: f64) -> Option<PictureCursor> {
        if let Held::Frame { grab, .. } = &self.held {
            return Some(grab.cursor());
        }
        if self.picking {
            return self.on_picture(x, y).map(|_| PictureCursor::Pick);
        }
        Some(self.crop_frame()?.hit(x, y)?.cursor())
    }

    /// The main button went down on the picture. `None`: not for the editor, the app does what it always does.
    pub fn picture_down(&mut self, x: f64, y: f64) -> Option<Vec<EditRequest>> {
        if self.page.is_some() || !matches!(self.held, Held::Nothing) {
            return None;
        }
        if self.picking {
            let (px, py) = self.on_picture(x, y)?;
            let mut out = self.settle();
            self.uncompare(&mut out);
            out.push(EditRequest::WhiteAt(px, py));
            self.pick_gray(false, &mut out);
            return Some(out);
        }
        let frame = self.crop_frame()?;
        let grab = frame.hit(x, y)?;
        let mut out = self.settle();
        self.last_click = None;
        self.focus = PartId::CropFrame;
        self.focus_visible = false;
        self.held = Held::Frame {
            frame: Box::new(frame),
            grab,
            from: (x, y),
        };
        self.begin(&mut out);
        Some(out)
    }

    /// The pointer moved with the button held; `None` when it holds nothing of the editor.
    pub fn picture_move(&mut self, x: f64, y: f64) -> Option<Vec<EditRequest>> {
        let Held::Frame { frame, grab, from } = &self.held else {
            return None;
        };
        let mut a = self.state.adjustments.clone();
        a.crop = frame.dragged(*grab, x - from.0, y - from.1);
        let mut out = Vec::new();
        self.wish = None;
        self.apply(a, &mut out);
        Some(out)
    }

    /// The button came up; `None` when it held nothing of the editor.
    pub fn picture_up(&mut self) -> Option<Vec<EditRequest>> {
        matches!(self.held, Held::Frame { .. }).then(|| self.release())
    }

    /// Moves the frame, or its right or bottom edge, by pixels of the surface: a step of the keyboard.
    pub(super) fn nudge_frame(&mut self, dx: f64, dy: f64, resize: bool) -> Vec<EditRequest> {
        let Some(frame) = self.crop_frame() else {
            return Vec::new();
        };
        let grab = if !resize {
            Grab::Inside
        } else if dy == 0.0 {
            Grab::Handle(Handle::Right)
        } else {
            Grab::Handle(Handle::Bottom)
        };
        let mut a = self.state.adjustments.clone();
        a.crop = frame.dragged(grab, dx, dy);
        self.wish = None;
        self.nudge(PartId::CropFrame, a)
    }

    /// A point of the surface on the picture, 0 to 1 across and down.
    fn on_picture(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let ([left, top, width, height], _) = self.picture?;
        let (px, py) = ((x - left) / width, (y - top) / height);
        let inside = |v: f64| (0.0..=1.0).contains(&v);
        (inside(px) && inside(py)).then_some((px, py))
    }
}
