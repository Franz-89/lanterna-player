//! The menus: one model (`crate::menu`) shown as the context menu (right click, Shift+F10 or the
//! Menu key) and as the menu button of the title bar. Native GNOME popovers (`GtkPopoverMenu`),
//! not custom-drawn: the radio and check items are stateful `GAction`s, and the model is rebuilt
//! from the player just before either menu opens.

use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use lanterna_core::TrackKind;

use crate::app::state::{Inner, alive};
use crate::controls::model::AbLoop;
use crate::input::Command;
use crate::menus;
use crate::menus::{Action, Aspect, AudioDevice, Entry, MenuState, TrackItem};
use crate::{i18n, theme};

/// Subtitle formats mpv reads.
const SUBTITLE_SUFFIXES: [&str; 8] = ["srt", "ass", "ssa", "sub", "vtt", "sup", "smi", "idx"];

/// Applies a choice; false when it was refused (the radio state then stays as it was).
type Handler = Box<dyn Fn(&Rc<Inner>, &glib::Variant) -> bool>;

/// State of a radio action with nothing checked.
const NONE_I64: i64 = i64::MIN;

/// State of the output device action with nothing checked: the default device is the empty name,
/// so the empty state cannot stand for "none".
const NO_DEVICE: &str = "\u{1}";

pub(crate) struct Menus {
    button: gtk::MenuButton,
    context: gtk::PopoverMenu,
    /// The list of TVs, opened at the cast button of the bar.
    cast: gtk::PopoverMenu,
    actions: gio::SimpleActionGroup,
}

/// Action name and target of an entry.
fn route(action: &Action) -> (&'static str, Option<glib::Variant>) {
    match action {
        Action::Audio(id) => ("player.audio", Some(id.to_variant())),
        Action::Subtitle(id) => ("player.subtitle", Some(id.unwrap_or(-1).to_variant())),
        Action::LoadSubtitles => ("player.load-subtitles", None),
        Action::Speed(v) => ("player.speed", Some(v.to_variant())),
        Action::Aspect(a) => ("player.aspect", Some(a.key().to_variant())),
        Action::Projection(choice) => (
            "player.projection",
            Some(menus::projection_key(*choice).to_variant()),
        ),
        Action::ResetView => ("player.reset-view", None),
        Action::ToggleLevelHorizon => ("player.level-horizon", None),
        Action::OpenFile => ("player.open", None),
        Action::OpenSettings => ("player.settings", None),
        Action::OpenAbout => ("player.about", None),
        Action::TogglePip => ("player.pip", None),
        Action::Screenshot => ("player.screenshot", None),
        Action::DelayValue => ("player.disabled", None),
        Action::ResetSubtitleDelay => ("player.reset-sub-delay", None),
        Action::ResetAudioDelay => ("player.reset-audio-delay", None),
        Action::SubtitleSize(size) => (
            "player.sub-size",
            Some(menus::subtitle_size_key(*size).to_variant()),
        ),
        Action::ToggleSubtitleBackground => ("player.sub-background", None),
        Action::ToggleKeepSubStyle => ("player.keep-sub-style", None),
        Action::Repeat(mode) => ("player.repeat", Some(menus::repeat_key(*mode).to_variant())),
        Action::RepeatAb => ("player.repeat-ab", None),
        Action::ToggleShuffle => ("player.shuffle", None),
        Action::OpenPlaylist => ("player.playlist", None),
        Action::ToggleFillScreen => ("player.fill-screen", None),
        Action::Rotate(degrees) => ("player.rotate", Some(i64::from(*degrees).to_variant())),
        Action::OutputDevice(name) => (
            "player.audio-device",
            Some(name.clone().unwrap_or_default().to_variant()),
        ),
        Action::ToggleClearerDialogue => ("player.clearer-dialogue", None),
        Action::OpenRecent(path) => (
            "player.open-recent",
            Some(path.as_os_str().as_bytes().to_variant()),
        ),
        Action::ClearRecent => ("player.clear-recent", None),
        Action::CastTo(id) => ("player.cast-to", Some((*id as i64).to_variant())),
        Action::CastStop => ("player.cast-stop", None),
        Action::CastSearch => ("player.cast-search", None),
        Action::SpeechToggle => ("player.speech-toggle", None),
        Action::TranslateToggle => ("player.translate-toggle", None),
        Action::SpokenLanguage(code) => (
            "player.spoken-language",
            Some(code.clone().unwrap_or_default().to_variant()),
        ),
    }
}

