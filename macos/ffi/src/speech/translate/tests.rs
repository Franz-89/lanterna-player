use super::*;
use crate::strings::Lang;
use lanterna_core::speech::catalog;

#[test]
fn the_confirmation_names_the_parts_the_size_and_the_folder() {
    strings::set_language(Lang::En);
    let text = confirm_text(
        Word::TranslationConfirmDownload,
        &[&catalog::LLAMA_SERVER, &catalog::HY_MT3_LIGHT],
        Path::new("/models"),
    );
    assert!(
        text.contains("31 MB") && text.contains("1348 MB") && text.contains("1379 MB"),
        "{text}"
    );
    assert!(
        text.contains("/models") && text.contains("Hy-MT3"),
        "{text}"
    );
    assert!(text.contains("1.8B") && !text.contains("7B"), "{text}");
    let accurate = confirm_text(
        Word::TranslationConfirmDownload,
        &[&catalog::HY_MT3_ACCURATE],
        Path::new("/models"),
    );
    assert!(
        accurate.contains("7B") && accurate.contains("5146 MB"),
        "{accurate}"
    );
    assert!(!accurate.contains("will be deleted"), "{accurate}");
}

#[test]
fn the_confirmation_says_the_old_model_goes_when_one_is_on_disk() {
    strings::set_language(Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let old = dir
        .path()
        .join("translation")
        .join(catalog::LEGACY_TRANSLATION_FILES[0]);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, vec![0u8; 3 << 20]).unwrap();
    let text = confirm_text(
        Word::TranslationConfirmDownload,
        &[&catalog::HY_MT3_LIGHT],
        dir.path(),
    );
    assert!(
        text.contains("old translation model (3 MB) will be deleted"),
        "{text}"
    );
}

#[test]
fn every_failure_has_a_text() {
    strings::set_language(Lang::En);
    assert!(failure_text(logic::TranslateFail::Server(502)).contains("502"));
    let texts: Vec<_> = [
        logic::TranslateFail::Network,
        logic::TranslateFail::Timeout,
        logic::TranslateFail::Other,
    ]
    .map(failure_text)
    .into();
    assert!(texts.iter().all(|t| !t.starts_with("translation_")));
    assert!(texts[0] != texts[1] && texts[1] != texts[2]);
}

#[test]
fn the_reasons_name_the_chip_or_the_memory() {
    strings::set_language(Lang::En);
    assert!(unavailable_reason_text(Why::NoAppleChip).contains("Apple"));
    let memory = unavailable_reason_text(Why::NeedsMemory { ram_gib: 16 });
    assert!(memory.contains("16"), "{memory}");
}
