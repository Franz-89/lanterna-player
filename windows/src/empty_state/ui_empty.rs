//! The empty screen of the compositor.

use crate::controls::thumb::Image;
use crate::draw::Ui;
use crate::draw::gfx::Result;
use crate::empty_state::empty;
use crate::platform::util::Rect;
use lanterna_core::RecentEntry;
use std::path::PathBuf;

impl Ui {
    pub fn draw_empty(&self) -> Result<()> {
        self.empty_dirty.set(true);
        Ok(())
    }

    /// The Continue watching rows that fit in the window.
    pub fn shown_recent(&self) -> &[RecentEntry] {
        &self.recent_entries[..empty::visible_rows(self.client_dip(), self.recent_entries.len())]
    }

    pub fn empty_rect_px(&self) -> Rect {
        let (w, h) = empty::size(self.client_dip(), self.shown_recent().len());
        let (w, h) = (w * self.scale, h * self.scale);
        Rect::new(
            (self.client_px.0 as f32 - w) / 2.0,
            (self.client_px.1 as f32 - h) / 2.0,
            w,
            h,
        )
    }

    /// Takes the rows to show and returns the thumbnails to produce: `(file, position)`.
    pub fn set_recent(&mut self, entries: &[RecentEntry]) -> Vec<(PathBuf, f64)> {
        if self.recent_entries == entries {
            return Vec::new();
        }
        self.recent_entries = entries.to_vec();
        self.recent_version = self.recent_version.wrapping_add(1);
        let client = self.client_dip();
        empty::layout_recent(&mut self.empty_widgets, entries, client);
        self.empty_dirty.set(true);
        self.recent_images
            .retain(|key, _| entries.iter().any(|e| empty::thumb_key(e) == *key));
        entries
            .iter()
            .filter(|e| lanterna_core::media::address::from_path(&e.path).is_none())
            .filter(|e| !self.recent_images.contains_key(&empty::thumb_key(e)))
            .map(|e| (e.path.clone(), empty::resume_position(e).unwrap_or(0.0)))
            .collect()
    }

    pub fn set_recent_images(&mut self, images: Vec<(PathBuf, f64, Image)>) {
        let wanted: Vec<_> = self.recent_entries.iter().map(empty::thumb_key).collect();
        self.recent_images.extend(
            images
                .into_iter()
                .map(|(path, position, image)| ((path, position.to_bits()), image))
                .filter(|(key, _)| wanted.contains(key)),
        );
        self.recent_version = self.recent_version.wrapping_add(1);
        self.empty_dirty.set(true);
    }

    pub fn set_empty_visible(&mut self, visible: bool) -> Result<()> {
        if visible && !self.empty_visible {
            self.empty_dirty.set(true);
        }
        self.empty_visible = visible;
        Ok(())
    }
}
