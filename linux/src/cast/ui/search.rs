//! Searching for TVs on the network, when and how often.

use super::*;

impl Inner {
    // ------------------------------------------------------------------ search

    pub(crate) fn schedule_cast_search(self: &Rc<Self>, after: Duration) {
        let weak = Rc::downgrade(self);
        let id =
            glib::timeout_add_local_once(after, move || alive(&weak, |i| i.on_cast_search_timer()));
        if let Some(old) = self.cast.borrow_mut().search_timer.replace(id) {
            old.remove();
        }
    }

    fn on_cast_search_timer(self: &Rc<Self>) {
        self.cast.borrow_mut().search_timer = None;
        self.schedule_cast_search(SEARCH_EVERY);
        if !self.cast_active() {
            self.search_for_tvs();
        }
    }

    fn search_for_tvs(self: &Rc<Self>) {
        if !self.controller.persists() || self.cast.borrow().closed {
            return;
        }
        let known = self.controller.settings().cast_known_tvs;
        let started = {
            let c = self.cast.borrow();
            cast::spawn_search(&self.cast_events, &c.searching, known)
        };
        if started {
            self.cast.borrow_mut().last_search = Some(Instant::now());
            self.refresh_cast_menu();
        }
    }

    /// The "Search again" entry.
    pub(crate) fn search_again(self: &Rc<Self>) {
        self.search_for_tvs();
    }

    /// A list of TVs is about to open: search again unless the last search is recent.
    pub(crate) fn search_before_menu(self: &Rc<Self>, from_button: bool) {
        if self.cast_active() {
            return;
        }
        let age = if from_button {
            BUTTON_SEARCH_AGE
        } else {
            MENU_SEARCH_AGE
        };
        if self
            .cast
            .borrow()
            .last_search
            .is_none_or(|t| t.elapsed() >= age)
        {
            self.search_for_tvs();
        }
    }

    pub(crate) fn cast_menu_state(&self) -> CastMenu {
        let c = self.cast.borrow();
        let mut devices: Vec<CastDeviceItem> = c
            .devices
            .iter()
            .map(|k| CastDeviceItem {
                id: k.id,
                name: k.device.name.clone(),
                model: k.device.model.clone(),
            })
            .collect();
        devices.sort_by_key(|d| d.name.to_lowercase());
        CastMenu {
            devices,
            casting: c.active.is_some(),
            searching: c.is_searching(),
        }
    }

    /// The entry that keeps the look of ASS subtitles: shown when the selected track is ASS/SSA and
    /// a TV is being cast to (or could be).
    pub(crate) fn sub_style_menu_state(&self) -> SubStyleMenu {
        let ass = self.controller.state().subtitle_track.is_some_and(|id| {
            self.controller.tracks().iter().any(|t| {
                t.kind == lanterna_core::TrackKind::Subtitle
                    && t.id == id
                    && matches!(t.codec.as_deref(), Some("ass" | "ssa"))
            })
        });
        let c = self.cast.borrow();
        SubStyleMenu {
            shown: ass && (c.active.is_some() || self.cast_available()),
            on: c.keep_sub_style,
            // Known once the first cast has probed the encoders; before that the cast itself falls back.
            no_encoder: c.encoders.get().is_some_and(|caps| !caps.h264)
                || c.burn_filter.get() == Some(&false),
        }
    }

    /// The choice is kept for the session; while casting the TV plays again from where it is.
    pub(crate) fn toggle_keep_sub_style(self: &Rc<Self>) {
        {
            let mut c = self.cast.borrow_mut();
            c.keep_sub_style = !c.keep_sub_style;
            log::info!(
                "cast: keep the subtitle style {}",
                if c.keep_sub_style { "on" } else { "off" }
            );
        }
        self.cast_tracks_changed();
    }

    /// The cast button was clicked (or activated from the keyboard): the list opens at it.
    pub(crate) fn cast_button_pressed(self: &Rc<Self>) {
        let bar = self.bar_rect();
        let Some(r) = self
            .layer
            .read(|m| m.bar.widget(WidgetId::Cast).map(|w| w.rect))
        else {
            return;
        };
        self.popup_cast_menu(gdk::Rectangle::new(
            (bar.x + r.x) as i32,
            (bar.y + r.y) as i32,
            r.w as i32,
            r.h as i32,
        ));
    }

    /// Rebuilds the menus that list the TVs (the context menu only when it is not open).
    pub(crate) fn refresh_cast_menus(self: &Rc<Self>) {
        self.refresh_cast_menu();
        if !self.s.borrow().popover_open {
            self.refresh_menu();
        }
    }

    // ------------------------------------------------------------------ status

    /// The permanent line over the video: "Casting to <TV> · state".
    pub(crate) fn cast_status_text(&self) -> String {
        match &self.cast.borrow().active {
            Some(a) => {
                let state = i18n::text(if a.leaving {
                    Key::CastStateWaiting
                } else {
                    cast::phase_key(a.machine.phase())
                });
                i18n::cast_status(&a.device.name, state)
            }
            None => String::new(),
        }
    }
}
