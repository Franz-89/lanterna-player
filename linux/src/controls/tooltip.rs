//! The seek tooltip and the thumbnails shown in it.

use crate::app::state::Drag;
use crate::app::state::Inner;
use crate::app::state::alive;
use crate::controls::layer::Tooltip;
use crate::controls::layout;
use crate::controls::layout::WidgetId;
use crate::controls::thumb::{ThumbRequest, ThumbResult, ThumbWorker, bucket_of};
use crate::platform::util;
use crate::{i18n, theme};
use adw::prelude::*;
use gtk::glib;
use lanterna_core::media::address;
use std::path::Path;
use std::rc::Rc;

impl Inner {
    /// Whether pictures of the open file may be made (seek previews): a local file always, a
    /// network address only when it is finite and not adaptive (`address_preview`) for this load.
    pub(crate) fn media_preview_allowed(&self) -> bool {
        let path = self.s.borrow().media_path.clone();
        let Some(path) = path else { return true };
        if address::from_path(&path).is_none() {
            return true;
        }
        let st = self.controller.state();
        st.address_preview && st.path.as_deref().map(Path::new) == Some(path.as_path())
    }

    // ------------------------------------------------------------------ seek tooltip

    /// Shows, moves or hides the tooltip of the seek bar: time and chapter under the pointer, and
    /// the preview of that moment once the second mpv has made it.
    pub(crate) fn update_tooltip(self: &Rc<Self>) {
        self.sync_bar_tooltip();
        let (over, mouse_x) = {
            let s = self.s.borrow();
            let over = s.controls_visible
                && s.mouse.is_some()
                && (s.drag == Drag::Seek
                    || (s.drag == Drag::None
                        && s.pressed.is_none()
                        && s.hot == Some(WidgetId::Seek)));
            (over, s.mouse.map_or(0.0, |m| m.0))
        };
        let duration = self.controller.state().duration;
        let seek = self.layer.read(|m| {
            m.bar
                .widget(WidgetId::Seek)
                .filter(|w| w.enabled)
                .map(|w| w.rect)
        });
        let Some(seek) = seek.filter(|_| over && duration > 0.0) else {
            // Not over the seek bar: a button the pointer has rested on explains itself.
            if !self.show_button_tooltip() {
                self.hide_tooltip();
            }
            return;
        };
        let (bx, _) = self.to_bar(mouse_x, 0.0);
        let secs = f64::from(layout::fraction_at(seek, bx)) * duration;
        let bucket = bucket_of(secs);
        let preview_allowed = self.media_preview_allowed();
        let (text, chapter, with_thumb, aspect, cached) = {
            let mut s = self.s.borrow_mut();
            let text = util::fmt_bar_time(secs);
            // A meaningful title as it is; a generic one ("Chapter 3", a timestamp) as "Chapter N".
            let chapter = s
                .chapters
                .iter()
                .enumerate()
                .rev()
                .find(|(_, start)| **start <= secs + 0.001)
                .map(|(i, _)| {
                    let title = s.chapter_titles.get(i).map_or("", |t| t.trim());
                    if lanterna_core::media::chapters::is_generic_title(title) {
                        i18n::chapter(i, "")
                    } else {
                        title.to_owned()
                    }
                });
            let with_thumb = s.has_video
                && s.media_path.is_some()
                && preview_allowed
                && !s.thumb_failed.contains(&bucket)
                && !s.thumbs.as_ref().is_some_and(ThumbWorker::unavailable);
            let cached = if with_thumb {
                s.thumb_cache.get(bucket)
            } else {
                None
            };
            s.tooltip_visible = true;
            (text, chapter, with_thumb, s.thumb_aspect, cached)
        };
        let has_cached = cached.is_some();
        self.layer.with(|m| {
            // Until the new picture arrives the old one stays, as on Windows.
            let thumb = cached
                .or_else(|| m.tooltip.as_ref().and_then(|t| t.thumb.clone()))
                .filter(|_| with_thumb);
            m.tooltip = Some(Tooltip {
                text,
                chapter,
                anchor_x: mouse_x,
                with_thumb,
                thumb,
                aspect,
            });
        });
        if with_thumb && !has_cached {
            self.want_thumb(bucket);
        } else if with_thumb {
            self.drop_thumb_request();
        }
        self.layer.queue_draw();
    }

