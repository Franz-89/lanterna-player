//! The context menu and its parts.

use super::text::{Ctx, ab_menu_id, sleep_action_id};
use super::{
    Action, Aspect, CastMenu, Entry, MenuState, PROJECTIONS, REPEAT_MODES, speech, tracks,
};
use crate::common::messages;
use crate::image::{ActualSizeStep, actual_size_step};
use crate::input::{Command, Platform, Texts};
use crate::media::commands::{ROTATIONS, SPEEDS};
use crate::media::log_video::{LogColors, LogProfile};
use crate::media::profile::{BarSet, KeyScope, Renderer};
use crate::media::sleep::{LADDER, SleepAction};
use crate::model3d::ModelLayer;
use crate::settings::choices::RECENT_MENU_LIMIT;
use crate::{AbLoop, ModelViewState};

/// A list of the context menu that a menu bar shows as a menu of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuPart {
    AudioTracks,
    /// What follows the tracks in the Audio menu.
    AudioOptions,
    Subtitles,
    Speed,
    Repeat,
    Chapters,
    Intro,
    Sleep,
    Aspect,
    Rotate,
    LogColors,
    Projection,
    Recent,
    Cast,
}

/// The entries of `part`.
pub fn menu_part(part: MenuPart, s: &MenuState, platform: Platform, text: Texts) -> Vec<Entry> {
    let c = &Ctx::new(s, platform, text);
    match part {
        MenuPart::AudioTracks => tracks::audio_tracks(c),
        MenuPart::AudioOptions => tracks::audio_options(c),
        MenuPart::Subtitles => tracks::subtitles_menu(c),
        MenuPart::Speed => speeds(c),
        MenuPart::Repeat => repeat_modes(c),
        MenuPart::Chapters => chapters(c, true),
        MenuPart::Intro => intro(c),
        MenuPart::Sleep => sleep(c),
        MenuPart::Aspect => aspects(c),
        MenuPart::Rotate => rotations(c),
        MenuPart::LogColors => log_colors(c),
        MenuPart::Projection => {
            let mut items = projections(c);
            items.extend(view_entries(c));
            items
        }
        MenuPart::Recent => recent(c),
        MenuPart::Cast => cast(c, &s.cast),
    }
}

/// The list of TVs, for the button that shows only that.
pub fn cast_menu(cast_state: &CastMenu, platform: Platform, text: Texts) -> Vec<Entry> {
    let s = MenuState::default();
    cast(&Ctx::new(&s, platform, text), cast_state)
}

/// The languages the speech can be in, for a button that only chooses that.
pub fn spoken_language_menu(chosen: Option<&str>, platform: Platform, text: Texts) -> Vec<Entry> {
    let s = MenuState::default();
    speech::language_choices(&Ctx::new(&s, platform, text), chosen)
}

/// The context menu, in display order.
pub fn context_menu(s: &MenuState, platform: Platform, text: Texts) -> Vec<Entry> {
    let c = &Ctx::new(s, platform, text);
    let can = c.can;
    if s.facts.has_media && s.facts.profile.renderer == Renderer::Model {
        return model_menu(c);
    }
    let mut audio = tracks::audio_tracks(c);
    audio.push(Entry::Separator);
    audio.extend(tracks::audio_options(c));
    let mut menu = vec![
        Entry::submenu(c.text("menu_audio"), can.sound_menus, audio),
        Entry::submenu(
            c.text("menu_subtitles"),
            can.sound_menus,
            tracks::subtitles_menu(c),
        ),
    ];
    menu.extend(transcript(c));
    menu.extend([
        Entry::submenu(
            c.text_on("menu_playback", Some("mac_playback_menu"), None),
            can.playback_menu,
            playback(c),
        ),
        Entry::submenu(
            c.text_on("menu_video", Some("mac_video_menu"), None),
            can.video_menu,
            video(c),
        ),
        Entry::Separator,
    ]);
    menu.extend(topmost(c));
    menu.extend([
        Entry::check(
            Action::TogglePip,
            c.text("picture_in_picture"),
            s.facts.pip,
            can.pip,
        )
        .with_keys(c.keys(&[Command::TogglePip])),
        Entry::submenu(c.text("menu_cast"), can.cast, cast(c, &s.cast)),
        Entry::Separator,
    ]);
    menu.extend(app_entries(c));
    menu
}

