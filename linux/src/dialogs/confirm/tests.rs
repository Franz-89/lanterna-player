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
fn a_link_in_the_text_becomes_a_link_and_the_rest_is_escaped() {
    let url = "https://ai.google.dev/gemma/terms";
    let markup = linked_markup(&format!("Saved in /home/a&b/<m>\nTerms: {url}\nDone"), url);
    assert_eq!(
        markup,
        format!("Saved in /home/a&amp;b/&lt;m&gt;\nTerms: <a href=\"{url}\">{url}</a>\nDone")
    );
    assert_eq!(linked_markup("a < b", ""), "a &lt; b");
    // GTK labels read `<a>` themselves; Pango alone must parse everything else.
    let without_link = markup
        .replace(&format!("<a href=\"{url}\">"), "")
        .replace("</a>", "");
    let (_, plain, _) = gtk::pango::parse_markup(&without_link, '\0').unwrap();
    assert!(plain.contains(url) && plain.contains("a&b/<m>"), "{plain}");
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
