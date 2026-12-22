use super::*;
use lanterna_core::speech::catalog;
use lanterna_core::speech::process::{ChunkRequest, ExtractError};
use std::time::Duration;

fn platform() -> Arc<WindowsPlatform> {
    WindowsPlatform::new(Events::new(), HWND::default())
}

#[test]
fn the_llama_licence_is_written_unless_the_archive_has_one() {
    assert!(LLAMA_CPP_LICENCE.starts_with("MIT License"));
    let dir = tempfile::tempdir().unwrap();
    let licence = dir.path().join("LICENSE");
    let platform = platform();
    platform.unpacked(&catalog::WHISPER_RUNTIME, dir.path());
    assert!(!licence.exists(), "only llama.cpp's archive lacks it");
    platform.unpacked(&catalog::LLAMA_SERVER, dir.path());
    assert_eq!(
        std::fs::read_to_string(&licence).unwrap(),
        LLAMA_CPP_LICENCE
    );
    std::fs::write(&licence, "own").unwrap();
    platform.unpacked(&catalog::LLAMA_SERVER, dir.path());
    assert_eq!(std::fs::read_to_string(&licence).unwrap(), "own");
}

#[test]
fn a_zip_is_unpacked_and_a_broken_one_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (source, out) = (dir.path().join("in"), dir.path().join("out"));
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(source.join("whisper.dll"), b"dll").unwrap();
    let zip = dir.path().join("pack.zip");
    let packed = tar()
        .args(["-a", "-c", "-f"])
        .arg(&zip)
        .arg("-C")
        .arg(&source)
        .arg("whisper.dll")
        .status()
        .unwrap();
    assert!(packed.success());
    let platform = platform();
    platform.unpack(&zip, &out).unwrap();
    assert_eq!(std::fs::read(out.join("whisper.dll")).unwrap(), b"dll");
    std::fs::write(&zip, b"this is not a zip").unwrap();
    assert!(platform.unpack(&zip, &out).is_err());
}

#[test]
fn the_free_space_is_that_of_the_nearest_folder() {
    let dir = tempfile::tempdir().unwrap();
    let free = platform().free_space(&dir.path().join("not/there/yet"));
    assert!(free.is_some_and(|bytes| bytes > 0));
}

#[test]
fn an_ffmpeg_that_is_missing_is_an_answer() {
    let request = ChunkRequest {
        ffmpeg: Path::new("Z:/no/ffmpeg.exe"),
        media: Path::new("a.mkv"),
        start: 0.0,
        duration: 30.0,
        audio_index: 0,
        timeout: Duration::from_secs(1),
    };
    let missing = platform().extract_chunk(&request, &AtomicBool::new(false));
    assert!(matches!(missing, Err(ExtractError::Failed(text)) if text.contains("cannot run")));
}

/// This system lets the light translation model run on the processor; the accurate one always needs a card.
#[test]
fn the_translation_falls_back_to_the_processor() {
    use lanterna_core::speech::model_policy::{
        Capacity, CpuState, Gpu, Placement, Plan, choose_translation,
    };
    use lanterna_core::speech::{TranslationChoice, TranslationModel};
    let policy = <WindowsPlatform as Platform>::TRANSLATION_POLICY;
    let no_card = |cpu| Capacity {
        gpu: Gpu::None,
        vram: 0,
        cpu,
    };
    for choice in [TranslationChoice::Auto, TranslationChoice::Accurate] {
        assert_eq!(
            choose_translation(choice, &no_card(CpuState::Passed), policy),
            Some(Plan {
                model: TranslationModel::Light,
                placement: Placement::Cpu
            })
        );
    }
    let slow = no_card(CpuState::TooSlow);
    assert_eq!(
        choose_translation(TranslationChoice::Auto, &slow, policy),
        None
    );
}
