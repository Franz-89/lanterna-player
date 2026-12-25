//! The orientation sphere of the compositor.

use crate::draw::Ui;
use crate::platform::util::Rect;
use crate::view360::orient_sphere;
use lanterna_core::ViewState;

impl Ui {
    /// Shows the orient at this view, or hides it (`None`). True when the picture changed.
    pub fn set_orient(&mut self, view: Option<ViewState>) -> bool {
        if self.orient == view {
            return false;
        }
        self.orient = view;
        if view.is_none() {
            self.orient_hot = false;
        }
        self.orient_dirty.set(true);
        true
    }

    pub fn orient_view(&self) -> Option<ViewState> {
        self.orient
    }

    pub fn set_orient_hot(&mut self, hot: bool) -> bool {
        let hot = hot && self.orient.is_some();
        if self.orient_hot == hot {
            return false;
        }
        self.orient_hot = hot;
        self.orient_dirty.set(true);
        true
    }

    /// Where the orientation sphere sits, in client pixels: the top right of the video area.
    pub fn orient_rect_px(&self) -> Rect {
        orient_sphere::rect_px(self.content_width_px(), self.scale)
    }

    /// True when the pixel lies on the sphere (which exists only while a 360 video is shown).
    pub fn over_orient(&self, x_px: i32, y_px: i32) -> bool {
        self.orient.is_some() && orient_sphere::hit(self.orient_rect_px(), x_px, y_px)
    }
}