fn menu_item(label: &str, action: &Action, enabled: bool, accel: Option<&str>) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    // An action that is never enabled greys the item out (a placeholder or a choice that needs a file).
    // A check item keeps its own action, disabled in `refresh`, so GTK still shows its check.
    let (name, target) = if enabled || is_check(action) {
        route(action)
    } else {
        ("player.disabled", None)
    };
    item.set_action_and_target_value(Some(name), target.as_ref());
    if let Some(accel) = accel {
        // Only shown next to the label: the key handler of the window runs the shortcut.
        item.set_attribute_value("accel", Some(&accel.to_variant()));
    }
    item
}

/// The model as a `GMenu`: every separator starts a new section.
fn fill(entries: &[Entry]) -> gio::Menu {
    let menu = gio::Menu::new();
    let mut section = gio::Menu::new();
    for entry in entries {
        match entry {
            Entry::Separator => {
                menu.append_section(None, &section);
                section = gio::Menu::new();
            }
            Entry::Item {
                action,
                label,
                enabled,
                accel,
                ..
            } => section.append_item(&menu_item(label, action, *enabled, *accel)),
            Entry::Submenu {
                label,
                enabled: true,
                items,
            } => section.append_item(&gio::MenuItem::new_submenu(Some(label), &fill(items))),
            // A disabled submenu is a greyed-out item.
            Entry::Submenu {
                label,
                enabled: false,
                ..
            } => section.append_item(&menu_item(label, &Action::OpenAbout, false, None)),
        }
    }
    menu.append_section(None, &section);
    menu
}

/// The items that are on or off by themselves: stateful actions of GTK.
fn is_check(action: &Action) -> bool {
    matches!(
        action,
        Action::ToggleSubtitleBackground
            | Action::ToggleKeepSubStyle
            | Action::ToggleClearerDialogue
            | Action::ToggleLevelHorizon
            | Action::RepeatAb
            | Action::ToggleShuffle
            | Action::ToggleFillScreen
    )
}

/// Whether each check item is available, as (name of its action, enabled).
fn check_availability(entries: &[Entry], out: &mut Vec<(&'static str, bool)>) {
    for entry in entries {
        match entry {
            Entry::Item {
                action, enabled, ..
            } if is_check(action) => {
                out.push((route(action).0.trim_start_matches("player."), *enabled))
            }
            Entry::Submenu { items, .. } => check_availability(items, out),
            _ => {}
        }
    }
}

fn checked_targets(entries: &[Entry], out: &mut Vec<Action>) {
    for entry in entries {
        match entry {
            Entry::Item {
                action,
                checked: true,
                radio: true,
                ..
            } => out.push(action.clone()),
            Entry::Submenu { items, .. } => checked_targets(items, out),
            _ => {}
        }
    }
}

fn subtitles_dialog() -> gtk::FileDialog {
    let subs = gtk::FileFilter::new();
    subs.set_name(Some(i18n::subtitle_files()));
    for ext in SUBTITLE_SUFFIXES {
        subs.add_suffix(ext);
    }
    let all = gtk::FileFilter::new();
    all.set_name(Some(i18n::all_files()));
    all.add_pattern("*");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&subs);
    filters.append(&all);
    gtk::FileDialog::builder()
        .title(i18n::load_subtitles_title())
        .modal(true)
        .filters(&filters)
        .default_filter(&subs)
        .build()
}