/// The transcript panel, for the files that have a text of their speech.
fn transcript(c: &Ctx) -> Option<Entry> {
    c.can.transcript.then(|| {
        Entry::check(
            Action::ToggleTranscript,
            c.text("transcript"),
            c.s.facts.transcript_open,
            true,
        )
    })
}

/// The window above the others. Nothing on Linux lets an app keep it there.
fn topmost(c: &Ctx) -> Option<Entry> {
    (c.platform != Platform::Linux).then(|| {
        Entry::check(
            Action::ToggleTopmost,
            c.text("always_on_top"),
            c.s.topmost || c.s.facts.pip,
            c.can.always_on_top,
        )
    })
}

/// What closes every menu: opening something, the settings and About.
fn app_entries(c: &Ctx) -> Vec<Entry> {
    let (s, can) = (c.s, c.can);
    let model = s.facts.has_media && s.facts.profile.renderer == Renderer::Model;
    let convert = (s.facts.convert && !model)
        .then(|| Entry::plain(Action::Convert, c.text("convert"), can.panels));
    let mut entries = vec![Entry::submenu(
        c.text("menu_open"),
        true,
        vec![
            Entry::plain(Action::OpenFile, c.text("menu_open_file"), true)
                .with_keys(c.keys(&[Command::OpenFile])),
            Entry::plain(Action::OpenAddress, c.text("menu_address"), true)
                .with_keys(c.keys(&[Command::OpenAddress])),
        ],
    )];
    entries.extend(convert);
    entries.extend([
        Entry::submenu(
            c.text_on("menu_open_recent", Some("mac_open_recent"), None),
            s.remember_recent && !s.recent.is_empty(),
            recent(c),
        ),
        Entry::plain(Action::OpenSettings, c.text("menu_settings"), can.panels)
            .with_keys(c.keys(&[Command::OpenSettings])),
        Entry::plain(Action::OpenAbout, c.text("menu_about"), can.panels),
    ]);
    entries
}

/// The menu of a 3D model: its files and its view. It has no sound, subtitles, speed or picture settings, and no TV
/// takes it.
fn model_menu(c: &Ctx) -> Vec<Entry> {
    let (s, can) = (c.s, c.can);
    let mut files = vec![
        previous_file(c),
        next_file(c),
        Entry::Separator,
        playlist_entry(c),
    ];
    // A model is part of the folder's playlist, and the phone can step through it: the same on the three apps.
    files.extend([shuffle(c), phone_remote(c)]);
    let view = s.facts.model.unwrap_or(ModelViewState {
        wireframe: false,
        auto_rotate: false,
        layers: crate::model3d::ModelLayers::NONE,
        available: crate::model3d::ModelLayers::NONE,
        triangles: false,
    });
    let mut group = vec![
        Entry::plain(Action::ModelResetView, c.text("reset_view"), can.model)
            .with_keys(c.keys(&[Command::ModelResetView])),
        Entry::check(
            Action::ToggleTurntable,
            c.text("model_auto_rotate"),
            view.auto_rotate,
            can.model,
        )
        .with_keys(c.keys(&[Command::ToggleTurntable])),
        Entry::check(
            Action::ToggleWireframe,
            c.text("model_wireframe"),
            view.wireframe,
            can.model_wireframe,
        )
        .with_keys(c.keys(&[Command::ToggleWireframe])),
    ];
    // The layers of the look the file has; a file with none has no such submenu.
    let layers = model_layer_entries(c, view);
    if !layers.is_empty() {
        group.push(Entry::submenu(
            c.text("model_layers"),
            can.model_layers,
            layers,
        ));
    }
    group.push(image_info(c));
    let mut menu = vec![
        Entry::submenu(
            c.text_on("menu_playback", Some("mac_playback_menu"), None),
            true,
            files,
        ),
        Entry::submenu(c.text("model_files"), true, group),
        Entry::Separator,
    ];
    if let Some(topmost) = topmost(c) {
        menu.extend([topmost, Entry::Separator]);
    }
    menu.extend(app_entries(c));
    menu
}

