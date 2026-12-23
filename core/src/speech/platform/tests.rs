use super::fake::*;
use super::*;
use crate::speech::catalog::{UNPINNED_SIZE, WHISPER_RUNTIME, WHISPER_SMALL};
use crate::speech::events::question_open;
use crate::speech::runtime::Engine;
use std::sync::atomic::Ordering;

/// Only what a trait implementation must give; the rest is the default behaviour.
struct Plain(std::sync::mpsc::Sender<SpeechEvent>);

impl Platform for Plain {
    type Server = FakeServer;
    const TRANSLATION_POLICY: TranslationPolicy = TranslationPolicy::GpuOnly;

    fn send(&self, event: SpeechEvent) {
        let _ = self.0.send(event);
    }

    fn text(&self, _: Sentence) -> String {
        String::new()
    }

    fn start_server(&self, _: &ServerLaunch) -> io::Result<FakeServer> {
        unreachable!()
    }

    fn start_tool(&self, _: &mut Command) -> io::Result<Child> {
        unreachable!()
    }

    fn hardware(&self) -> Reading {
        unreachable!()
    }

    fn ffmpeg(&self) -> Option<PathBuf> {
        None
    }

    fn available_ram(&self) -> u64 {
        0
    }

    fn fetch(
        &self,
        _: &Component,
        _: &Path,
        _: &mut dyn FnMut(u64) -> bool,
    ) -> Result<(), FetchError> {
        unreachable!()
    }
}

#[test]
fn a_question_goes_to_the_window_and_waits_for_its_answer() {
    let (tx, rx) = std::sync::mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let asker = |session| {
        let (platform, stop) = (Plain(tx.clone()), Arc::clone(&stop));
        std::thread::spawn(move || {
            ask_user(
                &platform,
                Ask {
                    session,
                    translation: true,
                    kind: AskKind::DeleteKeep,
                    text: "Delete?".into(),
                },
                &stop,
            )
        })
    };
    let question = || match rx.recv().unwrap() {
        SpeechEvent::Ask { session, question } => (session, question),
        other => panic!("{other:?}"),
    };
    let waiting = asker(7);
    let (session, asked) = question();
    assert_eq!((session, asked.text.as_str()), (7, "Delete?"));
    assert!(question_open());
    assert!(asked.translation && asked.kind == AskKind::DeleteKeep);
    asked.answer(true);
    asked.answer(false);
    assert!(waiting.join().unwrap(), "only the first answer counts");
    // A question that is dropped is a "no".
    let waiting = asker(8);
    drop(question());
    assert!(!waiting.join().unwrap());
    // So is one whose run is stopped, whatever the window still holds.
    let waiting = asker(9);
    let (_, held) = question();
    stop.store(true, Ordering::SeqCst);
    assert!(!waiting.join().unwrap());
    held.answer(true);
}

#[test]
fn an_engine_that_is_not_published_counts_as_no_engine() {
    let models = Path::new("/models");
    let found = Engine {
        exe: "/usr/bin/llama-server".into(),
        gpu: false,
    };
    let plan = EnginePlan::of(Resolution::Found(found.clone()), models).unwrap();
    assert_eq!(
        (plan.exe, plan.gpu, plan.download),
        (found.exe, false, None)
    );
    let pinned: &'static Component = &WHISPER_RUNTIME;
    let plan = EnginePlan::of(Resolution::Download(pinned), models).unwrap();
    assert_eq!(plan.exe, pinned.main_file(models));
    assert_eq!(plan.download, Some(pinned));
    let unpublished: &'static Component = Box::leak(Box::new(Component {
        size: UNPINNED_SIZE,
        ..WHISPER_RUNTIME
    }));
    assert_eq!(
        EnginePlan::of(Resolution::Download(unpublished), models),
        None
    );
    assert_eq!(EnginePlan::of(Resolution::Unavailable, models), None);
}

#[test]
fn a_component_is_verified_by_its_hash_never_by_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let file = WHISPER_SMALL.main_file(dir.path());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"not the model").unwrap();
    assert!(!verify_component(dir.path(), &WHISPER_SMALL));
}

#[cfg(unix)]
#[test]
fn tar_unpacks_a_compressed_archive_and_a_broken_one_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let (source, out) = (dir.path().join("in"), dir.path().join("out"));
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(source.join("server"), b"exe").unwrap();
    let archive = dir.path().join("a.tar.gz");
    let packed = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&source)
        .arg("server")
        .status()
        .unwrap();
    assert!(packed.success());
    run_tar(Command::new("tar"), &archive, &out).unwrap();
    assert_eq!(std::fs::read(out.join("server")).unwrap(), b"exe");
    std::fs::write(&archive, b"this is not an archive").unwrap();
    assert!(run_tar(Command::new("tar"), &archive, &out).is_err());
    assert!(run_tar(Command::new("/no/such/tar"), &archive, &out).is_err());
}
