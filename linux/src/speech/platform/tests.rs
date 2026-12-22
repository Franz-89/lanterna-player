use super::*;
use crate::i18n::Lang;
use lanterna_core::speech::process::ChunkRequest;
use lanterna_core::speech::process::ExtractError;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[test]
fn the_confirmation_lists_the_parts_the_total_and_the_folder() {
    i18n::set_language(Lang::En);
    let folder = Path::new("/home/x/.local/share/Lanterna/models");
    let text = confirm_text(
        &[&catalog::WHISPER_RUNTIME, &catalog::WHISPER_TURBO],
        folder,
    );
    assert!(text.contains("20 MB") && text.contains("574 MB"), "{text}");
    assert!(text.contains("594 MB"), "the sum of the sizes: {text}");
    assert!(text.contains("/home/x/.local/share/Lanterna"), "{text}");
    assert_ne!(
        confirm_text(&[&catalog::WHISPER_TURBO], Path::new("m")),
        confirm_text(&[&catalog::WHISPER_SMALL], Path::new("m")),
        "the model is named by its kind"
    );
}

/// A long-running program stands in for the server.
#[test]
fn a_server_is_tied_to_lanterna_and_ends_with_its_slot() {
    let platform = LinuxPlatform::new(Events::new());
    let args = ["30".into()];
    let launch = ServerLaunch {
        exe: Path::new("/bin/sleep"),
        args: &args,
        envs: &[],
        log: None,
    };
    let handle = Handle::new();
    let server = platform.start_server(&launch).unwrap();
    let pid = server.pid() as libc::pid_t;
    handle.slot.set(server);
    // SAFETY: signal 0 only checks that the process exists.
    let alive = || unsafe { libc::kill(pid, 0) == 0 };
    assert!(alive() && !handle.slot.exited());
    handle.slot.stop_and_wait();
    assert!(!alive());
    // The kernel ends it when the thread that started it is gone.
    let child = std::thread::spawn(move || {
        let mut child = platform
            .start_tool(Command::new("/bin/sleep").arg("30"))
            .unwrap();
        assert!(child.try_wait().unwrap().is_none());
        child
    });
    let status = child.join().unwrap().wait().unwrap();
    assert_eq!(status.code(), None, "ended by a signal");
}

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
