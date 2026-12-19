use super::*;

#[test]
fn ids_are_unique_and_found() {
    for c in COMPONENTS {
        assert_eq!(find(c.id), Some(&c));
        assert_eq!(COMPONENTS.iter().filter(|o| o.id == c.id).count(), 1);
        assert!(c.url.starts_with("https://"));
    }
    assert!(find("nope").is_none());
}

#[test]
fn every_component_is_pinned() {
    assert!(COMPONENTS.iter().all(Component::is_pinned));
}

#[test]
fn linux_engines_are_archives_named_after_their_url() {
    for c in LINUX_COMPONENTS {
        assert_eq!(find(c.id), Some(&c));
        assert_eq!(LINUX_COMPONENTS.iter().chain(COMPONENTS.iter()).filter(|o| o.id == c.id).count(), 1);
        assert!(c.zip && c.file_name.ends_with(".tar.gz") && c.url.ends_with(c.file_name));
        assert!(c.url.starts_with("https://github.com/Franz-89/lanterna-player/releases/download/"));
        assert!(matches!(c.kind, ComponentKind::Engine | ComponentKind::TranslationEngine));
        assert!(!c.marker.unwrap().ends_with(".exe"));
    }
}

#[test]
fn macos_engines_are_archives_named_after_their_url() {
    for c in MACOS_COMPONENTS {
        assert_eq!(find(c.id), Some(&c));
        assert!(c.zip && c.file_name.ends_with(".tar.gz") && c.url.ends_with(c.file_name));
        assert!(c.url.starts_with("https://github.com/"));
        assert!(matches!(c.kind, ComponentKind::Engine | ComponentKind::TranslationEngine));
    }
    // The llama.cpp build is the official one and pinned; the whisper build waits for its release.
    assert!(LLAMA_SERVER_MACOS_ARM64.is_pinned() && LLAMA_SERVER_MACOS_ARM64.url.contains("/ggml-org/llama.cpp/releases/download/b13435/"));
}

#[test]
fn platform_engines() {
    let (whisper, llama) = (whisper_runtime(), llama_runtime());
    if cfg!(windows) {
        assert_eq!(whisper, Some(&WHISPER_RUNTIME));
        assert_eq!(llama, Some(&LLAMA_SERVER));
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        assert_eq!(whisper, Some(&WHISPER_RUNTIME_LINUX_AARCH64));
        assert_eq!(llama, Some(&LLAMA_SERVER_LINUX_AARCH64));
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        assert_eq!(whisper, Some(&WHISPER_RUNTIME_LINUX_X86_64));
        assert_eq!(llama, Some(&LLAMA_SERVER_LINUX_X86_64));
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert_eq!((whisper, llama), (Some(&WHISPER_RUNTIME_MACOS_ARM64), Some(&LLAMA_SERVER_MACOS_ARM64)));
    } else {
        assert!(whisper.is_none() && llama.is_none());
    }
}

#[test]
fn hf_urls_use_the_pinned_revisions() {
    assert!(WHISPER_TURBO.url.contains("/resolve/5359861c") && WHISPER_SMALL.url.contains("/resolve/5359861c"));
    assert!(HY_MT3_LIGHT.url.contains("/resolve/02969629") && HY_MT3_ACCURATE.url.contains("/resolve/4447cb3f"));
    assert!(WHISPER_TURBO.url.ends_with(WHISPER_TURBO.file_name));
}

#[test]
fn installed_checks_size_and_marker() {
    let root = tempfile::tempdir().unwrap();
    let model = WHISPER_SMALL;
    assert!(!model.installed(root.path()));
    std::fs::create_dir_all(model.install_dir(root.path())).unwrap();
    std::fs::write(model.main_file(root.path()), b"short").unwrap();
    assert!(!model.installed(root.path()));
    let fake = Component { size: 5, ..model };
    assert!(fake.installed(root.path()));

    assert!(!LLAMA_SERVER.installed(root.path()));
    std::fs::create_dir_all(LLAMA_SERVER.install_dir(root.path())).unwrap();
    std::fs::write(LLAMA_SERVER.main_file(root.path()), b"x").unwrap();
    assert!(LLAMA_SERVER.installed(root.path()));
    // An unpinned model is never reported as installed.
    std::fs::write(WHISPER_TURBO.install_dir(root.path()).join(WHISPER_TURBO.file_name), b"x").unwrap();
    assert!(!Component { size: UNPINNED_SIZE, ..WHISPER_TURBO }.installed(root.path()));
}

