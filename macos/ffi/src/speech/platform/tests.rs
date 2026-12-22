use super::*;
use crate::strings::Lang;
use lanterna_core::speech::model_policy::{self, Gpu};
use std::sync::atomic::AtomicBool;

#[test]
fn the_confirmation_lists_the_parts_the_total_and_the_folder() {
    strings::set_language(Lang::En);
    let folder = Path::new("/Users/x/Library/Application Support/Lanterna/models");
    let text = confirm_text(
        &[&catalog::WHISPER_RUNTIME, &catalog::WHISPER_TURBO],
        folder,
    );
    assert!(text.contains("20 MB") && text.contains("574 MB"), "{text}");
    assert!(text.contains("594 MB"), "the sum of the sizes: {text}");
    assert!(text.contains("/Users/x/Library"), "{text}");
    assert_ne!(
        confirm_text(&[&catalog::WHISPER_TURBO], Path::new("m")),
        confirm_text(&[&catalog::WHISPER_SMALL], Path::new("m")),
        "the model is named by its kind"
    );
}

#[test]
fn a_mac_that_cannot_translate_is_told_about_its_chip_or_its_memory() {
    strings::set_language(Lang::En);
    let said = |gpu, vram| {
        text(Sentence::CannotTranslate {
            why: model_policy::Why::NeedsGpu { gib_needed: 2.0 },
            capacity: model_policy::Capacity {
                gpu,
                vram,
                cpu: model_policy::CpuState::Untested,
            },
        })
    };
    assert!(said(Gpu::None, 0).contains("Apple"));
    let memory = said(Gpu::Discrete, 1 << 30);
    assert!(
        memory.contains('8') && !memory.contains("Apple"),
        "{memory}"
    );
    assert!(!text(Sentence::NoTranslationEngine).is_empty());
}

/// A long-running program stands in for the server: it runs in its own folder with its own
/// environment, and ends when it is dropped.
#[test]
fn a_server_is_started_and_ends_with_its_slot() {
    let platform = MacPlatform::new(Events::new());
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
}

#[test]
fn a_question_reaches_the_window_through_the_queue() {
    use lanterna_core::speech::platform::Ask;
    let events = Events::new();
    let platform = MacPlatform::new(Arc::clone(&events));
    let asker = std::thread::spawn(move || {
        let ask = Ask {
            session: 7,
            translation: false,
            kind: super::super::AskKind::Download,
            text: "Download?".into(),
        };
        platform.ask(ask, &Arc::new(AtomicBool::new(false)))
    });
    let question = loop {
        if let Some(SpeechEvent::Ask {
            session: 7,
            question,
        }) = events.take().pop()
        {
            break question;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    question.answer(true);
    assert!(asker.join().unwrap());
}

#[test]
fn a_server_gets_no_vulkan_variable() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("server.log");
    let name = "GGML_VK_VISIBLE_DEVICES";
    let launch = ServerLaunch {
        exe: Path::new("/usr/bin/env"),
        args: &[],
        envs: &[(name.into(), Some("0".into()))],
        log: Some(&log),
    };
    let slot = Handle::new().slot;
    slot.set(
        MacPlatform::new(Events::new())
            .start_server(&launch)
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !slot.exited() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let environment = std::fs::read_to_string(&log).unwrap();
    assert!(environment.contains("PATH=") && !environment.contains(name));
}
