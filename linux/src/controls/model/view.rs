//! Filling the bar from a playback view.

use super::*;

impl Bar {
    /// Copies the playback view into the widgets. Returns true when anything visible changed.
    pub fn apply_view(&mut self, v: &BarView) -> bool {
        let before = self.widgets.clone();
        let dur = v.duration.max(0.0);
        let zeros = if dur > 0.0 {
            fmt_bar_time(dur)
                .chars()
                .map(|c| if c.is_ascii_digit() { '0' } else { c })
                .collect::<String>()
        } else {
            "0:00".to_string()
        };
        let next_elapsed_w = estimate_text_width(&zeros) + theme::BAR_TIME_PAD;
        let next_total_w = estimate_text_width(&if dur > 0.0 {
            i18n::remaining_time_text(&zeros)
        } else {
            "0:00".to_string()
        }) + theme::BAR_TIME_PAD;
        if self.cast != v.cast_available
            || self.motion != v.can_motion
            || self.pip_allowed != v.profile.pip
            || self.play_pause != v.profile.play_pause
            || self.timeline != v.profile.timeline
            || (self.elapsed_w - next_elapsed_w).abs() > 0.5
            || (self.total_w - next_total_w).abs() > 0.5
        {
            self.cast = v.cast_available;
            self.motion = v.can_motion;
            self.pip_allowed = v.profile.pip;
            self.play_pause = v.profile.play_pause;
            self.timeline = v.profile.timeline;
            self.elapsed_w = next_elapsed_w;
            self.total_w = next_total_w;
            self.relayout();
        }
        if self.view != *v {
            self.view = v.clone();
        }
        let frac = |t: f64| {
            if dur > 0.0 {
                (t / dur).clamp(0.0, 1.0) as f32
            } else {
                0.0
            }
        };
        let set = |bar: &mut Bar, id: WidgetId, f: &dyn Fn(&mut Widget)| {
            if let Some(w) = bar.widget_mut(id) {
                f(w);
            }
        };
        let (play_icon_s, icon_s) = if self.mode() == BarMode::Compact {
            (20.0, 18.0)
        } else {
            (theme::BAR_ICON_SIZE, theme::PANEL_ICON_SIZE)
        };
        set(self, WidgetId::Previous, &|w| {
            w.enabled = v.has_previous;
            w.kind = Kind::Icon {
                icon: Icon::SkipPrevious,
                size: icon_s,
            };
        });
        set(self, WidgetId::PlayPause, &|w| {
            w.enabled = v.has_media;
            w.kind = Kind::Icon {
                icon: if v.has_media && v.ended {
                    Icon::Replay
                } else if !v.has_media || v.paused {
                    Icon::PlayArrow
                } else {
                    Icon::Pause
                },
                size: play_icon_s,
            };
        });
        set(self, WidgetId::Next, &|w| {
            w.enabled = v.has_next;
            w.kind = Kind::Icon {
                icon: Icon::SkipNext,
                size: icon_s,
            };
        });
        let clickable_time = v.has_media && dur > 0.0;
        set(self, WidgetId::Elapsed, &|w| {
            w.enabled = v.has_media;
            w.clickable = clickable_time;
            w.kind = Kind::Label {
                text: fmt_bar_time(v.position),
                right_aligned: false,
            };
        });
        let total_text = if v.show_remaining && dur > 0.0 {
            i18n::remaining_time(dur - v.position)
        } else {
            fmt_bar_time(dur)
        };
        set(self, WidgetId::Total, &|w| {
            w.enabled = v.has_media;
            w.clickable = clickable_time;
            w.kind = Kind::Label {
                text: total_text.clone(),
                right_aligned: false,
            };
        });
        set(self, WidgetId::Seek, &|w| {
            w.enabled = v.has_media && dur > 0.0;
            if let Some(s) = w.slider_mut() {
                s.value = frac(v.position);
                s.buffered = frac(v.buffered).max(s.value);
                s.ticks = v.chapters.iter().map(|c| frac(*c)).collect();
                s.loop_points = match v.ab_loop {
                    AbLoop::Off => None,
                    AbLoop::Point(a) => Some((frac(a), None)),
                    AbLoop::Range(a, b) => Some((frac(a), Some(frac(b)))),
                };
            }
        });
        let silent = v.muted || v.volume <= 0.5;
        set(self, WidgetId::Mute, &|w| {
            w.kind = Kind::Icon {
                icon: if silent {
                    Icon::VolumeOff
                } else if v.volume < 50.0 {
                    Icon::VolumeDown
                } else {
                    Icon::VolumeUp
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Volume, &|w| {
            if let Some(s) = w.slider_mut() {
                let max = if v.casting {
                    f64::from(NORMAL_VOLUME)
                } else {
                    VOLUME_MAX
                };
                s.value = if v.muted {
                    0.0
                } else {
                    (v.volume / max).clamp(0.0, 1.0) as f32
                };
                // The tick is the 100 % mark: it splits the track into the normal and boost parts.
                s.ticks.clear();
                if !v.casting {
                    s.ticks.push(NORMAL_FRACTION);
                }
            }
        });
        set(self, WidgetId::Subtitles, &|w| {
            w.enabled = v.has_media && v.has_subtitles;
            w.active = v.has_subtitles && v.subtitles_on;
            w.kind = Kind::Icon {
                icon: if v.has_subtitles {
                    Icon::ClosedCaption
                } else {
                    Icon::ClosedCaptionDisabled
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Zoom, &|w| {
            w.enabled = v.has_media && v.profile.zoom_pan && !v.is_360;
            w.active = v.image_zoomed;
            w.kind = Kind::Icon {
                icon: if v.image_zoomed {
                    Icon::ZoomOut
                } else {
                    Icon::ZoomIn
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Rotate, &|w| {
            w.enabled = v.has_media && v.profile.rotate && !v.is_360 && !v.loading;
            w.kind = Kind::Icon {
                icon: Icon::RotateRight,
                size: icon_s,
            };
        });
        set(self, WidgetId::Motion, &|w| {
            w.enabled = v.has_media && v.can_motion;
            w.active = v.motion;
            w.kind = Kind::Icon {
                icon: Icon::MotionPhotosOn,
                size: icon_s,
            };
        });
        set(self, WidgetId::Slideshow, &|w| {
            w.enabled = v.has_media && v.profile.slideshow && (v.slideshow || v.can_slideshow);
            w.active = v.slideshow;
            w.kind = Kind::Icon {
                icon: Icon::Slideshow,
                size: icon_s,
            };
        });
        set(self, WidgetId::Info, &|w| {
            w.enabled = v.has_media && v.profile.image_pipeline;
            w.active = v.image_info_open;
            w.kind = Kind::Icon {
                icon: Icon::Info,
                size: icon_s,
            };
        });
        set(self, WidgetId::ResetView, &|w| {
            w.enabled = v.has_media && v.model.is_some();
            w.kind = Kind::Icon {
                icon: Icon::CenterFocusStrong,
                size: icon_s,
            };
        });
        set(self, WidgetId::Turntable, &|w| {
            w.enabled = v.has_media && v.model.is_some();
            w.active = v.model.is_some_and(|m| m.auto_rotate);
            w.kind = Kind::Icon {
                icon: Icon::Rotation3d,
                size: icon_s,
            };
        });
        set(self, WidgetId::Wireframe, &|w| {
            w.enabled = v.has_media && v.model.is_some();
            w.active = v.model.is_some_and(|m| m.wireframe);
            w.kind = Kind::Icon {
                icon: Icon::DeployedCode,
                size: icon_s,
            };
        });
        set(self, WidgetId::Settings, &|w| {
            w.enabled = v.has_media;
            w.active = v.gear_open;
        });
        set(self, WidgetId::Pip, &|w| {
            w.enabled = v.has_media && v.profile.pip;
        });
        set(self, WidgetId::Cast, &|w| {
            w.active = v.casting;
            w.kind = Kind::Icon {
                icon: if v.casting {
                    Icon::CastConnected
                } else {
                    Icon::Cast
                },
                size: icon_s,
            };
        });
        set(self, WidgetId::Fullscreen, &|w| {
            w.kind = Kind::Icon {
                icon: if v.fullscreen {
                    Icon::FullscreenExit
                } else {
                    Icon::Fullscreen
                },
                size: icon_s,
            };
        });
        before != self.widgets
    }
}
