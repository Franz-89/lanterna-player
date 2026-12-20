use crate::strings::{self, Key};
use crate::theme::{self, Color};
use lanterna_core::cast::http::remote::RemotePage;

pub(super) fn build() -> RemotePage {
    let lang = strings::language();
    let words = [
        ("title", Key::RemoteTitle),
        ("connected", Key::RemoteConnected),
        ("disconnected", Key::RemoteDisconnected),
        ("failed", Key::RemoteCommandFailed),
        ("idle", Key::RemoteIdle),
        ("back", Key::RemoteBack),
        ("forward", Key::RemoteForward),
        ("play", Key::AccPlay),
        ("pause", Key::AccPause),
        ("position", Key::AccSeek),
        ("volume", Key::AccVolume),
        ("mute", Key::AccMute),
        ("unmute", Key::AccUnmute),
        ("previous", Key::AccPrevious),
        ("next", Key::AccNext),
        ("audio", Key::MenuAudio),
        ("subtitles", Key::MenuSubtitles),
        ("off", Key::SubtitlesOff),
        ("speed", Key::MenuSpeed),
        ("fullscreen", Key::AccFullscreen),
        ("windowed", Key::AccWindowed),
        ("intro", Key::SkipIntro),
        ("recap", Key::SkipRecap),
        ("credits", Key::SkipCredits),
        ("preview", Key::SkipPreview),
        ("undo", Key::SkipUndo),
    ];
    let strings = words
        .into_iter()
        .map(|(name, key)| (name.to_owned(), strings::text_in(lang, key).into()))
        .collect();
    let theme = [
        ("background", theme::GLASS.with_alpha(1.0)),
        ("glass", theme::FLOATING_GLASS),
        ("text", theme::TEXT),
        ("dim", theme::TEXT_DIM),
        ("accent", theme::WARM),
        ("ink", theme::INK),
        ("border", theme::BUTTON_BORDER),
        ("button", theme::BUTTON_BG),
        ("focus", theme::FOCUS_RING),
    ]
    .into_iter()
    .map(|(name, Color { r, g, b, a })| {
        format!(
            "--{name}:rgba({:.0},{:.0},{:.0},{a});",
            r * 255.0,
            g * 255.0,
            b * 255.0
        )
    })
    .collect();
    RemotePage {
        language: lang.code().into(),
        strings: serde_json::Value::Object(strings),
        theme,
    }
}
