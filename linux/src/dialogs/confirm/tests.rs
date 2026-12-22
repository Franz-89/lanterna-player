use super::*;

#[test]
fn the_download_question_offers_download_and_cancel() {
    i18n::set_language(i18n::Lang::En);
    assert_eq!(Buttons::Download.labels(), ("Download", "Cancel"));
}

#[test]
fn the_translation_question_offers_translate_and_no() {
    i18n::set_language(i18n::Lang::En);
    assert_eq!(Buttons::Translate.labels(), ("Yes, translate", "No"));
}

#[test]
fn the_full_resolution_question_plays_the_original_or_keeps_the_preview() {
    i18n::set_language(i18n::Lang::En);
    assert_eq!(
        Buttons::FullResolution.labels(),
        ("Play at full resolution", "Keep the preview")
    );
}

#[test]
fn both_answers_have_a_text_in_every_language() {
    for lang in i18n::Lang::ALL {
        i18n::set_language(*lang);
        for buttons in [
            Buttons::OkCancel,
            Buttons::YesNo,
            Buttons::Download,
            Buttons::Translate,
            Buttons::DeleteKeep,
            Buttons::FullResolution,
        ] {
            let (accept, refuse) = buttons.labels();
            assert!(!accept.is_empty() && !refuse.is_empty(), "{lang:?}");
            assert_ne!(accept, refuse, "{lang:?}");
        }
    }
}