impl Inner {
    /// Creates the actions, the context menu and the menu button of the header bar.
    pub(crate) fn install_menus(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let actions = gio::SimpleActionGroup::new();
        let stateful = |name: &str, ty: &glib::VariantTy, initial: glib::Variant, run: Handler| {
            let action = gio::SimpleAction::new_stateful(name, Some(ty), &initial);
            let weak = weak.clone();
            action.connect_activate(move |action, param| {
                let Some(param) = param else { return };
                alive(&weak, |i| {
                    if run(i, param) {
                        action.set_state(param);
                    }
                });
            });
            actions.add_action(&action);
        };
        stateful(
            "audio",
            glib::VariantTy::INT64,
            NONE_I64.to_variant(),
            Box::new(|i, p| p.get::<i64>().is_some_and(|id| i.pick_audio(id))),
        );
        stateful(
            "subtitle",
            glib::VariantTy::INT64,
            NONE_I64.to_variant(),
            Box::new(|i, p| {
                p.get::<i64>()
                    .is_some_and(|id| i.pick_subtitle((id >= 0).then_some(id)))
            }),
        );
        stateful(
            "speed",
            glib::VariantTy::DOUBLE,
            (-1.0f64).to_variant(),
            Box::new(|i, p| {
                let Some(v) = p.get::<f64>() else {
                    return false;
                };
                i.controller.set_speed(v);
                i.osd(move || i18n::speed(v), theme::OSD_HOLD);
                true
            }),
        );
        stateful(
            "aspect",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| {
                let Some(a) = p.get::<String>().and_then(|k| Aspect::from_key(&k)) else {
                    return false;
                };
                i.s.borrow_mut().aspect = a;
                i.controller.set_aspect_override(a.ratio());
                i.refit_pip();
                i.osd(move || i18n::aspect_ratio(a.label()), theme::OSD_HOLD);
                true
            }),
        );
        stateful(
            "projection",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| {
                let Some(choice) = p
                    .get::<String>()
                    .and_then(|k| menus::projection_from_key(&k))
                else {
                    return false;
                };
                i.set_projection_choice(choice);
                true
            }),
        );
        stateful(
            "sub-size",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| {
                let Some(size) = p
                    .get::<String>()
                    .and_then(|k| menus::subtitle_size_from_key(&k))
                else {
                    return false;
                };
                i.set_subtitle_size(size);
                true
            }),
        );
        stateful(
            "repeat",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| {
                let Some(mode) = p.get::<String>().and_then(|k| menus::repeat_from_key(&k)) else {
                    return false;
                };
                i.controller.set_repeat(mode);
                true
            }),
        );
        stateful(
            "rotate",
            glib::VariantTy::INT64,
            NONE_I64.to_variant(),
            Box::new(|i, p| {
                let Some(degrees) = p.get::<i64>().and_then(|d| u32::try_from(d).ok()) else {
                    return false;
                };
                i.rotate_video(degrees);
                true
            }),
        );
        stateful(
            "audio-device",
            glib::VariantTy::STRING,
            NO_DEVICE.to_variant(),
            Box::new(|i, p| {
                let Some(name) = p.get::<String>() else {
                    return false;
                };
                i.set_audio_device((!name.is_empty()).then_some(name));
                true
            }),
        );
        stateful(
            "spoken-language",
            glib::VariantTy::STRING,
            NO_DEVICE.to_variant(),
            Box::new(|i, p| {
                let Some(code) = p.get::<String>() else {
                    return false;
                };
                i.speech_set_language((!code.is_empty()).then_some(code));
                true
            }),
        );
        // Check items: the menu is rebuilt from the settings before it opens, so the state only
        // has to follow the click until then.
        for (name, run) in [
            (
                "sub-background",
                (|i: &Rc<Inner>| i.toggle_subtitle_background()) as fn(&Rc<Inner>),
            ),
            ("clearer-dialogue", |i| i.toggle_clearer_dialogue()),
            ("level-horizon", |i| i.toggle_level_horizon()),
            ("keep-sub-style", |i| i.toggle_keep_sub_style()),
            ("repeat-ab", |i| i.cycle_ab_loop()),
            ("shuffle", |i| i.toggle_shuffle()),
            ("fill-screen", |i| i.toggle_fill_screen()),
        ] {
            let action = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
            let weak = weak.clone();
            action.connect_activate(move |action, _| {
                let on = action
                    .state()
                    .and_then(|s| s.get::<bool>())
                    .unwrap_or(false);
                action.set_state(&(!on).to_variant());
                alive(&weak, run);
            });
            actions.add_action(&action);
        }
        let open_recent = gio::SimpleAction::new("open-recent", Some(glib::VariantTy::BYTE_STRING));
        open_recent.connect_activate({
            let weak = weak.clone();
            move |_, param| {
                let Some(bytes) = param.and_then(|p| p.get::<Vec<u8>>()) else {
                    return;
                };
                let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
                alive(&weak, |i| i.controller.open(path));
            }
        });
        actions.add_action(&open_recent);
        let plain = |name: &str, enabled: bool, run: fn(&Rc<Inner>)| {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(enabled);
            let weak = weak.clone();
            action.connect_activate(move |_, _| alive(&weak, run));
            actions.add_action(&action);
        };
        plain("reset-view", true, |i| i.reset_view());
        plain("open", true, |i| i.open_dialog());
        plain("load-subtitles", true, |i| i.load_subtitles_dialog());
        plain("settings", true, |i| i.open_settings());
        plain("about", true, |i| i.open_about());
        plain("pip", true, |i| i.toggle_pip());
        plain("playlist", true, |i| i.toggle_playlist());
        plain("screenshot", true, |i| i.execute(Command::Screenshot));
        plain("reset-sub-delay", true, |i| i.change_delay(false, None));
        plain("reset-audio-delay", true, |i| i.change_delay(true, None));
        plain("clear-recent", true, |i| i.clear_recent());
        plain("cast-stop", true, |i| i.stop_cast());
        plain("cast-search", true, |i| i.search_again());
        plain("speech-toggle", true, |i| i.speech_toggle());
        plain("translate-toggle", true, |i| i.translate_toggle());
        let cast_to = gio::SimpleAction::new("cast-to", Some(glib::VariantTy::INT64));
        cast_to.connect_activate({
            let weak = weak.clone();
            move |_, param| {
                if let Some(id) = param.and_then(|p| p.get::<i64>()) {
                    alive(&weak, |i| i.start_cast(id as u64));
                }
            }
        });
        actions.add_action(&cast_to);
        let disabled = gio::SimpleAction::new("disabled", None);
        disabled.set_enabled(false);
        actions.add_action(&disabled);
        self.window.insert_action_group("player", Some(&actions));

        let context = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        context.set_parent(&self.overlay);
        context.set_has_arrow(false);
        context.set_halign(gtk::Align::Start);
        self.watch_popover(context.upcast_ref());
        // The popover is parented to the overlay by hand: unparent it with the window.
        self.window.connect_destroy({
            let context = context.clone();
            move |_| context.unparent()
        });

        let cast = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        cast.set_parent(&self.overlay);
        cast.set_has_arrow(true);
        cast.set_position(gtk::PositionType::Top);
        self.watch_popover(cast.upcast_ref());
        self.window.connect_destroy({
            let cast = cast.clone();
            move |_| cast.unparent()
        });

        let button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            // Empty until the first refresh; it gives the button its popover.
            .menu_model(&gio::Menu::new())
            .primary(true)
            .tooltip_text(i18n::menu_button())
            .build();
        button.add_css_class("lanterna-menu-button");
        button.update_property(&[gtk::accessible::Property::Label(i18n::menu_button())]);
        button.set_create_popup_func({
            let weak = weak.clone();
            move |_| {
                alive(&weak, |i| {
                    i.search_before_menu(false);
                    i.refresh_menu_now();
                })
            }
        });
        // The button may replace its popover when the model changes, so it is the button's own
        // state that tells whether the menu is on screen (it also turns off when the popover is
        // unmapped without being closed).
        button.connect_active_notify({
            let weak = weak.clone();
            move |button| {
                let open = button.is_active();
                alive(&weak, |i| {
                    i.s.borrow_mut().popover_open = open;
                    i.activity();
                })
            }
        });
        if let Some(popover) = button.popover() {
            popover.set_halign(gtk::Align::End);
        }
        self.header.pack_end(&button);

        let _ = self.menus.set(Menus {
            button,
            context,
            cast,
            actions,
        });
        self.refresh_menu();

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        click.connect_pressed({
            let weak = weak.clone();
            move |_, _, x, y| {
                alive(&weak, |i| {
                    if !i.on_header(x, y) {
                        i.popup_context_menu(x, y);
                    }
                })
            }
        });
        self.overlay.add_controller(click);
    }

    /// The controls stay and the keys belong to the menu while a popover is open.
    fn watch_popover(self: &Rc<Self>, popover: &gtk::Popover) {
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
    fn refresh_menu_now(self: &Rc<Self>) {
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
            audio: of(TrackKind::Audio),
            audio_current: st.audio_track,
            subtitles: of(TrackKind::Subtitle),
            subtitle_current: st.subtitle_track,
            speed: st.speed,
            aspect,
            projection,
            is_360,
            level_horizon: settings.level_horizon,
            can_level,
            pip: crate::pip::is_pip(),
            audio_file: self.is_audio(),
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
        set("subtitle", NONE_I64.to_variant());
        set("speed", (-1.0f64).to_variant());
        set("aspect", String::new().to_variant());
        set("projection", String::new().to_variant());
        set("sub-size", String::new().to_variant());
        set("repeat", String::new().to_variant());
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
        set("rotate", NONE_I64.to_variant());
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
    pub(super) fn popup_context_menu(self: &Rc<Self>, x: f64, y: f64) {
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

    /// Selects an audio track; false when the file no longer has it (the menu was built for another).
    fn pick_audio(self: &Rc<Self>, id: i64) -> bool {
        let tracks = self.controller.tracks();
        let Some(t) = tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio && t.id == id)
        else {
            return false;
        };
        let render = crate::tracks::subtitles::track_osd(i18n::audio_track, t);
        self.controller.select_audio(id);
        self.cast_tracks_changed();
        self.osd(render, theme::OSD_HOLD);
        true
    }

    /// Selects a subtitle track or turns them off; false when the file no longer has the track.
    fn pick_subtitle(self: &Rc<Self>, id: Option<i64>) -> bool {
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
        self.auto_user_chose_subtitle();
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

    fn load_subtitles_dialog(self: &Rc<Self>) {
        if std::mem::replace(&mut self.s.borrow_mut().dialog_open, true) {
            return;
        }
        let weak = Rc::downgrade(self);
        subtitles_dialog().open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            alive(&weak, |i| {
                i.s.borrow_mut().dialog_open = false;
                match result.map(|file| file.path()) {
                    Ok(Some(path)) => i.controller.add_subtitle_file(path),
                    Ok(None) => i.osd_error(|| i18n::subtitles_failed().to_owned()),
                    Err(_) => {}
                }
            })
        });
    }
}
