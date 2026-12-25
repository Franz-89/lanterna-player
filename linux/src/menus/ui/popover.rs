//! The popover menus: watching them open, relabelling and refreshing them, the cast menu and the keyboard route.

use super::*;
use crate::empty_state::recent::recent_name;

impl Inner {
    /// Clears a focus that GTK puts into a closed popover at any later moment (a dialog gives the
    /// focus back to where it was when it opened, which may be a row of the menu).
    pub(crate) fn guard_focus(&self) {
        self.window.connect_focus_widget_notify(|window| {
            let window = window.clone();
            // Not from the notification: GTK is still moving the focus.
            glib::idle_add_local_once(move || drop_hidden_focus(&window));
        });
    }

    /// The title-bar button itself has the focus, not its menu.
    fn menu_button_focused(&self) -> bool {
        let Some(menus) = self.menus.get() else {
            return false;
        };
        gtk::prelude::RootExt::focus(&self.window).is_some_and(|w| {
            w.is_ancestor(&menus.button) && w.ancestor(gtk::Popover::static_type()).is_none()
        })
    }

    /// GTK moves the focus to the first control of the window, the title-bar menu button, after the
    /// first paint that follows a closed context menu: Space and Enter would press it, and Esc
    /// leaves a ring on it. It is taken off again, unless the button had it before the menu.
    fn leave_menu_button(&self) {
        if self.menu_button_focused() && self.menus.get().is_some_and(|m| !m.button_had_focus.get())
        {
            gtk::prelude::GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
        }
    }

    /// The controls stay and the keys belong to the menu while a popover is open.
    pub(crate) fn watch_popover(self: &Rc<Self>, popover: &gtk::Popover) {
        let weak = Rc::downgrade(self);
        popover.connect_map({
            let weak = weak.clone();
            move |_| {
                alive(&weak, |i| {
                    i.s.borrow_mut().popover_open = true;
                    i.activity();
                })
            }
        });
        // Unmapped without being closed (fullscreen, the window going away): the flag must not stick.
        popover.connect_unmap({
            let weak = weak.clone();
            move |popover| {
                alive(&weak, |i| {
                    i.s.borrow_mut().popover_open = false;
                    i.schedule_idle();
                });
                give_keys_back(popover, weak.clone());
            }
        });
        popover.connect_closed(move |popover| {
            alive(&weak, |i| {
                i.s.borrow_mut().popover_open = false;
                // The idle countdown starts again from here.
                i.activity();
            });
            give_keys_back(popover, weak.clone());
        });
    }

    /// Applies the interface language to the menu button and rebuilds the menu texts.
    pub(crate) fn relabel_menus(self: &Rc<Self>) {
        let Some(menus) = self.menus.get() else {
            return;
        };
        menus.button.set_tooltip_text(Some(i18n::menu_button()));
        menus
            .button
            .update_property(&[gtk::accessible::Property::Label(i18n::menu_button())]);
        self.refresh_menu();
    }

    /// [`Inner::refresh_menu`] for a menu about to open: the one place the model is built. The
    /// list of recent files and the output devices are read again each time a menu opens; the
    /// answers come back through the controller, so this menu shows the lists of the last read
    /// and the next one the new ones.
    pub(crate) fn refresh_menu_now(self: &Rc<Self>) {
        self.controller.refresh_recent();
        self.controller.refresh_audio_devices();
        self.refresh_menu();
    }

    /// What decides which entries can be used.
    fn menu_facts(&self) -> MenuFacts {
        let st = self.controller.state();
        let audio_count = self
            .controller
            .tracks()
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .count();
        let s = self.s.borrow();
        MenuFacts {
            has_media: s.wanted,
            loading: s.loading > 0,
            profile: self.profile(),
            is_360: self.is_360(),
            can_level: s.projection.can_level(),
            pip: crate::pip::is_pip(),
            casting: self.cast_active(),
            transcript_open: crate::audio_mode::audio_panel_open(),
            address: self.playing_address(),
            playlist_count: s.folder.map_or(0, |(_, count)| count),
            has_previous: self.can_step_file(false),
            has_next: self.can_step_file(true),
            slideshow: st.slideshow,
            can_motion: self.motion_offered(),
            model: self
                .controller
                .player()
                .and_then(|player| player.model_state()),
            can_repeat_ab: self.can_repeat_ab(),
            chapter_count: s.chapters.len(),
            audio_count,
            passthrough: self.passthrough_active(),
            muted: st.muted,
            convert: lanterna_core::convert::available(),
        }
    }