    pub(crate) fn hide_tooltip(self: &Rc<Self>) {
        let was = {
            let mut s = self.s.borrow_mut();
            s.thumb_wanted = None;
            if let Some(timer) = s.thumb_timer.take() {
                timer.remove();
            }
            std::mem::replace(&mut s.tooltip_visible, false)
        };
        if !was {
            return;
        }
        // A tooltip taken away starts its delay again the next time the pointer rests.
        self.reset_bar_tooltip();
        if let Some(worker) = &self.s.borrow().thumbs {
            worker.cancel();
        }
        self.layer.with(|m| m.tooltip = None);
        self.layer.queue_draw();
    }

    /// Asks for the preview of `bucket` once the pointer has rested for `THUMB_DEBOUNCE`.
    fn want_thumb(self: &Rc<Self>, bucket: u64) {
        if self.s.borrow().thumb_wanted == Some(bucket) {
            return;
        }
        {
            let mut s = self.s.borrow_mut();
            s.thumb_wanted = Some(bucket);
            if let Some(timer) = s.thumb_timer.take() {
                timer.remove();
            }
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(theme::THUMB_DEBOUNCE, move || {
            alive(&weak, |i| i.request_thumb(bucket))
        });
        self.s.borrow_mut().thumb_timer = Some(id);
    }

    /// The preview needed is in the cache: nothing to wait for.
    fn drop_thumb_request(&self) {
        let mut s = self.s.borrow_mut();
        s.thumb_wanted = None;
        if let Some(timer) = s.thumb_timer.take() {
            timer.remove();
        }
    }

    fn request_thumb(self: &Rc<Self>, bucket: u64) {
        let mut s = self.s.borrow_mut();
        s.thumb_timer = None;
        let Some(path) = s.media_path.clone() else {
            return;
        };
        let worker = s.thumbs.get_or_insert_with(ThumbWorker::spawn_default);
        worker.request(ThumbRequest {
            path,
            bucket,
            cover: false,
        });
    }

    /// A preview arrived from the worker.
    pub(crate) fn on_thumb(self: &Rc<Self>, result: ThumbResult) {
        let image = match result {
            ThumbResult::Ready(image) => image,
            ThumbResult::Cover { path, image } => {
                self.on_cover(path, image);
                return;
            }
            ThumbResult::Recent {
                path,
                position,
                image,
            } => {
                self.empty
                    .set_recent_images(vec![(path, position, image.texture())]);
                return;
            }
            ThumbResult::Failed { path, bucket } => {
                let retry_view = {
                    let mut s = self.s.borrow_mut();
                    if s.media_path.as_deref() != Some(path.as_path()) {
                        return;
                    }
                    if s.thumb_failed.len() > 256 {
                        s.thumb_failed.clear();
                    }
                    s.thumb_failed.insert(bucket);
                    if s.thumb_wanted == Some(bucket) {
                        s.thumb_wanted = None;
                    }
                    s.tooltip_visible
                };
                if retry_view {
                    self.update_tooltip();
                }
                return;
            }
        };
        let current = {
            let s = self.s.borrow();
            s.media_path.as_deref() == Some(image.path.as_path())
        };
        if !current {
            return;
        }
        let texture = image.texture();
        let aspect = image.width as f32 / image.height.max(1) as f32;
        let wanted = {
            let mut s = self.s.borrow_mut();
            s.thumb_cache.insert(image.bucket, texture.clone());
            s.thumb_aspect = aspect;
            s.thumb_wanted == Some(image.bucket)
        };
        if wanted {
            self.s.borrow_mut().thumb_wanted = None;
            self.layer.with(|m| {
                if let Some(t) = m.tooltip.as_mut() {
                    t.thumb = Some(texture);
                    t.aspect = aspect;
                }
            });
            self.layer.queue_draw();
        }
    }
}