/// One check entry per layer of the look the open model has (none for a model that has none).
pub(super) fn model_layer_entries(c: &Ctx, view: ModelViewState) -> Vec<Entry> {
    view.available
        .iter()
        .map(|layer| {
            Entry::check(
                Action::ToggleModelLayer(layer),
                c.text(layer_text(layer)),
                view.layers.contains(layer),
                c.can.model,
            )
            .with_keys(c.keys(&[Command::ToggleModelLayer(layer)]))
        })
        .collect()
}

/// The name of the text of a layer.
const fn layer_text(layer: ModelLayer) -> &'static str {
    match layer {
        ModelLayer::Color => "model_layer_color",
        ModelLayer::Relief => "model_layer_relief",
        ModelLayer::Metal => "model_layer_metal",
        ModelLayer::Glow => "model_layer_glow",
        ModelLayer::Shadows => "model_layer_shadows",
    }
}

fn previous_file(c: &Ctx) -> Entry {
    Entry::plain(
        Action::PreviousFile,
        c.text("acc_previous"),
        c.can.previous_file,
    )
    .with_keys(c.keys(&[Command::PreviousFile]))
}

fn next_file(c: &Ctx) -> Entry {
    Entry::plain(Action::NextFile, c.text("acc_next"), c.can.next_file)
        .with_keys(c.keys(&[Command::NextFile]))
}

fn shuffle(c: &Ctx) -> Entry {
    Entry::check(
        Action::ToggleShuffle,
        c.text("menu_shuffle"),
        c.s.shuffled && c.s.facts.playlist_count > 1,
        c.can.shuffle,
    )
}

fn playlist_entry(c: &Ctx) -> Entry {
    Entry::plain(
        Action::OpenPlaylist,
        c.text("playlist_title"),
        c.can.playlist,
    )
    .with_keys(c.keys(&[Command::ShowPlaylist]))
}

fn phone_remote(c: &Ctx) -> Entry {
    Entry::check(
        Action::PhoneRemote,
        c.text("remote_menu"),
        c.s.remote_on,
        c.can.phone_remote,
    )
}

fn image_info(c: &Ctx) -> Entry {
    Entry::plain(
        Action::ShowImageInfo,
        c.text("image_info"),
        c.can.image_info,
    )
    .with_keys(c.keys(&[Command::ShowImageInfo]))
}

fn edit_picture(c: &Ctx) -> Entry {
    Entry::plain(Action::EditPicture, c.text("edit_picture"), c.can.edit)
        .with_keys(c.keys(&[Command::EditPicture]))
}

fn playback(c: &Ctx) -> Vec<Entry> {
    let (s, can) = (c.s, c.can);
    // The playback menu of a picture is its own; the bar tells which one the file has.
    let mut items = match s.facts.profile.bar {
        BarSet::Picture => picture_playback(c),
        BarSet::Timeline | BarSet::Compact | BarSet::Model => Vec::new(),
    };
    items.extend([
        Entry::submenu(c.text("menu_speed"), can.speed, speeds(c)),
        Entry::submenu(c.text("menu_repeat"), can.repeat, repeat_modes(c))
            .with_keys(c.keys(&[Command::CycleRepeat])),
        Entry::check(
            Action::RepeatAb,
            c.text(ab_menu_id(s.ab_loop)),
            s.ab_loop != AbLoop::Off,
            can.repeat_ab,
        )
        .with_keys(c.keys(&[Command::RepeatAb])),
        shuffle(c),
        playlist_entry(c),
    ]);
    if can.intro {
        items.push(Entry::submenu(c.text("menu_intro"), true, intro(c)));
    }
    if can.sleep_timer {
        items.push(
            Entry::submenu(c.sleep_menu_title(), true, sleep(c))
                .with_keys(c.keys(&[Command::CycleSleepTimer])),
        );
    }
    items.push(phone_remote(c));
    if !s.chapters.is_empty() {
        items.push(Entry::submenu(
            c.text("acc_chapters"),
            true,
            chapters(c, true),
        ));
    }
    items
}

