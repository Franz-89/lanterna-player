//! Filling the bar from a playback view.

use super::*;

impl Bar {
    /// Copies the playback view into the widgets. Returns true when anything visible changed.
    pub fn apply_view(&mut self, v: &BarView) -> bool {
        let before = self.widgets.clone();
        let dur = v.duration.max(0.0);
        // The font is only known when the bar is drawn: the widths of the times are estimated.
        let (elapsed, total) = widest_times(dur, &text_of);
        let elapsed_w = time_width(rough_time_width(&elapsed));
        let total_w = time_width(rough_time_width(&total));
        let resized = (self.params.elapsed_w - elapsed_w).abs() > 0.5
            || (self.params.total_w - total_w).abs() > 0.5;
        if resized {
            self.params.elapsed_w = elapsed_w;
            self.params.total_w = total_w;
        }
        if self.view != *v {
            self.view = v.clone();
        }
        if resized || self.wanted_params() != self.params {
            self.relayout();
        }
        let frac = |t: f64| {
            if dur > 0.0 {
                (t / dur).clamp(0.0, 1.0) as f32
            } else {
                0.0
            }
        };
        let (play_icon_s, icon_s) = self.mode().icon_sizes();
        for w in &mut self.widgets {
            w.enabled = v.facts.enabled(w.id);
            w.active = v.facts.active(w.id);
            w.clickable = w.id.is_time() && v.facts.usable(w.id);
            match &mut w.kind {
                Kind::Icon { icon, size } => {
                    *icon = shown_icon(w.id, v).unwrap_or(*icon);
                    *size = if w.id == WidgetId::PlayPause {
                        play_icon_s
                    } else {
                        icon_s
                    };
                }
                Kind::Label { text, .. } if w.id == WidgetId::Elapsed => {
                    *text = fmt_bar_time(v.position);
                }
                Kind::Label { text, .. } => {
                    *text = if v.facts.show_remaining && dur > 0.0 {
                        i18n::remaining_time(dur - v.position)
                    } else {
                        fmt_bar_time(dur)
                    };
                }
                Kind::Slider(s) if w.id == WidgetId::Seek => {
                    s.value = frac(v.position);
                    s.buffered = frac(v.buffered).max(s.value);
                    s.ticks = v.chapters.iter().map(|c| frac(*c)).collect();
                    s.loop_points = match v.ab_loop {
                        AbLoop::Off => None,
                        AbLoop::Point(a) => Some((frac(a), None)),
                        AbLoop::Range(a, b) => Some((frac(a), Some(frac(b)))),
                    };
                }
                Kind::Slider(s) => {
                    let limit = lanterna_core::volume_limit(v.facts.casting);
                    s.value = if v.facts.muted {
                        0.0
                    } else {
                        (v.volume / limit).clamp(0.0, 1.0) as f32
                    };
                    // The tick is the 100 % mark: it splits the track into the normal and boost parts.
                    s.ticks.clear();
                    if !v.facts.casting {
                        s.ticks.push(NORMAL_FRACTION);
                    }
                }
                Kind::Prompt(_) => {}
            }
        }
        before != self.widgets
    }
}

/// The icon of a button whose icon tells a state; `None` for the ones that never change.
fn shown_icon(id: WidgetId, v: &BarView) -> Option<Icon> {
    let f = &v.facts;
    let either = |on: bool, then: Icon, or: Icon| if on { then } else { or };
    Some(match id {
        WidgetId::PlayPause if f.has_media && f.ended => Icon::Replay,
        WidgetId::PlayPause => either(!f.has_media || f.paused, Icon::PlayArrow, Icon::Pause),
        WidgetId::Mute if f.muted || v.volume <= 0.5 => Icon::VolumeOff,
        WidgetId::Mute => either(v.volume < 50.0, Icon::VolumeDown, Icon::VolumeUp),
        WidgetId::Subtitles => either(
            f.has_subtitles,
            Icon::ClosedCaption,
            Icon::ClosedCaptionDisabled,
        ),
        WidgetId::Zoom => either(f.image_zoomed, Icon::ZoomOut, Icon::ZoomIn),
        WidgetId::Cast => either(f.casting, Icon::CastConnected, Icon::Cast),
        WidgetId::Fullscreen => either(f.fullscreen, Icon::FullscreenExit, Icon::Fullscreen),
        _ => return None,
    })
}