    /// The part of the state the gear panel shows; it is read each time what the panel shows changes.
    pub(crate) fn gear_menu_state(self: &Rc<Self>) -> MenuState {
        let st = self.controller.state();
        let tracks = self.controller.tracks();
        let of = |kind: TrackKind| -> Vec<TrackItem> {
            tracks
                .iter()
                .filter(|t| t.kind == kind)
                .map(|t| TrackItem {
                    id: t.id,
                    label: i18n::track_label(t.title.as_deref(), t.lang.as_deref(), t.id),
                })
                .collect()
        };
        // While casting the chapter is the one the TV is in.
        let position = self
            .cast_bar_overrides()
            .map_or(st.position, |tv| tv.position);
        MenuState {
            facts: self.menu_facts(),
            audio: of(TrackKind::Audio),
            audio_current: st.audio_track,
            subtitles: of(TrackKind::Subtitle),
            subtitle_current: st.subtitle_track,
            secondary: self.secondary_menu_state(),
            speed: st.speed,
            projection: self.s.borrow().proj_choice,
            rotation: self
                .controller
                .file_preferences()
                .rotation
                .unwrap_or_default(),
            slideshow_interval_secs: self.controller.settings().slideshow_interval_secs,
            sleep: self.sleep_menu_state(),
            chapters: self.menu_chapters(),
            chapter_current: self.gear_chapter(position),
            ..MenuState::default()
        }
    }

    fn menu_state(self: &Rc<Self>) -> MenuState {
        let st = self.controller.state();
        let settings = self.controller.settings();
        let prefs = self.controller.file_preferences();
        let (aspect, ab_loop, shuffled, fill_screen) = {
            let s = self.s.borrow();
            (s.aspect, s.ab_loop, s.shuffled, s.fill_screen)
        };
        MenuState {
            audio_delay: prefs.audio_delay.unwrap_or_default(),
            audio_devices: self
                .controller
                .audio_devices()
                .iter()
                .map(|(name, description)| AudioDevice {
                    name: name.clone(),
                    description: description.clone(),
                })
                .collect(),
            audio_device: settings.audio_device.clone().filter(|name| name != "auto"),
            clearer_dialogue: settings.clearer_dialogue,
            subtitle_delay: prefs.sub_delay.unwrap_or_default(),
            subtitle_size: settings.subtitle_scale,
            subtitle_background: settings.subtitle_background,
            subtitle_sync: self.subtitle_sync_menu_state(),
            sub_style: self.sub_style_menu_state(),
            speech: self.speech_menu_state(),
            translate: self.translate_menu_state(),
            repeat: self.controller.repeat(),
            ab_loop,
            shuffled,
            intro: self.intro_menu_state(),
            remote_on: self.phone_remote_on(),
            motion: st.motion,
            image_view: self.image_view_state(),
            aspect,
            fill_screen,
            log_colors: self.controller.log_colors(),
            level_horizon: settings.level_horizon,
            cast: self.cast_menu_state(),
            recent: self
                .controller
                .recent_entries()
                .into_iter()
                .map(|e| RecentItem {
                    title: recent_name(&e.path),
                    path: e.path,
                })
                .collect(),
            remember_recent: settings.remember_recent,
            ..self.gear_menu_state()
        }
    }

