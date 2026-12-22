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
use lanterna_core::media::formats::SUBTITLE_EXTENSIONS;

use crate::app::state::{Inner, alive};
use crate::controls::model::AbLoop;
use crate::dialogs::open;
use crate::input::Command;
use crate::menus;
use crate::menus::{Action, Aspect, AudioDevice, Entry, MenuState, TrackItem};
use crate::{i18n, theme};

mod actions;
mod popover;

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
        Action::SecondarySubtitle(id) => (
            "player.secondary-subtitle",
            Some(id.unwrap_or(-1).to_variant()),
        ),
        Action::SecondaryDelay(step) => (
            "player.secondary-delay",
            Some(step.unwrap_or(NONE_I64).to_variant()),
        ),
        Action::SecondaryPosition(position) => (
            "player.secondary-position",
            Some(i64::from(*position).to_variant()),
        ),
        Action::ShowOriginalSubtitle(_) => ("player.show-original", None),
        Action::SubtitleSync => ("player.subtitle-sync", None),
        Action::UndoSubtitleSync => ("player.undo-subtitle-sync", None),
        Action::SubtitleDelay(step) => ("player.sub-delay", Some(step.to_variant())),
        Action::Speed(v) => ("player.speed", Some(v.to_variant())),
        Action::Aspect(a) => ("player.aspect", Some(a.key().to_variant())),
        Action::Projection(choice) => (
            "player.projection",
            Some(menus::projection_key(*choice).to_variant()),
        ),
        Action::ResetView => ("player.reset-view", None),
        Action::ToggleLevelHorizon => ("player.level-horizon", None),
        Action::OpenFile => ("player.open", None),
        Action::VolumePassthrough => ("player.disabled", None),
        Action::OpenAddress => ("player.open-address", None),
        Action::ShowStatistics => ("player.statistics", None),
        Action::PhoneRemote => ("player.phone-remote", None),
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
        Action::MarkIntroStart => ("player.mark-intro-start", None),
        Action::MarkIntroEnd => ("player.mark-intro-end", None),
        Action::ClearIntro => ("player.clear-intro", None),
        Action::SleepSetting(setting) => (
            "player.sleep-setting",
            Some(menus::sleep_setting_key(*setting).to_variant()),
        ),
        Action::SleepAction(action) => (
            "player.sleep-action",
            Some(menus::sleep_action_key(*action).to_variant()),
        ),
        Action::ToggleFillScreen => ("player.fill-screen", None),
        Action::PreviousFile => ("player.previous-file", None),
        Action::NextFile => ("player.next-file", None),
        Action::ToggleSlideshow => ("player.slideshow", None),
        Action::SlideshowInterval(secs) => (
            "player.slideshow-interval",
            Some(i64::from(*secs).to_variant()),
        ),
        Action::ImageFit => ("player.image-zoom", Some("fit".to_variant())),
        Action::ImageActualSize => ("player.image-zoom", Some("actual".to_variant())),
        Action::ImageZoomIn => ("player.image-zoom-in", None),
        Action::ImageZoomOut => ("player.image-zoom-out", None),
        Action::Rotate(degrees) => ("player.rotate", Some(i64::from(*degrees).to_variant())),
        Action::LogColors(choice) => ("player.log-colors", Some(choice.id().to_variant())),
        Action::LoadLut => ("player.load-lut", None),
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
            | Action::ShowOriginalSubtitle(_)
            | Action::ToggleKeepSubStyle
            | Action::ToggleClearerDialogue
            | Action::ToggleLevelHorizon
            | Action::RepeatAb
            | Action::ToggleShuffle
            | Action::ToggleFillScreen
            | Action::ToggleSlideshow
            | Action::PhoneRemote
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

fn lut_dialog() -> gtk::FileDialog {
    let luts = open::filter(i18n::text(i18n::Key::LutFiles), &[&["cube"]]);
    let all = open::all_files_filter();
    open::file_dialog(i18n::text(i18n::Key::LoadLutTitle), &[&luts, &all])
}