/// The folder, the slideshow and the motion of a photo.
fn picture_playback(c: &Ctx) -> Vec<Entry> {
    let (s, can) = (c.s, c.can);
    let mut items = vec![
        previous_file(c),
        next_file(c),
        Entry::check(
            Action::ToggleSlideshow,
            c.text("slideshow"),
            s.facts.slideshow,
            can.slideshow,
        )
        .with_keys(c.keys(&[Command::ToggleSlideshow])),
    ];
    if can.motion {
        // The label says what the entry does now, so it carries no check.
        let id = if s.motion {
            "motion_stop"
        } else {
            "motion_play"
        };
        items.push(
            Entry::plain(Action::ToggleMotion, c.text(id), true)
                .with_keys(c.keys(&[Command::ToggleMotion])),
        );
    }
    items.push(Entry::Separator);
    items
}

fn video(c: &Ctx) -> Vec<Entry> {
    let (s, can) = (c.s, c.can);
    let profile = &s.facts.profile;
    let mut items = vec![
        Entry::plain(
            Action::ShowStatistics,
            c.text("statistics_title"),
            can.statistics,
        )
        .with_keys(c.keys(&[Command::ShowStatistics])),
    ];
    if profile.zoom_pan {
        items.push(Entry::submenu(c.text("menu_zoom"), can.zoom, zoom(c)));
    }
    if profile.image_pipeline {
        items.extend([image_info(c), edit_picture(c)]);
    }
    // R turns a picture, and in its 360 view (where Rotate is off) it resets the view instead.
    let turn_keys = if c.scope == KeyScope::Image && !s.facts.is_360 {
        c.keys(&[Command::RotateStep(1)])
    } else {
        Vec::new()
    };
    let mut projection = projections(c);
    projection.extend(view_entries(c));
    items.extend([
        Entry::submenu(c.text("menu_aspect"), can.aspect, aspects(c)),
        Entry::check(
            Action::ToggleFillScreen,
            c.text("menu_fill_screen"),
            s.fill_screen,
            can.fill_screen,
        )
        .with_keys(c.keys(&[Command::ToggleFillScreen])),
        Entry::submenu(c.text("menu_rotate"), can.rotate, rotations(c)).with_keys(turn_keys),
        Entry::submenu(c.text("menu_360"), can.view360, projection),
        Entry::submenu(c.text("menu_log_colors"), can.log_colors, log_colors(c)),
        Entry::Separator,
        Entry::plain(
            Action::Screenshot,
            c.text_on("menu_screenshot", Some("mac_screenshot"), None),
            can.screenshot,
        )
        .with_keys(c.keys(&[Command::Screenshot])),
    ]);
    items
}

pub(super) fn speeds(c: &Ctx) -> Vec<Entry> {
    SPEEDS
        .iter()
        .map(|speed| {
            Entry::radio(
                Action::Speed(*speed),
                c.say(|t| messages::speed_label(t, *speed)),
                (c.s.speed - speed).abs() < 0.005,
            )
        })
        .collect()
}

fn repeat_modes(c: &Ctx) -> Vec<Entry> {
    REPEAT_MODES
        .iter()
        .map(|(mode, id)| Entry::radio(Action::Repeat(*mode), c.text(id), c.s.repeat == *mode))
        .collect()
}

