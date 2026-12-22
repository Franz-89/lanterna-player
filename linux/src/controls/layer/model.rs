//! What the layer shows: the tooltip, the audio view and the model the controller fills in.

use super::*;

/// The seek tooltip: the time (and chapter) under the pointer, with a picture of that moment.
#[derive(Clone)]
pub struct Tooltip {
    /// The hovered time.
    pub text: String,
    /// The chapter at that time: its title, or "Chapter N" when the file names it generically.
    pub chapter: Option<String>,
    /// Pointer x in layer coordinates.
    pub anchor_x: f32,
    /// Room for a picture is reserved.
    pub with_thumb: bool,
    /// The picture, or None while it is still being made (a placeholder is drawn).
    pub thumb: Option<gdk::Texture>,
    /// Width over height of the picture.
    pub aspect: f32,
}

/// What an audio file adds to the window: the cover and the texts, and (in the compact window)
/// where the content starts below the header bar.
#[derive(Clone, Default)]
pub struct AudioView {
    /// The small player window; false in full screen.
    pub compact: bool,
    /// Height of the header bar above the content in the compact window (0 in full screen).
    pub top: f32,
    pub title: String,
    /// "Artist · Album", or whichever exists; empty when neither does.
    pub details: String,
    /// The cover, or None for the lantern.
    pub cover: Option<gdk::Texture>,
}

impl AudioView {
    /// The geometry of the cover and texts within a layer `w` x `h`.
    pub fn geometry(&self, w: f32, h: f32) -> layout::AudioGeometry {
        layout::audio_geometry(
            w,
            (h - self.top).max(0.0),
            self.compact,
            !self.details.is_empty(),
        )
    }

    /// Where the block of the cover and texts is, in layer coordinates.
    pub fn origin(&self, g: &layout::AudioGeometry) -> (f32, f32) {
        (g.bounds.x, g.bounds.y + self.top)
    }
}

/// Everything the layer draws. Written by the coordinator, read by `snapshot`.
pub struct Model {
    pub bar: Bar,
    /// Opacity of the shade and the bar: 0 hidden, 1 shown. The header bar fades with it.
    pub controls_t: f32,
    /// The controls are meant to exist at all (a file is loaded).
    pub wanted: bool,
    /// The header bar is on screen, so the OSD sits below it.
    pub header_visible: bool,
    /// The empty state is on screen (no file), so the OSD sits above the lantern.
    pub empty: bool,
    /// How many files Continue watching has (the rows that fit in the window are shown).
    pub recent_count: usize,
    pub osd_text: String,
    /// How serious the message is: the icon beside it.
    pub osd_severity: Severity,
    pub osd_alpha: f32,
    /// The permanent line while casting ("Casting to <TV> \u{b7} state"); empty otherwise.
    pub status: String,
    /// Progress of the centre glyph, 0 just pressed, 1 gone.
    pub glyph_progress: f32,
    /// What the glyph shows (the pause icon while playing, the play icon while paused).
    pub glyph_playing: bool,
    pub focused: Option<WidgetId>,
    pub tooltip: Option<Tooltip>,
    /// The panel in the side slot (settings or about) and how far it has slid in: 0 gone, 1 shown.
    pub panel: Option<Panel>,
    /// The panel is open (it may still be sliding in); false while it slides out.
    pub panel_open: bool,
    pub panel_t: f32,
    /// Height of the header bar while it is on screen: the panel starts below it.
    pub panel_top: f32,
    /// Picture-in-Picture: the bar is the compact one.
    pub pip: bool,
    /// The 360 orientation sphere while the video is a sphere; `None` for a flat video.
    pub orient: Option<OrientView>,
    /// The pointer is over the orientation sphere.
    pub orient_hot: bool,
    /// The subtitle text drawn by the layer while a 360 video plays (mpv's own would be projected
    /// onto the sphere); empty otherwise.
    pub subtitle: String,
    /// An audio file is open: its cover and texts are drawn, and the compact window has its own bar.
    pub audio: Option<AudioView>,
    /// The "translating subtitles" indicator, while an automatic translation is awaited.
    pub working: Option<Working>,
}