fn subtitles_dialog() -> gtk::FileDialog {
    let subs = open::filter(i18n::subtitle_files(), &[SUBTITLE_EXTENSIONS]);
    let all = open::all_files_filter();
    open::file_dialog(i18n::load_subtitles_title(), &[&subs, &all])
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
            "secondary-subtitle",
            glib::VariantTy::INT64,
            NONE_I64.to_variant(),
            Box::new(|i, p| {
                p.get::<i64>()
                    .is_some_and(|id| i.pick_secondary((id >= 0).then_some(id)))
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
            "image-zoom",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| match p.get::<String>().as_deref() {
                Some("fit") => {
                    i.reset_image_view();
                    true
                }
                Some("actual") => {
                    i.set_image_actual_size();
                    true
                }
                _ => false,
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
            "sleep-setting",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| {
                let Some(setting) = p
                    .get::<String>()
                    .and_then(|k| menus::sleep_setting_from_key(&k))
                else {
                    return false;
                };
                i.set_sleep_timer(setting);
                true
            }),
        );
        stateful(
            "sleep-action",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| {
                let Some(action) = p
                    .get::<String>()
                    .and_then(|k| menus::sleep_action_from_key(&k))
                else {
                    return false;
                };
                i.set_sleep_action(action);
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
            "log-colors",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| {
                let Some(choice) = p
                    .get::<String>()
                    .and_then(|id| lanterna_core::media::log_video::LogColors::from_id(&id))
                else {
                    return false;
                };
                i.set_log_colors(choice);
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
            ("show-original", |i| i.toggle_original_subtitle()),
            ("repeat-ab", |i| i.cycle_ab_loop()),
            ("shuffle", |i| i.toggle_shuffle()),
            ("fill-screen", |i| i.toggle_fill_screen()),
            ("slideshow", |i| i.toggle_slideshow()),
            ("phone-remote", |i| i.open_phone_remote()),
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
        plain("previous-file", true, |i| i.execute(Command::PreviousFile));
        plain("next-file", true, |i| i.execute(Command::NextFile));
        plain("image-zoom-in", true, |i| i.execute(Command::ImageZoom(1)));
        plain("image-zoom-out", true, |i| {
            i.execute(Command::ImageZoom(-1))
        });
        plain("open", true, |i| i.open_dialog());
        plain("open-address", true, |i| i.address_dialog());
        plain("statistics", true, |i| i.toggle_statistics());
        plain("load-subtitles", true, |i| i.load_subtitles_dialog());
        plain("load-lut", true, |i| i.load_lut_dialog());
        plain("settings", true, |i| i.open_settings());
        plain("about", true, |i| i.open_about());
        plain("pip", true, |i| i.toggle_pip());
        plain("playlist", true, |i| i.toggle_playlist());
        plain("screenshot", true, |i| i.execute(Command::Screenshot));
        plain("subtitle-sync", true, |i| i.toggle_subtitle_sync());
        plain("undo-subtitle-sync", true, |i| i.undo_subtitle_sync());
        plain("mark-intro-start", true, |i| i.mark_intro_start());
        plain("mark-intro-end", true, |i| i.mark_intro_end());
        plain("clear-intro", true, |i| i.clear_intro());
        plain("reset-sub-delay", true, |i| i.change_delay(false, None));
        plain("reset-audio-delay", true, |i| i.change_delay(true, None));
        plain("clear-recent", true, |i| i.clear_recent());
        plain("cast-stop", true, |i| i.stop_cast());
        plain("cast-search", true, |i| i.search_again());
        plain("speech-toggle", true, |i| i.speech_toggle());
        plain("translate-toggle", true, |i| i.translate_toggle());
        let stepped = |name: &str, run: fn(&Rc<Inner>, i64)| {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::INT64));
            let weak = weak.clone();
            action.connect_activate(move |_, param| {
                if let Some(value) = param.and_then(|p| p.get::<i64>()) {
                    alive(&weak, |i| run(i, value));
                }
            });
            actions.add_action(&action);
        };
        stepped("sub-delay", |i, ms| i.change_delay(false, Some(ms)));
        stepped("slideshow-interval", |i, secs| {
            if let Ok(secs) = u32::try_from(secs) {
                i.set_slideshow_interval(secs);
            }
        });
        stepped("secondary-delay", |i, ms| {
            i.controller
                .change_secondary_delay((ms != NONE_I64).then_some(ms))
        });
        stepped("secondary-position", |i, position| {
            if let Ok(position) = u8::try_from(position) {
                i.controller.set_secondary_position(position);
            }
        });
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
}