/// The chapters; they cannot be jumped to while a TV plays. `times` adds where each one starts.
pub(super) fn chapters(c: &Ctx, times: bool) -> Vec<Entry> {
    c.s.chapters
        .iter()
        .enumerate()
        .map(|(index, chapter)| {
            let entry = Entry::radio(
                Action::Chapter(index),
                c.chapter_label(index),
                c.s.chapter_current == Some(index),
            )
            .when(!c.s.facts.casting);
            if times {
                entry.with_detail(c.clock(chapter.start))
            } else {
                entry
            }
        })
        .collect()
}

/// Mark where the opening starts and ends, or forget it.
fn intro(c: &Ctx) -> Vec<Entry> {
    let intro = c.s.intro;
    let end = match intro.start_at {
        Some(at) => c.fill("intro_mark_end_from", "time", &c.clock(at)),
        None => c.text("intro_mark_end"),
    };
    vec![
        Entry::plain(
            Action::MarkIntroStart,
            c.text("intro_mark_start"),
            intro.can_mark,
        )
        .with_keys(c.keys(&[Command::MarkIntro])),
        Entry::plain(
            Action::MarkIntroEnd,
            end,
            intro.can_mark && intro.start_at.is_some(),
        ),
        Entry::Separator,
        Entry::plain(Action::ClearIntro, c.text("intro_forget"), intro.has_mark),
    ]
}

/// What the sleep timer waits for, then what it does at the end.
pub(super) fn sleep(c: &Ctx) -> Vec<Entry> {
    let sleep = c.s.sleep;
    let mut items: Vec<Entry> = LADDER
        .iter()
        .map(|setting| {
            Entry::radio(
                Action::SleepSetting(*setting),
                c.sleep_choice(*setting),
                sleep.setting == *setting,
            )
        })
        .collect();
    items.push(Entry::Separator);
    items.extend(
        SleepAction::ALL
            .into_iter()
            .filter(|action| match action {
                SleepAction::Suspend => sleep.can_suspend,
                SleepAction::Shutdown => sleep.can_shutdown,
                SleepAction::Pause | SleepAction::Close => true,
            })
            .map(|action| {
                Entry::radio(
                    Action::SleepAction(action),
                    c.text(sleep_action_id(action)),
                    sleep.action == action,
                )
            }),
    );
    items
}

fn aspects(c: &Ctx) -> Vec<Entry> {
    Aspect::ALL
        .iter()
        .map(|a| Entry::radio(Action::Aspect(*a), c.text(a.label_id()), c.s.aspect == *a))
        .collect()
}

pub(super) fn rotations(c: &Ctx) -> Vec<Entry> {
    ROTATIONS
        .iter()
        .map(|degrees| {
            Entry::radio(
                Action::Rotate(*degrees),
                format!("{degrees}°"),
                c.s.rotation == *degrees,
            )
            .when(c.can.rotate)
        })
        .collect()
}

/// Off, one per camera format, and the user's own `.cube` file.
fn log_colors(c: &Ctx) -> Vec<Entry> {
    let chosen = &c.s.log_colors;
    let choice = |colors: LogColors, label: String| {
        let checked = *chosen == colors;
        Entry::radio(Action::LogColors(colors), label, checked).when(c.can.log_colors)
    };
    let mut items = vec![choice(LogColors::Off, c.text("log_colors_off"))];
    items.extend(
        LogProfile::ALL
            .iter()
            .map(|p| choice(LogColors::Profile(*p), p.label().to_string())),
    );
    items.push(Entry::Separator);
    items.push(Entry::check(
        Action::LoadLut,
        c.text("menu_log_colors_lut"),
        chosen.lut_path().is_some(),
        c.can.log_colors,
    ));
    items
}

/// The 360 modes.
pub(super) fn projections(c: &Ctx) -> Vec<Entry> {
    PROJECTIONS
        .iter()
        .map(|(choice, id)| {
            Entry::radio(
                Action::Projection(*choice),
                c.text(id),
                c.s.projection == *choice,
            )
        })
        .collect()
}

