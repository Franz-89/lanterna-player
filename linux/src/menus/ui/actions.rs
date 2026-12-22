//! The menu actions that pick a track or load subtitles from a file.

use super::*;

impl Inner {
    /// Selects an audio track; false when the file no longer has it (the menu was built for another).
    pub(crate) fn pick_audio(self: &Rc<Self>, id: i64) -> bool {
        let tracks = self.controller.tracks();
        let Some(t) = tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.id == id)
        else {
            return false;
        };
        let render = crate::tracks::subtitles::track_osd(i18n::audio_track, t);
        self.cancel_subtitle_sync(false);
        self.controller.select_audio(id);
        self.cast_tracks_changed();
        self.osd(render, theme::OSD_HOLD);
        true
    }

    /// Selects a subtitle track or turns them off; false when the file no longer has the track.
    pub(crate) fn pick_subtitle(self: &Rc<Self>, id: Option<i64>) -> bool {
        let render: Box<dyn Fn() -> String> = match id {
            Some(id) => {
                let tracks = self.controller.tracks();
                let Some(t) = tracks
                    .iter()
                    .find(|t| t.kind == TrackKind::Subtitle && t.id == id)
                else {
                    return false;
                };
                self.s.borrow_mut().last_subtitle = Some(id);
                Box::new(crate::tracks::subtitles::track_osd(i18n::subtitle_track, t))
            }
            None => {
                if let Some(current) = self.controller.state().subtitle_track {
                    self.s.borrow_mut().last_subtitle = Some(current);
                }
                Box::new(|| i18n::subtitles_off().to_owned())
            }
        };
        self.cancel_subtitle_sync(false);
        self.s.borrow_mut().last_secondary_subtitle = None;
        self.speech_tell(crate::speech::Input::UserChoseSubtitle);
        self.controller.select_subtitle(id);
        self.cast_tracks_changed();
        self.osd(render, theme::OSD_HOLD);
        self.sync_bar();
        true
    }

    /// A new file: an open menu describes the old one, so it closes and the next starts afresh.
    pub(crate) fn menus_file_changed(self: &Rc<Self>) {
        if let Some(menus) = self.menus.get() {
            menus.context.popdown();
            if let Some(p) = menus.button.popover() {
                p.popdown();
            }
        }
        self.refresh_menu();
    }

    pub(crate) fn load_lut_dialog(self: &Rc<Self>) {
        // The file the dialog was opened for: it can return after the next one began.
        let Some(loaded_at) = self.controller.media().map(|m| m.loaded_at) else {
            return;
        };
        self.pick_file(
            lut_dialog(),
            move |i, path| {
                i.set_log_colors_for(
                    loaded_at,
                    lanterna_core::media::log_video::LogColors::Lut(path),
                )
            },
            i18n::error_open,
        );
    }

    pub(crate) fn load_subtitles_dialog(self: &Rc<Self>) {
        self.pick_file(
            subtitles_dialog(),
            |i, path| {
                i.cancel_subtitle_sync(false);
                i.controller.add_subtitle_file(path)
            },
            i18n::subtitles_failed,
        );
    }

    /// Index, title and start of each chapter of the open file.
    pub(crate) fn menu_chapters(&self) -> Vec<(usize, String, f64)> {
        let s = self.s.borrow();
        s.chapters
            .iter()
            .enumerate()
            .map(|(i, start)| {
                (
                    i,
                    s.chapter_titles.get(i).cloned().unwrap_or_default(),
                    *start,
                )
            })
            .collect()
    }

    /// Jumps to a chapter; false when the file no longer has it (the menu was built for another).
    pub(crate) fn pick_chapter(self: &Rc<Self>, index: usize) -> bool {
        if index >= self.s.borrow().chapters.len() {
            return false;
        }
        self.seek_to_chapter(index);
        true
    }
}
