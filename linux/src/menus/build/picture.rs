//! The picture entries: 360 projection, slideshow interval, rotation and zoom.

use super::*;

/// The choices of the 360 submenu, in display order, with the key the menu action carries.
pub fn projection_choices() -> [(Option<ProjectionOverride>, &'static str, &'static str); 4] {
    let mono = StereoLayout::Mono;
    [
        (None, "auto", i18n::projection_auto()),
        (
            Some(ProjectionOverride::Equirectangular { stereo: mono }),
            "on",
            i18n::projection_on(),
        ),
        (
            Some(ProjectionOverride::Equirectangular180 { stereo: mono }),
            "on180",
            i18n::projection_on_180(),
        ),
        (
            Some(ProjectionOverride::Flat),
            "off",
            i18n::projection_off(),
        ),
    ]
}

/// The menu key of a 360 choice.
pub fn projection_key(choice: Option<ProjectionOverride>) -> &'static str {
    projection_choices()
        .into_iter()
        .find(|(c, _, _)| *c == choice)
        .map_or("auto", |(_, key, _)| key)
}

/// The 360 choice of a menu key.
pub fn projection_from_key(key: &str) -> Option<Option<ProjectionOverride>> {
    projection_choices()
        .into_iter()
        .find(|(_, k, _)| *k == key)
        .map(|(c, _, _)| c)
}

/// The slideshow interval choices as radio entries (the seconds the picture stays), with the
/// current one checked; an interval that is not on the list is shown too.
pub fn slideshow_interval_entries(current: u32) -> Vec<Entry> {
    let (values, selected) = crate::panels::settings::slideshow_interval_values(current);
    values
        .into_iter()
        .enumerate()
        .map(|(i, secs)| {
            radio(
                Action::SlideshowInterval(secs),
                i18n::seek_step(secs),
                i == selected,
            )
        })
        .collect()
}

/// The rotation choices as radio entries.
pub fn rotation_entries(s: &MenuState, enabled: bool) -> Vec<Entry> {
    ROTATIONS
        .into_iter()
        .map(|degrees| {
            radio_when(
                Action::Rotate(degrees),
                format!("{degrees}\u{b0}"),
                s.rotation == degrees,
                enabled,
            )
        })
        .collect()
}

/// The choices of the 360 submenu: the modes, then the horizon and the view.
pub fn projection_entries(s: &MenuState) -> Vec<Entry> {
    let mut spherical: Vec<Entry> = projection_choices()
        .into_iter()
        .map(|(choice, _, label)| radio(Action::Projection(choice), label, s.projection == choice))
        .collect();
    spherical.push(Entry::Separator);
    spherical.push(toggle(
        Action::ToggleLevelHorizon,
        i18n::text(i18n::Key::LevelHorizon),
        s.level_horizon,
        s.is_360 && s.can_level,
        None,
    ));
    spherical.push(plain(
        Action::ResetView,
        i18n::reset_view(),
        s.is_360,
        s.is_360.then_some("r"),
    ));
    spherical
}

/// The Zoom submenu of a flat picture.
pub(super) fn zoom_submenu(s: &MenuState, scope: KeyScope) -> Entry {
    let enabled = s.has_media && s.profile.zoom_pan && !s.is_360;
    let fit = s.image_view.is_none_or(|v| v.fit);
    let actual = s
        .image_view
        .is_some_and(|v| !v.fit && (v.scale - 1.0).abs() < 0.005);
    Entry::Submenu {
        label: i18n::text(Key::MenuZoom).into(),
        enabled,
        items: vec![
            radio_when(
                Action::ImageFit,
                menu_keys_in(i18n::text(Key::ZoomFit), &[Command::ImageResetView], scope),
                fit,
                enabled,
            ),
            radio_when(
                Action::ImageActualSize,
                menu_keys_in(
                    i18n::text(Key::ZoomActual),
                    &[Command::ImageToggleActualSize],
                    scope,
                ),
                actual,
                enabled,
            ),
            Entry::Separator,
            plain(
                Action::ImageZoomIn,
                menu_keys_in(
                    i18n::text(Key::ShortcutZoomIn),
                    &[Command::ImageZoom(1)],
                    scope,
                ),
                enabled,
                None,
            ),
            plain(
                Action::ImageZoomOut,
                menu_keys_in(
                    i18n::text(Key::ShortcutZoomOut),
                    &[Command::ImageZoom(-1)],
                    scope,
                ),
                enabled,
                None,
            ),
        ],
    }
}

/// What the Playback submenu starts with for a 3D model: the folder, then the model's own group
/// (the view and the two switches).
pub(super) fn model_playback(s: &MenuState, scope: KeyScope) -> Vec<Entry> {
    let on = s.has_media && s.model.is_some();
    let (wireframe, auto_rotate) = s
        .model
        .map_or((false, false), |m| (m.wireframe, m.auto_rotate));
    vec![
        plain(
            Action::PreviousFile,
            menu_keys_in(i18n::acc_previous(), &[Command::PreviousFile], scope),
            s.has_previous,
            None,
        ),
        plain(
            Action::NextFile,
            menu_keys_in(i18n::acc_next(), &[Command::NextFile], scope),
            s.has_next,
            None,
        ),
        Entry::Separator,
        plain(
            Action::ModelResetView,
            menu_keys_in(i18n::reset_view(), &[Command::ModelResetView], scope),
            on,
            None,
        ),
        toggle(
            Action::ToggleModelAutoRotate,
            menu_keys_in(
                i18n::text(Key::ModelAutoRotate),
                &[Command::ModelToggleAutoRotate],
                scope,
            ),
            auto_rotate,
            on,
            None,
        ),
        toggle(
            Action::ToggleModelWireframe,
            menu_keys_in(
                i18n::text(Key::ModelWireframe),
                &[Command::ModelToggleWireframe],
                scope,
            ),
            wireframe,
            on,
            None,
        ),
        // The information panel of the model, with the key where it acts (I is Picture-in-Picture
        // in the other scopes).
        plain(
            Action::ShowImageInfo,
            if scope == KeyScope::Model {
                menu_keys_in(i18n::text(Key::ImageInfo), &[Command::ShowImageInfo], scope)
            } else {
                i18n::text(Key::ImageInfo).to_owned()
            },
            s.has_media && s.profile.info && !s.pip,
            None,
        ),
        Entry::Separator,
    ]
}

/// What the Playback submenu starts with for a picture: the folder, the slideshow and the motion
/// of a photo.
pub(super) fn picture_playback(s: &MenuState, scope: KeyScope) -> Vec<Entry> {
    let mut entries = vec![
        plain(
            Action::PreviousFile,
            menu_keys_in(i18n::acc_previous(), &[Command::PreviousFile], scope),
            s.has_previous,
            None,
        ),
        plain(
            Action::NextFile,
            menu_keys_in(i18n::acc_next(), &[Command::NextFile], scope),
            s.has_next,
            None,
        ),
        toggle(
            Action::ToggleSlideshow,
            menu_keys_in(
                i18n::text(Key::Slideshow),
                &[Command::ToggleSlideshow],
                scope,
            ),
            s.slideshow,
            s.has_media && (s.slideshow || s.playlist_count > 1),
            None,
        ),
    ];
    // The label says what the entry does now, so it carries no check.
    if s.has_media && s.can_motion {
        entries.push(plain(
            Action::ToggleMotion,
            menu_keys_in(
                i18n::text(if s.motion {
                    Key::MotionStop
                } else {
                    Key::MotionPlay
                }),
                &[Command::ToggleMotion],
                scope,
            ),
            true,
            None,
        ));
    }
    entries.push(Entry::Separator);
    entries
}