/// What follows the 360 modes in the menus: the horizon and the first view.
fn view_entries(c: &Ctx) -> [Entry; 3] {
    let reset_keys = match c.scope {
        // The key that turns a picture resets the view of one shown as a sphere.
        KeyScope::Image => c.keys(&[Command::RotateStep(1)]),
        _ => c.keys(&[Command::ResetView]),
    };
    [
        Entry::Separator,
        Entry::check(
            Action::ToggleLevelHorizon,
            c.text("level_horizon"),
            c.s.level_horizon,
            c.can.level_horizon,
        ),
        Entry::plain(Action::ResetView, c.text("reset_view"), c.can.reset_view)
            .with_keys(reset_keys),
    ]
}

/// The zoom of a flat picture.
fn zoom(c: &Ctx) -> Vec<Entry> {
    let view = c.s.image_view;
    let fit = view.is_none_or(|v| v.fit);
    let actual = view.is_some_and(|v| actual_size_step(v) == ActualSizeStep::Keep);
    let on = c.can.zoom;
    vec![
        Entry::radio(Action::ImageFit, c.text("zoom_fit"), fit)
            .when(on)
            .with_keys(c.keys(&[Command::ImageResetView])),
        Entry::radio(Action::ImageActualSize, c.text("zoom_actual"), actual)
            .when(on)
            .with_keys(c.keys(&[Command::ImageToggleActualSize])),
        Entry::Separator,
        Entry::plain(Action::ImageZoomIn, c.text("shortcut_zoom_in"), on)
            .with_keys(c.keys(&[Command::ImageZoom(1)])),
        Entry::plain(Action::ImageZoomOut, c.text("shortcut_zoom_out"), on)
            .with_keys(c.keys(&[Command::ImageZoom(-1)])),
    ]
}

/// The recent files, then the entry that clears them. Nothing is listed while the setting is off.
fn recent(c: &Ctx) -> Vec<Entry> {
    let listed: &[_] = if c.s.remember_recent {
        &c.s.recent
    } else {
        &[]
    };
    let mut items: Vec<Entry> = listed
        .iter()
        .take(RECENT_MENU_LIMIT)
        .map(|r| Entry::plain(Action::OpenRecent(r.path.clone()), r.title.clone(), true))
        .collect();
    if !items.is_empty() {
        items.push(Entry::Separator);
    }
    items.push(Entry::plain(
        Action::ClearRecent,
        c.text_on("clear_recent", Some("mac_clear_recents"), None),
        !listed.is_empty(),
    ));
    items
}

/// The TVs (or the way to stop while one plays), then the search. Before the first search only the search: an empty
/// list would say that there is no TV when nothing looked for one.
fn cast(c: &Ctx, state: &CastMenu) -> Vec<Entry> {
    if state.never_searched && !state.searching && !state.casting && state.devices.is_empty() {
        return vec![Entry::plain(
            Action::CastSearch,
            c.text("menu_cast_find"),
            true,
        )];
    }
    let mut items: Vec<Entry> = if state.casting {
        vec![Entry::plain(
            Action::CastStop,
            c.text("menu_cast_stop"),
            true,
        )]
    } else if state.devices.is_empty() {
        vec![Entry::plain(
            Action::CastSearch,
            c.text("menu_cast_none"),
            false,
        )]
    } else {
        state
            .devices
            .iter()
            .map(|d| {
                let entry = Entry::plain(Action::CastTo(d.id), d.name.clone(), true);
                if d.model.is_empty() {
                    entry
                } else {
                    entry.with_detail(d.model.clone())
                }
            })
            .collect()
    };
    let (id, idle) = if state.searching {
        ("menu_cast_searching", false)
    } else {
        ("menu_cast_search", true)
    };
    items.push(Entry::Separator);
    items.push(Entry::plain(Action::CastSearch, c.text(id), idle));
    items
}