    /// Rebuilds the model from the player, and the states of the radio actions with it.
    pub(crate) fn refresh_menu(self: &Rc<Self>) {
        let Some(menus) = self.menus.get() else {
            return;
        };
        let state = self.menu_state();
        let entries = menus::build(&state);
        // A new model each time: GTK keeps the pages of the submenus it has built when items are
        // removed, and complains about duplicate pages when the same ones are added back.
        let model = fill(&entries);
        menus.context.set_menu_model(Some(&model));
        menus.button.set_menu_model(Some(&model));
        let set = |name: &str, state: glib::Variant| {
            if let Some(action) = menus
                .actions
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_state(&state);
            }
        };
        set("audio", NONE_I64.to_variant());
        set("secondary-subtitle", NONE_I64.to_variant());
        set("subtitle", NONE_I64.to_variant());
        set("speed", (-1.0f64).to_variant());
        set("aspect", String::new().to_variant());
        set("projection", String::new().to_variant());
        set("sub-size", String::new().to_variant());
        set("repeat", String::new().to_variant());
        set("sleep-setting", String::new().to_variant());
        set("sleep-action", String::new().to_variant());
        set("audio-device", NO_DEVICE.to_variant());
        set("spoken-language", NO_DEVICE.to_variant());
        set("transcript-language", String::new().to_variant());
        set("rotate", NONE_I64.to_variant());
        set("image-zoom", String::new().to_variant());
        set("log-colors", String::new().to_variant());
        set("chapter", NONE_I64.to_variant());
        let mut boxes = Vec::new();
        checks(&entries, &mut boxes);
        for (name, checked, enabled) in boxes {
            if let Some(action) = menus
                .actions
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_state(&checked.to_variant());
                action.set_enabled(enabled);
            }
        }
        let mut checked = Vec::new();
        checked_targets(&entries, &mut checked);
        for action in &checked {
            if let (name, Some(target)) = route(action) {
                set(name.trim_start_matches("player."), target);
            }
        }
        if let Some(action) = menus
            .actions
            .lookup_action("load-subtitles")
            .and_downcast::<gio::SimpleAction>()
        {
            action.set_enabled(state.facts.has_media);
        }
    }

    /// Rebuilds the list of TVs (the popover of the cast button) from what is known now.
    pub(crate) fn refresh_cast_menu(self: &Rc<Self>) {
        let Some(menus) = self.menus.get() else {
            return;
        };
        let model = fill(&menus::build_cast(&self.cast_menu_state()));
        menus.cast.set_menu_model(Some(&model));
    }

    /// Opens `entries` as a menu of its own at `at` (overlay coordinates): the choices of a button
    /// of the transcript panel.
    pub(crate) fn popup_panel_menu(self: &Rc<Self>, entries: &[Entry], at: gdk::Rectangle) {
        let Some(menus) = self.menus.get() else {
            return;
        };
        menus.panel.set_menu_model(Some(&fill(entries)));
        let mut checked = Vec::new();
        checked_targets(entries, &mut checked);
        for action in &checked {
            if let (name, Some(target)) = route(action)
                && let Some(action) = menus
                    .actions
                    .lookup_action(name.trim_start_matches("player."))
                    .and_downcast::<gio::SimpleAction>()
            {
                action.set_state(&target);
            }
        }
        menus.panel.set_pointing_to(Some(&at));
        menus.button_had_focus.set(self.menu_button_focused());
        menus.panel.popup();
    }

    /// What was to be chosen in the menu of the panel is no longer there.
    pub(crate) fn close_panel_menu(&self) {
        if let Some(menus) = self.menus.get() {
            menus.panel.popdown();
        }
    }

    /// Opens the list of TVs at the cast button (`at`: its rectangle in overlay coordinates).
    pub(crate) fn popup_cast_menu(self: &Rc<Self>, at: gdk::Rectangle) {
        let Some(menus) = self.menus.get() else {
            return;
        };
        self.search_before_menu(true);
        self.refresh_cast_menu();
        menus.cast.set_pointing_to(Some(&at));
        menus.button_had_focus.set(self.menu_button_focused());
        menus.cast.popup();
    }

    /// Opens the context menu with its corner at `(x, y)` (overlay coordinates).
    pub(crate) fn popup_context_menu(self: &Rc<Self>, x: f64, y: f64) {
        let Some(menus) = self.menus.get() else {
            return;
        };
        // The gear panel does not stay open under the menu.
        self.close_gear();
        self.search_before_menu(false);
        self.refresh_menu_now();
        menus
            .context
            .set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        menus.button_had_focus.set(self.menu_button_focused());
        menus.context.popup();
    }

    /// The keyboard way in (Shift+F10, the Menu key): at the pointer, or the middle of the video.
    pub(crate) fn popup_context_menu_from_keyboard(self: &Rc<Self>) {
        let at = self.s.borrow().mouse;
        let (x, y) = at.map_or(
            (
                f64::from(self.overlay.width()) / 2.0,
                f64::from(self.overlay.height()) / 2.0,
            ),
            |(x, y)| (f64::from(x), f64::from(y)),
        );
        self.popup_context_menu(x, y);
    }
}

/// Gives the keys back after a popover closed. Once a submenu was entered, GTK leaves the window's
/// focus on a hidden row of the closed popover, and drops every key press from then on: no handler
/// of the window sees them. Clearing it on the spot is not enough, as GTK moves it there again
/// while the popover finishes closing, so it is done from an idle, and `guard_focus` catches the
/// later moves. A dialog that the picked entry opened had its focus taken the same way, so it gets
/// it back; focus anywhere else is left alone.
fn give_keys_back(popover: &gtk::Popover, weak: std::rc::Weak<Inner>) {
    let popover = popover.clone();
    glib::idle_add_local_once(move || {
        alive(&weak, |i| {
            drop_hidden_focus(&i.window);
            if !popover.is_visible()
                && let Some(dialog) = i.window.visible_dialog()
                && !gtk::prelude::RootExt::focus(&i.window).is_some_and(|w| w.is_ancestor(&dialog))
            {
                dialog.grab_focus();
            }
            // A tick comes before its frame is painted: the second one follows the first paint.
            let (weak, ticks) = (weak.clone(), std::cell::Cell::new(0));
            i.window.add_tick_callback(move |_, _| {
                ticks.set(ticks.get() + 1);
                if ticks.get() < 3 {
                    return glib::ControlFlow::Continue;
                }
                alive(&weak, |i| i.leave_menu_button());
                glib::ControlFlow::Break
            });
        });
    });
}

/// Clears the window's focus when it sits in a popover that is closed. Nothing else is moved: the
/// popover stays where it is, since taking it out makes GTK hand the focus to the first control of
/// the window, where Space and Enter would press it.
fn drop_hidden_focus(window: &adw::ApplicationWindow) {
    let hidden = gtk::prelude::RootExt::focus(window).is_some_and(|w| {
        w.ancestor(gtk::Popover::static_type())
            .or_else(|| w.is::<gtk::Popover>().then(|| w.clone()))
            .is_some_and(|popover| !popover.is_visible())
    });
    if hidden {
        gtk::prelude::GtkWindowExt::set_focus(window, None::<&gtk::Widget>);
    }
}
