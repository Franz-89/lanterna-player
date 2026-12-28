use super::*;
use lanterna_core::speech::process::{ChunkRequest, ExtractError};
use std::time::Duration;

fn platform() -> Arc<WindowsPlatform> {
    WindowsPlatform::new(Events::new(), HWND::default())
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
