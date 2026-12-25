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
use lanterna_core::input::{Chord, Platform};
use lanterna_core::media::formats::SUBTITLE_EXTENSIONS;
use lanterna_core::menu::ItemKind;
use lanterna_core::model3d::ModelLayer;

use crate::app::state::{Inner, alive};
use crate::dialogs::open;
use crate::input::{Command, Key, text_of};
use crate::menus;
use crate::menus::{
    Action, AudioDevice, ChapterItem, Entry, MenuFacts, MenuState, RecentItem, TrackItem,
};
use crate::{i18n, theme};

mod actions;
mod popover;
mod route;

use route::{model_layer_action, route};

/// How long a closing menu may still move the focus.
const MENU_SETTLED: std::time::Duration = std::time::Duration::from_millis(250);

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
    /// The choices of a button of the transcript panel.
    panel: gtk::PopoverMenu,
    actions: gio::SimpleActionGroup,
    /// The title-bar button had the focus when the context or cast menu opened.
    button_had_focus: std::cell::Cell<bool>,
}

/// `chord` in the accelerator syntax of GTK, `None` for a key a menu does not name.
fn accel(chord: &Chord) -> Option<String> {
    let mods = chord.mods;
    let key = match chord.key {
        Key::Space => "space".to_owned(),
        Key::Left => "Left".to_owned(),
        Key::Right => "Right".to_owned(),
        Key::F(n) => format!("F{n}"),
        Key::Char(',') => "comma".to_owned(),
        Key::Char('+') => "plus".to_owned(),
        Key::Char('-') => "minus".to_owned(),
        Key::Char(c) if c.is_ascii_alphanumeric() => c.to_string(),
        _ => return None,
    };
    let held = [
        (mods.primary, "<Control>"),
        (mods.shift, "<Shift>"),
        (mods.alt, "<Alt>"),
    ];
    let held = held.iter().filter(|(on, _)| *on).map(|(_, name)| *name);
    Some(held.chain([key.as_str()]).collect())
}

/// The label of an entry with what is said after it: a detail, or the keys when GTK cannot show them beside the
/// label (a submenu, or two keys for one entry).
fn full_label(label: &str, detail: Option<&str>, keys: &[Chord]) -> String {
    let keys: Vec<String> = keys
        .iter()
        .map(|chord| chord.label(Platform::Linux, &text_of))
        .collect();
    match detail {
        Some(detail) => i18n::menu_keys(label, detail),
        None if keys.is_empty() => label.to_owned(),
        None => i18n::menu_keys(label, &keys.join(" / ")),
    }
}

/// GTK reads one underscore as the mark of a mnemonic: in the name of a file or a track it is a letter.
fn literal(label: &str) -> String {
    label.replace('_', "__")
}

fn menu_item(
    action: &Action,
    label: &str,
    detail: Option<&str>,
    keys: &[Chord],
    kind: ItemKind,
    enabled: bool,
) -> gio::MenuItem {
    let accel = match keys {
        [chord] if detail.is_none() => accel(chord),
        _ => None,
    };
    let label = if accel.is_some() {
        label.to_owned()
    } else {
        full_label(label, detail, keys)
    };
    let item = gio::MenuItem::new(Some(&literal(&label)), None);
    // An action that is never enabled greys the item out (a placeholder or a choice that needs a file).
    // A check item keeps its own action, disabled in `refresh`, so GTK still shows its check.
    let (name, target) = if enabled || kind == ItemKind::Check {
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
                detail,
                keys,
                kind,
                enabled,
                ..
            } => section.append_item(&menu_item(
                action,
                label,
                detail.as_deref(),
                keys,
                *kind,
                *enabled,
            )),
            Entry::Submenu {
                label,
                keys,
                enabled: true,
                items,
            } => section.append_item(&gio::MenuItem::new_submenu(
                Some(&literal(&full_label(label, None, keys))),
                &fill(items),
            )),
            // A disabled submenu is a greyed-out item.
            Entry::Submenu { label, keys, .. } => {
                let item = gio::MenuItem::new(Some(&literal(&full_label(label, None, keys))), None);
                item.set_action_and_target_value(Some("player.disabled"), None);
                section.append_item(&item);
            }
        }
    }
    menu.append_section(None, &section);
    menu
}

