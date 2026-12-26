use super::*;
use crate::common::messages::tests::{CODES, catalog};

fn separator(code: &str) -> String {
    catalog(code)["decimal_separator"].clone()
}

#[test]
fn a_size_in_gb_follows_the_decimal_separator_of_the_language() {
    for code in CODES {
        let catalog = catalog(code);
        let text = |word: Word| catalog[word.id()].as_str();
        let wanted =
            catalog["translation_needs_gpu"].replace("{size}", &format!("5{}5", separator(code)));
        assert_eq!(
            why_reason(&text, Why::NeedsGpu { gib_needed: 5.5 }),
            wanted,
            "{code}"
        );
        let whole = catalog["translation_needs_gpu"].replace("{size}", "6");
        assert_eq!(
            why_reason(&text, Why::NeedsGpu { gib_needed: 6.0 }),
            whole,
            "{code}"
        );
        assert_eq!(
            why_reason(&text, Why::NeedsGpu { gib_needed: 5.96 }),
            whole,
            "{code}"
        );
    }
}

#[test]
fn the_reason_sits_inside_the_unavailable_sentence() {
    let catalog = catalog("en");
    let text = |word: Word| catalog[word.id()].as_str();
    assert_eq!(
        unavailable_reason(&text, Why::NeedsGpu { gib_needed: 5.5 }),
        "Local translation is not available on this PC: needs a dedicated graphics card with 5.5 GB."
    );
    let catalog = self::catalog("it");
    let text = |word: Word| catalog[word.id()].as_str();
    assert_eq!(
        unavailable_reason(&text, Why::NeedsGpu { gib_needed: 5.5 }),
        "La traduzione locale non è disponibile su questo PC: richiede una scheda grafica dedicata con 5,5 GB."
    );
    for (why, key) in [
        (Why::Cpu(CpuReason::NoAvx2), "translation_cpu_no_avx2"),
        (
            Why::Cpu(CpuReason::FewProcessors),
            "translation_cpu_few_processors",
        ),
        (Why::Cpu(CpuReason::LittleRam), "translation_cpu_little_ram"),
        (
            Why::Cpu(CpuReason::LowFreeRam),
            "translation_cpu_low_free_ram",
        ),
        (Why::TooSlow, "translation_too_slow_reason"),
    ] {
        assert_eq!(why_reason(&text, why), catalog[key]);
    }
}

#[test]
fn the_slow_calibration_warning_writes_seconds_in_the_language() {
    let en = catalog("en");
    let it = catalog("it");
    let en_text = |word: Word| en[word.id()].as_str();
    let it_text = |word: Word| it[word.id()].as_str();
    assert_eq!(
        calibration_slow(&en_text, 31.46, 20.0, 1_348_432_160),
        "Translation on the processor took 31.5 s for 10 lines (limit 20 s): it is too slow for this PC. Do you want to delete the downloaded model (1348 MB)?"
    );
    assert!(calibration_slow(&it_text, 31.46, 20.0, 1_348_432_160).contains("31,5 s"));
    assert!(calibration_slow(&it_text, 30.0, 20.0, 500_000).contains("30,0 s per 10 righe"));
    assert!(calibration_slow(&en_text, 2.0, 20.0, 500_000).contains("took 2.0 s for"));
    assert!(calibration_slow(&it_text, 30.0, 20.0, 500_000).contains("(1 MB)"));
}

#[test]
fn the_download_list_names_each_component_by_its_kind() {
    let en = catalog("en");
    let text = |word: Word| en[word.id()].as_str();
    let dir = std::env::temp_dir().join("lanterna-texts-no-legacy");
    let message = confirm_download(
        &text,
        Word::TranslationConfirmDownload,
        &[
            &catalog::LLAMA_SERVER,
            &catalog::HY_MT3_LIGHT,
            &catalog::HY_MT3_ACCURATE,
        ],
        &dir,
    );
    assert!(
        message.contains("• Translation engine: 31 MB\n"),
        "{message}"
    );
    assert!(
        message.contains("• Translation model, light (Hy-MT3 1.8B): 1348 MB\n"),
        "{message}"
    );
    assert!(
        message.contains("• Translation model, accurate (Hy-MT3 7B): 5146 MB\n"),
        "{message}"
    );
    assert!(message.contains("Total 6525 MB"), "{message}");
    assert!(!message.contains("old translation model"), "{message}");
}

#[test]
fn an_old_model_on_disk_adds_the_deletion_note() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("translation");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(catalog::LEGACY_TRANSLATION_FILES[0]),
        vec![0u8; 3_000_000],
    )
    .unwrap();
    let en = catalog("en");
    let text = |word: Word| en[word.id()].as_str();
    let message = confirm_download(
        &text,
        Word::TranslationConfirmDownload,
        &[&catalog::HY_MT3_LIGHT],
        root.path(),
    );
    assert!(
        message.ends_with("\nThe old translation model (3 MB) will be deleted once finished."),
        "{message}"
    );
}

#[test]
fn the_question_before_the_recognition_lists_the_parts_the_total_and_the_folder() {
    for code in CODES {
        let words = self::catalog(code);
        let text = |word: Word| words[word.id()].as_str();
        let folder = Path::new("/models/Lanterna");
        let ask = |components: &[&Component]| {
            confirm_recognition(&text, Word::SpeechConfirmDownload, components, folder)
        };
        let accurate = ask(&[&catalog::WHISPER_RUNTIME, &catalog::WHISPER_TURBO]);
        for part in ["20", "574", "594", "/models/Lanterna"] {
            assert!(accurate.contains(part), "{code}: {accurate}");
        }
        for word in ["speech_component_engine", "speech_component_model_accurate"] {
            assert!(accurate.contains(&words[word]), "{code}: {accurate}");
        }
        assert!(!accurate.contains(['{', '}']), "{code}: {accurate}");
        let fast = ask(&[&catalog::WHISPER_SMALL]);
        assert!(
            fast.contains(&words["speech_component_model_fast"]) && fast.contains("190"),
            "{code}: {fast}"
        );
    }
}
