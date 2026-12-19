//! UI Automation: the bottom bar and the orientation sphere.

use crate::a11y::uia::{Info, Range, Role};
use crate::app::App;
use crate::draw::widgets::{Kind, Widget, WidgetId};
use crate::platform::util::Rect;
use crate::strings;

impl App {
    fn bar_widget_rect_px(&self, w: &Widget) -> Rect {
        let Some(ui) = self.ui.as_ref() else {
            return w.rect;
        };
        let s = self.scale;
        let bar = if w.id.is_empty_state() {
            ui.empty_rect_px()
        } else {
            ui.bar_rect_px()
        };
        Rect::new(
            bar.x + w.rect.x * s,
            bar.y + w.rect.y * s,
            w.rect.w * s,
            w.rect.h * s,
        )
    }

    fn bar_name(&self, w: &Widget) -> String {
        match w.id {
            WidgetId::PlayPause => if self.st.paused {
                strings::acc_play()
            } else {
                strings::acc_pause()
            }
            .to_string(),
            WidgetId::Previous => strings::acc_previous().to_string(),
            WidgetId::Next => strings::acc_next().to_string(),
            WidgetId::Elapsed | WidgetId::Total => {
                let text = match &w.kind {
                    Kind::Label { text, .. } => text.as_str(),
                    _ => "",
                };
                let label = if w.id == WidgetId::Elapsed {
                    strings::acc_elapsed()
                } else {
                    strings::acc_total()
                };
                strings::accessibility_time(label, text)
            }
            WidgetId::Seek => strings::acc_seek().to_string(),
            WidgetId::Mute => if self.st.muted {
                strings::acc_unmute()
            } else {
                strings::acc_mute()
            }
            .to_string(),
            WidgetId::Volume => strings::acc_volume().to_string(),
            WidgetId::Subtitles => strings::acc_subtitles().to_string(),
            WidgetId::Cast => strings::text(strings::Key::AccCast).to_string(),
            WidgetId::Fullscreen => if self.win.fullscreen {
                strings::acc_windowed()
            } else {
                strings::acc_fullscreen()
            }
            .to_string(),
            WidgetId::OpenFile => strings::open_file().to_string(),
            WidgetId::Recent(_) => match &w.kind {
                Kind::Label { text, .. } => text.clone(),
                _ => String::new(),
            },
            WidgetId::Restore => strings::pip_restore().to_string(),
            WidgetId::Close => strings::pip_close().to_string(),
        }
    }

    pub(crate) fn bar_info(&self, id: WidgetId) -> Option<Info> {
        let ui = self.ui.as_ref()?;
        let w = if id.is_empty_state() {
            if !self.empty_visible() {
                return None;
            }
            ui.empty_widgets.iter().find(|w| w.id == id)?
        } else {
            ui.bar.widget(id)?
        };
        if !w.visible {
            return None;
        }
        let role = match &w.kind {
            Kind::Slider(_) => Role::Slider,
            Kind::Label { .. } if !w.clickable => Role::Text,
            _ => Role::Button,
        };
        let mut info = Info::new(self.bar_name(w), role, format!("{id:?}"));
        info.rect = self.screen_rect(self.bar_widget_rect_px(w));
        info.enabled = w.enabled;
        info.focusable = w.is_interactive();
        info.focused = self.focus == Some(id);
        info.offscreen = !id.is_empty_state() && !self.controls_visible;
        info.invoke = role == Role::Button;
        info.range = match id {
            WidgetId::Seek => Some(Range {
                value: self
                    .scrub
                    .unwrap_or(self.st.position)
                    .clamp(0.0, self.st.duration.max(0.0)),
                min: 0.0,
                max: self.st.duration.max(0.0),
                small: f64::from(self.settings.seek_step_secs),
                large: 60.0,
            }),
            WidgetId::Volume => Some(Range {
                value: if self.st.muted {
                    0.0
                } else {
                    self.st.volume.clamp(0.0, 100.0)
                },
                min: 0.0,
                max: 100.0,
                small: f64::from(self.settings.volume_step),
                large: 10.0,
            }),
            _ => None,
        };
        Some(info)
    }

    /// The orient: a button that resets the view, with the heading as its value.
    pub(crate) fn orient_info(&self) -> Option<Info> {
        let (heading, fov) = self.orient_state()?;
        let r = self.orient_rect_px()?;
        let mut info = Info::new(strings::reset_view(), Role::Button, "Orient");
        info.rect = self.screen_rect(r);
        info.offscreen = !self.controls_visible;
        info.invoke = true;
        info.value = Some(strings::heading(heading));
        info.help = Some(strings::compass_help(heading, fov));
        Some(info)
    }
}
