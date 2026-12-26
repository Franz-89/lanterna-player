use super::*;
use crate::strings::{self, Lang};
use lanterna_core::common::messages::Word;
use lanterna_core::speech::catalog;
use lanterna_core::speech::model_policy::{CpuReason, Why};

#[test]
fn the_confirmation_names_the_old_model_only_when_it_exists() {
    strings::set_language(Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let light = confirm_text(
        Word::TranslationConfirmDownload,
        &[&catalog::LLAMA_SERVER, &catalog::HY_MT3_LIGHT],
        dir.path(),
    );
    assert!(
        light.contains("31 MB") && light.contains("1348 MB") && light.contains("1379 MB"),
        "{light}"
    );
    assert!(
        light.contains("Hy-MT3 1.8B") && light.contains(&dir.path().to_string_lossy().into_owned()),
        "{light}"
    );
    assert!(
        !light.contains("Gemma")
            && !light.contains("Google")
            && !light.contains("old translation model"),
        "{light}"
    );

    let accurate = confirm_text(
        Word::TranslationConfirmDownload,
        &[&catalog::HY_MT3_ACCURATE],
        dir.path(),
    );
    assert!(
        accurate.contains("Hy-MT3 7B") && accurate.contains("5146 MB"),
        "{accurate}"
    );
    assert!(!accurate.contains("old translation model"), "{accurate}");

    // Place a legacy Gemma model in `translation/`: the confirmation now notes it will be deleted.
    let tr_dir = dir.path().join("translation");
    std::fs::create_dir_all(&tr_dir).unwrap();
    let legacy = tr_dir.join(catalog::LEGACY_TRANSLATION_FILES[0]);
    std::fs::write(&legacy, vec![0u8; 2_500_000]).unwrap();
    let with_old = confirm_text(
        Word::TranslationConfirmDownload,
        &[&catalog::HY_MT3_LIGHT],
        dir.path(),
    );
    assert!(
        with_old.contains("old translation model") && with_old.contains("3 MB"),
        "{with_old}"
    );
}

#[test]
fn every_reason_has_words_of_its_own() {
    strings::set_language(Lang::En);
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
