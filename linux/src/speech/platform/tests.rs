use super::*;
use lanterna_core::speech::process::ChunkRequest;
use lanterna_core::speech::process::ExtractError;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[test]
fn an_ffmpeg_that_is_missing_or_stopped_is_an_answer() {
    let platform = LinuxPlatform::new(Events::new());
    let extract = |ffmpeg: &str, stop| {
        let request = ChunkRequest {
            ffmpeg: Path::new(ffmpeg),
            media: Path::new("a.mkv"),
            start: 0.0,
            duration: 30.0,
            audio_index: 0,
            timeout: Duration::from_secs(60),
        };
        platform.extract_chunk(&request, &AtomicBool::new(stop))
    };
    let missing = extract("/no/such/ffmpeg", false);
    assert!(matches!(missing, Err(ExtractError::Failed(text)) if text.contains("cannot run")));
    // `sleep` stands in for an ffmpeg that takes long.
    assert_eq!(extract("/bin/sleep", true), Err(ExtractError::Stopped));
}
