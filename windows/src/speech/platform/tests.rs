use super::*;
use crate::strings::Lang;
use lanterna_core::speech::process::{ChunkRequest, ExtractError};
use std::time::Duration;

fn platform() -> Arc<WindowsPlatform> {
    WindowsPlatform::new(Events::new(), HWND::default())
}

#[test]
fn the_confirmation_lists_the_parts_the_total_and_the_folder() {
    strings::set_language(Lang::En);
    let folder = Path::new("C:/Users/x/AppData/Local/Lanterna/models");
    let text = confirm_text(
        &[&catalog::WHISPER_RUNTIME, &catalog::WHISPER_TURBO],
        folder,
    );
    assert!(text.contains("20 MB") && text.contains("574 MB"), "{text}");
    assert!(text.contains("594 MB"), "the sum of the sizes: {text}");
    assert!(text.contains("C:/Users/x/AppData/Local"), "{text}");
    assert_ne!(
        confirm_text(&[&catalog::WHISPER_TURBO], Path::new("m")),
        confirm_text(&[&catalog::WHISPER_SMALL], Path::new("m")),
        "the model is named by its kind"
    );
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
