//! The name and target of the GTK action each menu entry runs.

use super::*;
use lanterna_core::model3d::ModelLayer;

/// The name of the GTK check action of a layer of the look of a 3D model.
pub(super) const fn model_layer_action(layer: ModelLayer) -> &'static str {
    match layer {
        ModelLayer::Color => "player.model-layer-color",
        ModelLayer::Relief => "player.model-layer-relief",
        ModelLayer::Metal => "player.model-layer-metal",
        ModelLayer::Glow => "player.model-layer-glow",
        ModelLayer::Shadows => "player.model-layer-shadows",
    }
}

/// Action name and target of an entry.
pub(super) fn route(action: &Action) -> (&'static str, Option<glib::Variant>) {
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
        Action::Aspect(a) => ("player.aspect", Some(a.label_id().to_variant())),
        Action::Projection(choice) => (
            "player.projection",
            Some(menus::projection_key(*choice).to_variant()),
        ),
        Action::ResetView => ("player.reset-view", None),
        Action::ToggleLevelHorizon => ("player.level-horizon", None),
        Action::OpenFile => ("player.open", None),
        Action::Convert => ("player.convert", None),
        Action::VolumePassthrough => ("player.disabled", None),
        Action::OpenAddress => ("player.open-address", None),
        Action::ShowStatistics => ("player.statistics", None),
        Action::PhoneRemote => ("player.phone-remote", None),
        Action::OpenSettings => ("player.settings", None),
        Action::OpenAbout => ("player.about", None),
        Action::TogglePip => ("player.pip", None),
        Action::Screenshot => ("player.screenshot", None),
        Action::DelayValue => ("player.disabled", None),
        // Not in the menu: nothing on Linux lets an app keep its window above the others.
        Action::ToggleTopmost => ("player.disabled", None),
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
        Action::ToggleMotion => ("player.motion", None),
        Action::ModelResetView => ("player.model-reset-view", None),
        Action::ToggleTurntable => ("player.model-auto-rotate", None),
        Action::ToggleWireframe => ("player.model-wireframe", None),
        Action::ToggleModelLayer(layer) => (model_layer_action(*layer), None),
        Action::ShowImageInfo => ("player.image-info", None),
        Action::EditPicture => ("player.edit-picture", None),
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
        Action::Chapter(index) => ("player.chapter", Some((*index as i64).to_variant())),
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
        Action::ToggleTranscript => ("player.transcript", None),
        Action::TranscriptLanguage(code) => ("player.transcript-language", Some(code.to_variant())),
        Action::SpokenLanguage(code) => (
            "player.spoken-language",
            Some(code.clone().unwrap_or_default().to_variant()),
        ),
    }
}