/// The indicator of the automatic translation: its text and where it is in its fade and turn.
pub struct Working {
    pub(crate) text: String,
    pub(crate) shown_at: Instant,
    pub(crate) frame_at: Instant,
    pub(crate) fade_in_at: Instant,
    pub(crate) fade_out_at: Option<Instant>,
}

impl Working {
    pub fn opacity(&self) -> f32 {
        let progress = |start: Instant| {
            (self.frame_at.saturating_duration_since(start).as_secs_f32()
                / theme::WORKING_FADE.as_secs_f32())
            .min(1.0)
        };
        self.fade_out_at
            .map_or(1.0, |at| 1.0 - progress(at))
            .min(progress(self.fade_in_at))
    }

    fn expired(&self, now: Instant) -> bool {
        self.fade_out_at
            .is_some_and(|at| now >= at + theme::WORKING_FADE)
    }
}

impl Model {
    /// Sets the translation indicator, allowing a brief hold and fade when cleared. True when
    /// something changed that needs a redraw.
    pub fn set_working(&mut self, text: Option<&str>) -> bool {
        let now = Instant::now();
        if self.working.as_ref().is_some_and(|w| w.expired(now)) {
            self.working = None;
            if text.is_none() {
                return true;
            }
        }
        match (&mut self.working, text) {
            (None, None) => false,
            (None, Some(text)) => {
                self.working = Some(Working {
                    text: text.into(),
                    shown_at: now,
                    frame_at: now,
                    fade_in_at: now,
                    fade_out_at: None,
                });
                true
            }
            (Some(w), Some(text)) => {
                let changed = w.text != text || w.fade_out_at.is_some();
                if w.fade_out_at.is_some_and(|at| w.frame_at >= at) {
                    w.fade_in_at = w.frame_at - theme::WORKING_FADE.mul_f32(w.opacity());
                }
                w.fade_out_at = None;
                if w.text != text {
                    text.clone_into(&mut w.text);
                }
                changed
            }
            (Some(w), None) => {
                if w.fade_out_at.is_some() {
                    return false;
                }
                w.fade_out_at = Some(now.max(w.fade_in_at + theme::WORKING_MIN_SHOW));
                true
            }
        }
    }

    /// The next frame of the indicator.
    pub fn tick_working(&mut self) {
        if let Some(w) = &mut self.working {
            w.frame_at = Instant::now();
        }
    }

    /// The indicator is on and there is room for it.
    pub fn working_visible(&self, w: f32, h: f32) -> bool {
        self.working.is_some() && self.working_area(w, h).is_some()
    }

    /// The strip the indicator sits in: above the subtitles, at the bottom centre, below the
    /// message line, and not in the compact windows, the audio window or the empty state.
    pub(crate) fn working_area(&self, w: f32, h: f32) -> Option<Rect> {
        if self.empty || self.audio.is_some() || self.pip || !self.wanted {
            return None;
        }
        let width = w - 2.0 * theme::SUBTITLE_BAR_GAP;
        let inset = if self.controls_t > 0.0 {
            layout::bar_strip(false)
        } else {
            theme::SUBTITLE_BAR_GAP
        };
        let y = h - inset - theme::WORKING_SUBTITLE_CLEARANCE - theme::WORKING_H;
        let top = osd_top(self, w, h) + theme::OSD_PILL_H + theme::SUBTITLE_BAR_GAP;
        (width >= theme::WORKING_MIN_W && y >= top)
            .then(|| Rect::new(theme::SUBTITLE_BAR_GAP, y, width, theme::WORKING_H))
    }

    /// The compact audio window is on screen.
    pub fn audio_compact(&self) -> bool {
        self.audio.as_ref().is_some_and(|a| a.compact)
    }

