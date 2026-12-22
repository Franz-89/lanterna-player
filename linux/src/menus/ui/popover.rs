//! The popover menus: watching them open, relabelling and refreshing them, the cast menu and the keyboard route.

use super::*;

impl Inner {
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
            move |_| {
                alive(&weak, |i| {
                    i.s.borrow_mut().popover_open = false;
                    i.schedule_idle();
                })
            }
        });
        popover.connect_closed(move |popover| {
            alive(&weak, |i| {
                i.s.borrow_mut().popover_open = false;
                // The focus must not stay on an item of the closed menu: the key handler would
                // take that for a menu that still wants the keys.
                if gtk::prelude::RootExt::focus(&i.window).is_some_and(|w| {
                    w.is_ancestor(popover) || w == *popover.upcast_ref::<gtk::Widget>()
                }) {
                    gtk::prelude::GtkWindowExt::set_focus(&i.window, None::<&gtk::Widget>);
                }
                // The idle countdown starts again from here.
                i.activity();
            })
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

    /// [`Inner::refresh_menu`] after reading the output devices the player lists: done only when a
    /// menu is about to open, as asking the player can wait for it.
    pub(crate) fn refresh_menu_now(self: &Rc<Self>) {
        // The list of recent files and the presence of the remembered device are looked at again
        // each time a menu opens; the answers come back through the controller.
        self.controller.refresh_recent();
        self.controller.check_audio_device();
        let devices = self.controller.audio_devices();
        self.s.borrow_mut().audio_devices = devices;
        self.refresh_menu();
    }

    /// Rebuilds the model from the player, and the states of the radio actions with it.
    pub(crate) fn refresh_menu(self: &Rc<Self>) {
        let Some(menus) = self.menus.get() else {
            return;
        };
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
        let (wanted, aspect, projection, is_360) = {
            let s = self.s.borrow();
            (s.wanted, s.aspect, s.proj_choice, s.projection.is_360())
        };
        let can_level = self.s.borrow().projection.can_level();
        let (ab_loop, shuffled, fill_screen, playlist_count) = {
            let s = self.s.borrow();
            (
                s.ab_loop,
                s.shuffled,
                s.fill_screen,
                s.folder.map_or(0, |(_, count)| count),
            )
        };
        let settings = self.controller.settings();
        let prefs = self.controller.file_preferences();
        let audio_devices = self
            .s
            .borrow()
            .audio_devices
            .iter()
            .map(|(name, description)| AudioDevice {
                name: name.clone(),
                description: description.clone(),
            })
            .collect();
        let sub_style = self.sub_style_menu_state();
        let (speech, can_generate) = self.speech_menu_state();
        let state = MenuState {
            has_media: wanted,
            audio_passthrough: self.passthrough_active(),
            audio: of(TrackKind::Audio),
            audio_current: st.audio_track,
            subtitles: of(TrackKind::Subtitle),
            subtitle_current: st.subtitle_track,
            secondary: self.secondary_menu_state(),
            subtitle_sync: self.subtitle_sync_menu_state(),
            speed: st.speed,
            aspect,
            projection,
            is_360,
            level_horizon: settings.level_horizon,
            can_level,
            pip: crate::pip::is_pip(),
            remote_on: self.phone_remote_on(),
            profile: self.profile(),
            sub_delay: prefs.sub_delay.unwrap_or_default(),
            audio_delay: prefs.audio_delay.unwrap_or_default(),
            subtitle_size: settings.subtitle_scale,
            subtitle_background: settings.subtitle_background,
            repeat: self.controller.repeat(),
            ab_loop,
            can_repeat_ab: self.can_repeat_ab(),
            loading: self.s.borrow().loading > 0,
            playlist_count,
            shuffled,
            fill_screen,
            rotation: prefs.rotation.unwrap_or_default(),
            has_previous: self.can_step_file(false),
            has_next: self.can_step_file(true),
            slideshow: st.slideshow,
            model: self
                .controller
                .player()
                .and_then(|player| player.model_state()),
            can_motion: self.motion_offered(),
            motion: st.motion,
            slideshow_interval_secs: settings.slideshow_interval_secs,
            image_view: self.image_view_state(),
            log_colors: self.controller.log_colors(),
            chapters: self.menu_chapters(),
            chapter_current: self.gear_chapter(st.position),
            audio_devices,
            audio_device: settings.audio_device.clone().filter(|name| name != "auto"),
            clearer_dialogue: settings.clearer_dialogue,
            recent: self
                .controller
                .recent_entries()
                .into_iter()
                .map(|e| e.path)
                .collect(),
            remember_recent: settings.remember_recent,
            cast: self.cast_menu_state(),
            sub_style,
            speech,
            translate: self.translate_menu_state(),
            can_generate,
            sleep: self.sleep_menu_state(),
            intro: self.intro_menu_state(),
        };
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
        set(
            "show-original",
            (state.secondary.original.is_some()
                && state.secondary.original == state.secondary.current)
                .to_variant(),
        );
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
        set("sub-background", settings.subtitle_background.to_variant());
        set("clearer-dialogue", settings.clearer_dialogue.to_variant());
        set("level-horizon", settings.level_horizon.to_variant());
        set(
            "keep-sub-style",
            (sub_style.on && !sub_style.no_encoder).to_variant(),
        );
        set("repeat-ab", (ab_loop != AbLoop::Off).to_variant());
        set("shuffle", shuffled.to_variant());
        set("fill-screen", fill_screen.to_variant());
        set("phone-remote", state.remote_on.to_variant());
        set("rotate", NONE_I64.to_variant());
        set("image-zoom", String::new().to_variant());
        set("slideshow", state.slideshow.to_variant());
        set(
            "model-auto-rotate",
            state.model.is_some_and(|m| m.auto_rotate).to_variant(),
        );
        set(
            "model-wireframe",
            state.model.is_some_and(|m| m.wireframe).to_variant(),
        );
        set("log-colors", String::new().to_variant());
        set(
            "load-lut",
            state.log_colors.lut_path().is_some().to_variant(),
        );
        set("chapter", NONE_I64.to_variant());
        let mut available = Vec::new();
        check_availability(&entries, &mut available);
        for (name, enabled) in available {
            if let Some(action) = menus
                .actions
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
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
            action.set_enabled(wanted);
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

    /// Opens the list of TVs at the cast button (`at`: its rectangle in overlay coordinates).
    pub(crate) fn popup_cast_menu(self: &Rc<Self>, at: gdk::Rectangle) {
        let Some(menus) = self.menus.get() else {
            return;
        };
        self.search_before_menu(true);
        self.refresh_cast_menu();
        menus.cast.set_pointing_to(Some(&at));
        menus.cast.popup();
    }

    /// Opens the context menu with its corner at `(x, y)` (overlay coordinates).
    pub(crate) fn popup_context_menu(self: &Rc<Self>, x: f64, y: f64) {
        let Some(menus) = self.menus.get() else {
            return;
        };
        self.search_before_menu(false);
        self.refresh_menu_now();
        menus
            .context
            .set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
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
