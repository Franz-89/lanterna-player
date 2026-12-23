//! UI Automation: the bottom bar and the orientation sphere.

use crate::a11y::events::Snapshot;
use crate::a11y::uia::{ElemId, Info, Range, Role};
use crate::app::App;
use crate::controls::bar::Playback;
use crate::draw::widgets::{Kind, Widget, WidgetId};
use crate::platform::util::Rect;
use crate::strings;

/// The volume slider as a screen reader sees it: muted reads as zero, and the range ends where
/// the player's limit does, so a volume above 100 is not reported as 100.
pub(crate) fn volume_range(playback: &Playback, casting: bool, step: f64) -> Range {
    let max = lanterna_core::volume_limit(casting);
    Range {
        value: if playback.muted {
            0.0
        } else {
            playback.volume.clamp(0.0, max)
        },
        min: 0.0,
        max,
        small: step,
        large: 10.0,
    }
}

impl App {
    /// The visible prompts, in reading order.
    pub(crate) fn prompt_ids(&self) -> Vec<WidgetId> {
        let Some(ui) = self.ui.as_ref() else {
            return Vec::new();
        };
        ui.prompts.visible().map(|p| p.button.id).collect()
    }

    fn bar_widget_rect_px(&self, w: &Widget) -> Rect {
        let Some(ui) = self.ui.as_ref() else {
            return w.rect;
        };
        let s = self.scale;
        if w.id.is_prompt() {
            return ui
                .prompts
                .widget_rect(w.id)
                .map_or(w.rect, |r| Rect::new(r.x * s, r.y * s, r.w * s, r.h * s));
        }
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

    fn bar_name(&self, w: &Widget, playback: &Playback) -> String {
        match w.id {
            WidgetId::PlayPause => if self.st.eof_reached && !self.cast_active() {
                strings::acc_replay()
            } else if playback.paused {
                strings::acc_play()
            } else {
                strings::acc_pause()
            }
            .to_string(),
            WidgetId::Previous => strings::acc_previous().to_string(),
            WidgetId::Next => strings::acc_next().to_string(),
            WidgetId::Elapsed => {
                let text = match &w.kind {
                    Kind::Label { text, .. } => text.as_str(),
                    _ => "",
                };
                strings::accessibility_time(strings::acc_elapsed(), text)
            }
            WidgetId::Total => {
                let text = match &w.kind {
                    Kind::Label { text, .. } => text.as_str(),
                    _ => "",
                };
                strings::accessibility_time(strings::acc_total(), text)
            }
            WidgetId::Seek => strings::acc_seek().to_string(),
            WidgetId::Mute => if playback.muted {
                strings::acc_unmute()
            } else {
                strings::acc_mute()
            }
            .to_string(),
            WidgetId::Volume => strings::acc_volume().to_string(),
            WidgetId::Subtitles if !w.enabled => strings::subtitles_unavailable().to_string(),
            WidgetId::Subtitles => strings::acc_subtitles().to_string(),
            WidgetId::Zoom => strings::text(if w.active {
                strings::Key::ZoomFit
            } else {
                strings::Key::ZoomActual
            })
            .to_string(),
            WidgetId::Rotate => strings::text(strings::Key::RotateClockwise).to_string(),
            WidgetId::Motion => strings::text(if w.active {
                strings::Key::MotionStop
            } else {
                strings::Key::MotionPlay
            })
            .to_string(),
            WidgetId::Slideshow => strings::text(strings::Key::Slideshow).to_string(),
            WidgetId::Info => strings::text(strings::Key::ImageInfo).to_string(),
            WidgetId::ResetView => strings::reset_view().to_string(),
            WidgetId::Turntable => strings::text(strings::Key::ModelAutoRotate).to_string(),
            WidgetId::Wireframe => strings::text(strings::Key::ModelWireframe).to_string(),
            WidgetId::Settings => strings::settings_title().to_string(),
            WidgetId::Pip => strings::picture_in_picture().to_string(),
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
            WidgetId::Skip | WidgetId::NextPlay => match &w.kind {
                Kind::TextButton { label } => (*label).to_string(),
                _ => String::new(),
            },
        }
    }

    pub(crate) fn bar_info(&self, id: WidgetId) -> Option<Info> {
        // An overlay is modal: the controls behind it are not exposed.
        if self.settings_open {
            return None;
        }
        let ui = self.ui.as_ref()?;
        let w = if id.is_prompt() {
            ui.prompts.widget(id)?
        } else if id.is_empty_state() {
            if !self.empty_visible() {
                return None;
            }
            ui.empty_widgets.iter().find(|w| w.id == id)?
        } else {
            ui.bar.widget(id)?
        };
        let collapsed_volume = id == WidgetId::Volume
            && !w.visible
            && ui.bar.widget(WidgetId::Mute).is_some_and(|m| m.visible);
        if !w.visible && !collapsed_volume {
            return None;
        }
        let rect_widget = if collapsed_volume {
            ui.bar.widget(WidgetId::Mute)?
        } else {
            w
        };
        let role = match &w.kind {
            Kind::Slider(_) => Role::Slider,
            Kind::Label { .. } if !w.clickable => Role::Text,
            _ => Role::Button,
        };
        let playback = self.playback_view();
        let mut info = Info::new(self.bar_name(w, &playback), role, format!("{id:?}"));
        info.rect = self.screen_rect(self.bar_widget_rect_px(rect_widget));
        info.enabled = w.enabled;
        info.focusable = w.is_interactive();
        info.focused = self.focus == Some(id);
        info.offscreen =
            (!id.is_empty_state() && !id.is_prompt() && !self.controls_visible) || collapsed_volume;
        info.invoke = role == Role::Button;
        if id.is_prompt() {
            info.help = ui.prompts.description(id).map(str::to_owned);
        }
        if matches!(
            id,
            WidgetId::Subtitles
                | WidgetId::Slideshow
                | WidgetId::Info
                | WidgetId::Motion
                | WidgetId::Turntable
                | WidgetId::Wireframe
        ) {
            info.toggle = Some(w.active);
        }
        if matches!(id, WidgetId::Volume | WidgetId::Mute) && self.passthrough_active() {
            info.enabled = false;
            info.help = Some(strings::text(strings::Key::VolumePassthrough).into());
        }
        info.range = match id {
            WidgetId::Seek => Some(Range {
                value: playback.position.clamp(0.0, playback.duration.max(0.0)),
                min: 0.0,
                max: playback.duration.max(0.0),
                small: f64::from(self.settings.seek_step_secs),
                large: 60.0,
            }),
            WidgetId::Volume => Some(volume_range(
                &playback,
                self.cast_active(),
                f64::from(self.settings.volume_step),
            )),
            _ => None,
        };
        if id == WidgetId::Volume {
            info.value = info.range.as_ref().map(|r| format!("{:.0} %", r.value));
        }
        Some(info)
    }

    /// The orient: a button that resets the view, with the heading as its value.
    pub(crate) fn orient_info(&self) -> Option<Info> {
        if self.settings_open {
            return None;
        }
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

    fn bar_widget_snapshot(
        &self,
        id: WidgetId,
        w: &Widget,
        collapsed_volume: bool,
        ctx: &SnapshotContext<'_>,
    ) -> Snapshot {
        let enabled = if matches!(id, WidgetId::Volume | WidgetId::Mute) && ctx.passthrough {
            false
        } else {
            w.enabled
        };
        let offscreen =
            (!id.is_empty_state() && !id.is_prompt() && !self.controls_visible) || collapsed_volume;
        let toggle = matches!(
            id,
            WidgetId::Subtitles
                | WidgetId::Slideshow
                | WidgetId::Info
                | WidgetId::Motion
                | WidgetId::Turntable
                | WidgetId::Wireframe
        )
        .then_some(w.active);
        let value = match id {
            WidgetId::Seek => Some(
                ctx.playback
                    .position
                    .clamp(0.0, ctx.playback.duration.max(0.0)),
            ),
            WidgetId::Volume => {
                Some(volume_range(ctx.playback, ctx.casting, ctx.volume_step).value)
            }
            _ => None,
        };
        Snapshot {
            id: ElemId::Bar(id),
            name: self.bar_name(w, ctx.playback),
            value,
            toggle,
            text_value: if id == WidgetId::Volume {
                value.map(|v| format!("{v:.0} %"))
            } else {
                None
            },
            selected: None,
            expanded: None,
            enabled,
            offscreen,
        }
    }

    /// Snapshots only child ids and diffed properties for root bar/audio/orient/prompt/empty
    /// elements, skipping `ClientToScreen` and full `Info` construction.
    pub(crate) fn bar_snapshots(&self) -> Vec<Snapshot> {
        if self.settings_open {
            return Vec::new();
        }
        let playback = self.playback_view();
        let ctx = SnapshotContext {
            playback: &playback,
            passthrough: self.passthrough_active(),
            casting: self.cast_active(),
            volume_step: f64::from(self.settings.volume_step),
        };
        let mut out = Vec::new();
        if self.has_media
            && let Some(ui) = self.ui.as_ref()
        {
            if self.win.is_compact() {
                for (details, id) in [(false, ElemId::AudioTitle), (true, ElemId::AudioDetails)] {
                    if let Some((text, _)) = ui.audio_label(details) {
                        out.push(Snapshot {
                            id,
                            name: text.to_string(),
                            value: None,
                            toggle: None,
                            text_value: None,
                            selected: None,
                            expanded: None,
                            enabled: true,
                            offscreen: false,
                        });
                    }
                }
            }
            for wid in ui.bar.a11y_order() {
                if let Some(w) = ui.bar.widget(wid) {
                    let collapsed_volume = wid == WidgetId::Volume
                        && !w.visible
                        && ui.bar.widget(WidgetId::Mute).is_some_and(|m| m.visible);
                    if w.visible || collapsed_volume {
                        out.push(self.bar_widget_snapshot(wid, w, collapsed_volume, &ctx));
                    }
                }
            }
        }
        if self.orient_state().is_some() {
            out.push(Snapshot {
                id: ElemId::Orient,
                name: strings::reset_view().to_string(),
                value: None,
                toggle: None,
                text_value: None,
                selected: None,
                expanded: None,
                enabled: true,
                offscreen: !self.controls_visible,
            });
        }
        if let Some(ui) = self.ui.as_ref() {
            for wid in self.prompt_ids() {
                if let Some(w) = ui.prompts.widget(wid) {
                    out.push(self.bar_widget_snapshot(wid, w, false, &ctx));
                }
            }
            if self.empty_visible() {
                for w in ui.empty_widgets.iter().filter(|w| w.visible) {
                    out.push(self.bar_widget_snapshot(w.id, w, false, &ctx));
                }
            }
        }
        out
    }
}

struct SnapshotContext<'a> {
    playback: &'a Playback,
    passthrough: bool,
    casting: bool,
    volume_step: f64,
}

#[cfg(test)]
mod volume_tests {
    use super::*;

    fn playback(volume: f64, muted: bool) -> Playback {
        Playback {
            position: 0.0,
            duration: 0.0,
            paused: false,
            volume,
            muted,
        }
    }

    #[test]
    fn volume_above_100_is_reported_as_it_is() {
        let r = volume_range(&playback(120.0, false), false, 5.0);
        assert_eq!((r.value, r.max), (120.0, 130.0));
    }

    #[test]
    fn muted_reads_as_zero() {
        assert_eq!(volume_range(&playback(80.0, true), false, 5.0).value, 0.0);
    }

    #[test]
    fn the_tv_volume_stops_at_100() {
        let r = volume_range(&playback(120.0, false), true, 5.0);
        assert_eq!((r.value, r.max), (100.0, 100.0));
    }
}