/// The check items, as (name of the action, checked, enabled).
fn checks(entries: &[Entry], out: &mut Vec<(&'static str, bool, bool)>) {
    for entry in entries {
        match entry {
            Entry::Item {
                action,
                kind: ItemKind::Check,
                checked,
                enabled,
                ..
            } => out.push((
                route(action).0.trim_start_matches("player."),
                *checked,
                *enabled,
            )),
            Entry::Submenu { items, .. } => checks(items, out),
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
                kind: ItemKind::Radio,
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
                let Some(a) = p.get::<String>().and_then(|k| menus::aspect_from_key(&k)) else {
                    return false;
                };
                i.s.borrow_mut().aspect = a;
                i.controller.set_aspect_override(a.ratio());
                i.refit_pip();
                i.osd(
                    move || i18n::aspect_ratio(menus::aspect_label(a)),
                    theme::OSD_HOLD,
                );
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
        stateful(
            "transcript-language",
            glib::VariantTy::STRING,
            String::new().to_variant(),
            Box::new(|i, p| {
                let Some(code) = p.get::<String>() else {
                    return false;
                };
                i.transcript_ask(lanterna_core::transcript::controller::Input::Translate(
                    code,
                ));
                true
            }),
        );
        // Check items: the menu is rebuilt from the settings before it opens, so the state only
        // has to follow the click until then.
        let plain = [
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
            ("model-auto-rotate", |i| i.execute(Command::ToggleTurntable)),
            ("model-wireframe", |i| i.execute(Command::ToggleWireframe)),
            ("phone-remote", |i| i.open_phone_remote()),
            ("load-lut", |i| i.load_lut_dialog()),
            ("pip", |i| i.toggle_pip()),
            ("transcript", |i| i.toggle_transcript_panel()),
        ]
        .map(|(name, run)| (name, Box::new(run) as Box<dyn Fn(&Rc<Inner>)>));
        // One for each layer of a 3D model; the entries exist only for the layers the file has.
        let layers = ModelLayer::ALL.map(|layer| {
            let run = Box::new(move |i: &Rc<Inner>| i.execute(Command::ToggleModelLayer(layer)));
            (
                model_layer_action(layer).trim_start_matches("player."),
                run as Box<dyn Fn(&Rc<Inner>)>,
            )
        });
        for (name, run) in plain.into_iter().chain(layers) {
            let action = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
            let weak = weak.clone();
            action.connect_activate(move |action, _| {
                let on = action
                    .state()
                    .and_then(|s| s.get::<bool>())
                    .unwrap_or(false);
                action.set_state(&(!on).to_variant());
                alive(&weak, |i| run(i));
            });
            actions.add_action(&action);
        }
        stateful(
            "chapter",
            glib::VariantTy::INT64,
            NONE_I64.to_variant(),
            Box::new(|i, p| {
                p.get::<i64>()
                    .and_then(|index| usize::try_from(index).ok())
                    .is_some_and(|index| i.pick_chapter(index))
            }),
        );
        let open_recent = gio::SimpleAction::new("open-recent", Some(glib::VariantTy::BYTE_STRING));
        open_recent.connect_activate({
            let weak = weak.clone();
            move |_, param| {
                let Some(bytes) = param.and_then(|p| p.get::<Vec<u8>>()) else {
                    return;
                };
                let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
                alive(&weak, |i| {
                    i.after_editor(move |i| i.controller.open(path));
                });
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
        // Once the menu has closed and GTK has finished moving the focus about for it: a dialog
        // shown before that loses the focus of its box to one of its buttons.
        plain("open-address", true, |i| {
            let weak = Rc::downgrade(i);
            // Longer than the slide between two pages of a menu.
            glib::timeout_add_local_once(MENU_SETTLED, move || {
                alive(&weak, |i| {
                    // Another dialog came up meanwhile: the focus is its own.
                    if i.dialog_blocks_keys() {
                        return;
                    }
                    // Or the dialog gives the focus back to a row of the menu when it closes.
                    gtk::prelude::GtkWindowExt::set_focus(&i.window, None::<&gtk::Widget>);
                    i.address_dialog();
                });
            });
        });
        plain("statistics", true, |i| i.toggle_statistics());
        plain("image-info", true, |i| i.execute(Command::ShowImageInfo));
        plain("edit-picture", true, |i| i.execute(Command::EditPicture));
        plain("motion", true, |i| i.execute(Command::ToggleMotion));
        plain("model-reset-view", true, |i| {
            i.execute(Command::ModelResetView)
        });
        plain("load-subtitles", true, |i| i.load_subtitles_dialog());
        plain("settings", true, |i| i.open_settings());
        plain("about", true, |i| i.open_about());
        plain("convert", true, |i| i.open_convert());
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
        plain("speech-toggle", true, |i| {
            i.speech_tell(crate::speech::Input::ToggleGeneration)
        });
        plain("translate-toggle", true, |i| {
            i.speech_tell(crate::speech::Input::ToggleTranslation)
        });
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
        self.guard_focus();
        self.window.connect_destroy({
            let cast = cast.clone();
            move |_| cast.unparent()
        });

        let panel = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        panel.set_parent(&self.overlay);
        panel.set_has_arrow(true);
        panel.set_position(gtk::PositionType::Top);
        self.watch_popover(panel.upcast_ref());
        self.window.connect_destroy({
            let panel = panel.clone();
            move |_| panel.unparent()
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
            panel,
            actions,
            button_had_focus: std::cell::Cell::new(false),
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

#[cfg(test)]
mod tests;