#[test]
fn space_used_and_remove_all() {
    let root = tempfile::tempdir().unwrap();
    let models = root.path().join("models");
    assert_eq!(space_used(&models), 0);
    std::fs::create_dir_all(models.join("a/b")).unwrap();
    std::fs::write(models.join("a/b/x.bin"), vec![0u8; 100]).unwrap();
    std::fs::write(models.join("y.bin"), vec![0u8; 20]).unwrap();
    assert_eq!(space_used(&models), 120);
    remove_all(&models).unwrap();
    assert!(!models.exists());
    remove_all(&models).unwrap();
}

#[test]
fn model_choice_rules() {
    assert_eq!(auto_model(Some(12.0)), WhisperModel::Turbo);
    assert_eq!(auto_model(Some(2.0)), WhisperModel::Turbo);
    assert_eq!(auto_model(Some(1.9)), WhisperModel::Small);
    assert_eq!(auto_model(None), WhisperModel::Small);
    assert_eq!(auto_model(Some(f64::NAN)), WhisperModel::Small);
    assert_eq!(ModelChoice::Accurate.resolve(Some(0.1)), WhisperModel::Turbo);
    assert_eq!(ModelChoice::Fast.resolve(Some(50.0)), WhisperModel::Small);
    assert_eq!(ModelChoice::Auto.resolve(Some(3.0)), WhisperModel::Turbo);
    assert_eq!(WhisperModel::Turbo.component().id, "whisper-large-v3-turbo-q5_0");
}

#[test]
fn default_models_dir_ends_with_lanterna_models() {
    assert!(default_models_dir().ends_with("Lanterna/models") || default_models_dir().ends_with(".lanterna"));
}

#[test]
fn hy_mt3_models_and_translation_choice() {
    assert_eq!(COMPONENTS.len(), 6);
    assert_eq!(LEGACY_TRANSLATION_FILES, ["gemma-3-4b-it-qat-Q4_0.gguf"]);
    assert_eq!(WhisperModel::Turbo.component().id, WHISPER_TURBO.id);
    assert_eq!(WhisperModel::Small.component().id, WHISPER_SMALL.id);
    assert_eq!(TranslationModel::Light.component(), &HY_MT3_LIGHT);
    assert_eq!(TranslationModel::Accurate.component(), &HY_MT3_ACCURATE);
    assert_eq!(TranslationModel::Light.id(), "hy-mt3-1.8b-q4_k_m");
    assert_eq!(TranslationModel::Accurate.id(), "hy-mt3-7b-q4_k_m");
    assert!(HY_MT3_LIGHT.url.contains("/resolve/02969629feae5b30a9c084179517a5de188f8862/"));
    assert!(HY_MT3_LIGHT.url.ends_with(HY_MT3_LIGHT.file_name));
    assert!(HY_MT3_ACCURATE.url.contains("/resolve/4447cb3fa166b0a9b7219fe942a7fa979ac46423/"));
    assert!(HY_MT3_ACCURATE.url.ends_with(HY_MT3_ACCURATE.file_name));
    assert_eq!(TranslationChoice::default(), TranslationChoice::Auto);
    for (choice, expected) in [
        (TranslationChoice::Auto, "\"auto\""),
        (TranslationChoice::Light, "\"light\""),
        (TranslationChoice::Accurate, "\"accurate\""),
    ] {
        let json = serde_json::to_string(&choice).unwrap();
        assert_eq!(json, expected);
        assert_eq!(serde_json::from_str::<TranslationChoice>(&json).unwrap(), choice);
    }
}

#[test]
fn cpu_check_round_trips_with_its_limit() {
    let check = CpuCheck {
        cpu: "AMD Ryzen 5 3600 6-Core Processor".into(),
        model: TranslationModel::Light.id().into(),
        secs: 11.3,
        limit: 20.0,
    };
    let toml_text = toml::to_string(&check).unwrap();
    let parsed: CpuCheck = toml::from_str(&toml_text).unwrap();
    assert_eq!(parsed, check);
}
