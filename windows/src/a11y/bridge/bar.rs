//! UI Automation: the bottom bar and the orientation sphere.

use crate::a11y::events::Snapshot;
use crate::a11y::uia::{ElemId, Info, Range, Role};
use crate::app::App;
use crate::controls::bar::Playback;
use crate::draw::widgets::{Kind, Widget, WidgetId};
use crate::input::text_of;
use crate::platform::util::Rect;
use crate::strings;
use lanterna_core::controls::BarFacts;
use lanterna_core::input::Platform;

/// Whether the receiver sets the volume, so the speaker or the slider is off for a screen reader: the speaker still
/// works to turn a mute off. `passthrough` is false while a TV is cast to.
pub(crate) fn bar_locked(id: WidgetId, passthrough: bool, muted: bool) -> bool {
    match id {
        WidgetId::Volume => lanterna_core::volume_locked(passthrough, false),
        WidgetId::Mute => lanterna_core::mute_locked(passthrough, false, muted),
        _ => false,
    }
}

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

/// The seek bar's value as text, in whole seconds.
pub(crate) fn seek_value(position: f64, duration: f64) -> String {
    let clock = |secs: f64| lanterna_core::common::time_format::format_clock(secs.floor());
    let duration = duration.max(0.0);
    let position = position.clamp(0.0, duration);
    strings::seek_position_value(&clock(position), &clock(duration))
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

    fn bar_name(w: &Widget, facts: &BarFacts) -> String {
        if w.id == WidgetId::OpenFile {
            return strings::open_file().to_string();
        }
        let own = match &w.kind {
            Kind::Label { text, .. } => text.as_str(),
            Kind::TextButton { label } => label,
            _ => "",
        };
        match facts.name(w.id, Platform::Windows).map(text_of) {
            Some(name) if w.id.is_time() => strings::accessibility_time(name, own),
            Some(name) => name.to_string(),
            None => own.to_string(),
        }
    }

    pub(crate) fn bar_info(&self, id: WidgetId) -> Option<Info> {
        // An overlay is modal: the controls behind it are not exposed.
        if self.overlay_hides_bar() {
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
        let mut info = Info::new(
            Self::bar_name(w, &self.bar_facts(&playback)),
            role,
            format!("{id:?}"),
        );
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
        if id.is_toggle() {
            info.toggle = Some(w.active);
        }
        if bar_locked(id, self.passthrough_active(), playback.muted) {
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
        info.value = match id {
            WidgetId::Volume => info.range.as_ref().map(|r| format!("{:.0} %", r.value)),
            WidgetId::Seek => info.range.as_ref().map(|r| seek_value(r.value, r.max)),
            _ => None,
        };
        Some(info)
    }

    /// The orient: a button that resets the view, with the heading as its value.
    pub(crate) fn orient_info(&self) -> Option<Info> {
        if self.overlay_hides_bar() {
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
        let enabled = if bar_locked(id, ctx.passthrough, ctx.playback.muted) {
            false
        } else {
            w.enabled
        };
        let offscreen =
            (!id.is_empty_state() && !id.is_prompt() && !self.controls_visible) || collapsed_volume;
        let toggle = id.is_toggle().then_some(w.active);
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
            name: Self::bar_name(w, &ctx.facts),
            value,
            toggle,
            // The seek bar's text is read on demand: its range value already tells that it moves.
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
        if self.overlay_hides_bar() {
            return Vec::new();
        }
        let playback = self.playback_view();
        let ctx = SnapshotContext {
            playback: &playback,
            facts: self.bar_facts(&playback),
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
    facts: BarFacts,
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