    /// The bar the window has room for, and that room: below the header in the compact audio window.
    fn bar_room(&self, w: f32, h: f32) -> (BarMode, BarSpace) {
        let compact = self.audio.as_ref().filter(|a| a.compact);
        let mode = match self.bar.mode() {
            _ if compact.is_some() => BarMode::Compact,
            _ if self.pip => BarMode::Pip,
            // The big layout of an audio file has the normal bar.
            BarMode::Compact => BarMode::Timeline,
            mode => mode,
        };
        let space = BarSpace {
            window_w: w,
            window_h: (h - compact.map_or(0.0, |a| a.top)).max(0.0),
            free_w: self.content_width(w),
        };
        (mode, space)
    }

    /// The bar in layer coordinates, without the slide of its fade.
    pub fn bar_rect(&self, w: f32, h: f32) -> Rect {
        let (mode, space) = self.bar_room(w, h);
        let room = space.bar_width(mode);
        // The picture bar without a timeline and the model bar are only as wide as their controls.
        let width = if matches!(mode, BarMode::Picture | BarMode::Model) {
            self.bar.width().min(room)
        } else {
            room
        };
        let bar = space.place(width, mode, 1.0);
        Rect {
            y: bar.y + (h - space.window_h),
            ..bar
        }
    }

    /// Width of the room the bar, tooltip and feedback keep to: the side panel overlays the
    /// compact audio window instead of narrowing it.
    pub fn content_width(&self, w: f32) -> f32 {
        if self.audio_compact() {
            w
        } else {
            layout::content_width(w, self.reserve_t())
        }
    }

    /// How far the side panel has pushed the video area aside: the wide shortcuts panel and the
    /// floating gear panel cover the picture instead of squeezing it.
    pub fn reserve_t(&self) -> f32 {
        if matches!(self.panel, Some(Panel::Shortcuts(_) | Panel::Gear(_))) {
            0.0
        } else {
            self.panel_t
        }
    }

    /// Width of the side panel in the current window.
    pub fn panel_width(&self, w: f32) -> f32 {
        self.panel
            .as_ref()
            .map_or(theme::SETTINGS_W, |p| p.width_for(w))
    }

    /// The panel in layer coordinates when fully shown: a side panel on the right edge, the gear
    /// panel above the bar's right end.
    pub fn panel_rect(&self, w: f32, h: f32) -> Rect {
        match &self.panel {
            Some(Panel::Gear(g)) => {
                layout::gear_rect(w, self.bar_rect(w, h), self.panel_top, g.height())
            }
            _ => layout::panel_rect(w, h, self.panel_top, self.panel_width(w)),
        }
    }

    /// The tallest the panel may be in a `w` x `h` layer.
    fn panel_room(&self, w: f32, h: f32) -> f32 {
        match &self.panel {
            Some(Panel::Gear(_)) => {
                layout::gear_max_height(h, self.bar_rect(w, h).y, self.panel_top)
            }
            _ => layout::panel_rect(w, h, self.panel_top, self.panel_width(w)).h,
        }
    }

    /// Brings what depends on the layer's size and on the side panel back in line: the width of
    /// the bar and the height of the panel.
    pub fn sync_geometry(&mut self, w: f32, h: f32) {
        let (mode, space) = self.bar_room(w, h);
        let bar_w = space.bar_width(mode);
        if self.bar.max_width() != bar_w {
            self.bar.set_width(bar_w);
        }
        let height = self.panel_room(w, h);
        if let Some(panel) = self.panel.as_mut() {
            panel.set_size(w, height);
        }
    }
}

impl Default for Model {
    fn default() -> Model {
        Model {
            bar: Bar::new(),
            controls_t: 0.0,
            wanted: false,
            header_visible: true,
            empty: true,
            recent_count: 0,
            osd_text: String::new(),
            osd_severity: Severity::Info,
            osd_alpha: 0.0,
            status: String::new(),
            glyph_progress: 1.0,
            glyph_playing: false,
            focused: None,
            tooltip: None,
            panel: None,
            panel_open: false,
            panel_t: 0.0,
            panel_top: 0.0,
            pip: false,
            orient: None,
            orient_hot: false,
            subtitle: String::new(),
            audio: None,
            working: None,
        }
    }
}
