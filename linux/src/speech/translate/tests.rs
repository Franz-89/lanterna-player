use super::*;
use crate::i18n::Lang;
use lanterna_core::speech::catalog;
use lanterna_core::speech::model_policy::CpuReason;

#[test]
fn the_confirmation_names_the_parts_the_size_and_the_folder() {
    i18n::set_language(Lang::En);
    let text = confirm_text(
        Word::TranslationConfirmDownload,
        &[&catalog::LLAMA_SERVER, &catalog::HY_MT3_LIGHT],
        Path::new("/models"),
    );
    assert!(
        text.contains("31 MB") && text.contains("1348 MB") && text.contains("1379 MB"),
        "{text}"
    );
    assert!(text.contains("/models") && !text.contains("http"), "{text}");
}

#[test]
fn the_confirmation_names_the_old_model_only_when_it_exists() {
    let dir = tempfile::tempdir().unwrap();
    i18n::set_language(i18n::Lang::En);
    let parts: Vec<&Component> = vec![&catalog::LLAMA_SERVER, &catalog::HY_MT3_ACCURATE];
    let text = confirm_text(Word::TranslationConfirmDownload, &parts, dir.path());
    assert!(
        text.contains("Translation model, accurate (Hy-MT3 7B)"),
        "{text}"
    );
    assert!(!text.contains("old translation model"), "{text}");
    let old = dir
        .path()
        .join("translation")
        .join(catalog::LEGACY_TRANSLATION_FILES[0]);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, vec![0u8; 3 * 1024 * 1024]).unwrap();
    let text = confirm_text(Word::TranslationConfirmDownload, &parts, dir.path());
    assert!(
        text.contains("The old translation model (3 MB) will be deleted"),
        "{text}"
    );
}

#[test]
fn every_reason_has_words_of_its_own() {
    i18n::set_language(Lang::En);
    let texts: Vec<String> = [
        Why::TooSlow,
        Why::NeedsGpu { gib_needed: 7.5 },
        Why::Cpu(CpuReason::NoAvx2),
        Why::Cpu(CpuReason::LowFreeRam),
    ]
    .map(unavailable_reason_text)
    .into();
    assert!(texts[1].contains("7.5"), "{}", texts[1]);
    for (i, text) in texts.iter().enumerate() {
        assert!(!texts[..i].contains(text), "{text}");
    }
}
