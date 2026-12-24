use super::*;
use crate::strings::Lang;

#[test]
fn existing_messages_render_in_the_current_language() {
    let notice = Osd::Text(Key::SubtitlesLoaded);
    let chapter = Osd::Chapter(0, "Intro".into());
    assert_eq!(chapter.text(), "Capitolo 1: Intro");
    strings::set_language(Lang::De);
    assert_eq!(
        notice.text(),
        strings::text_in(Lang::De, Key::SubtitlesLoaded)
    );
    assert_eq!(chapter.text(), "Kapitel 1: Intro");
}

#[test]
fn only_flagged_messages_have_a_severity() {
    assert_eq!(Osd::Volume(50.0).severity(), Severity::Info);
    assert_eq!(Osd::from(Key::Muted).severity(), Severity::Info);
    assert_eq!(
        Osd::warning(Key::Osd360Unsupported).severity(),
        Severity::Warning
    );
    assert_eq!(
        Osd::error(Osd::Message("x".into())).severity(),
        Severity::Error
    );
    assert_eq!(Osd::error(Osd::Message("x".into())).text(), "x");
}

#[test]
fn delay_notices_use_signed_milliseconds_and_localized_units() {
    strings::set_language(Lang::En);
    assert_eq!(
        Osd::Delay {
            audio: false,
            ms: 300
        }
        .text(),
        "Subtitles +300 ms"
    );
    assert_eq!(
        Osd::Delay {
            audio: true,
            ms: -50
        }
        .text(),
        "Audio \u{2212}50 ms"
    );
    assert_eq!(Osd::Delay { audio: true, ms: 0 }.text(), "Audio 0 ms");
    strings::set_language(Lang::En);
    assert_eq!(
        Osd::error(Osd::UnsupportedRaw("RED".into())).text(),
        "RAW format of RED cameras not supported; export it to ProRes, DNxHR or H.265 from the maker's software"
    );
    strings::set_language(Lang::Ru);
    assert_eq!(
        Osd::Delay {
            audio: true,
            ms: -50
        }
        .text(),
        "Звук \u{2212}50 мс"
    );
}
