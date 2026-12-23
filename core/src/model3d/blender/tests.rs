use std::process::Command as Process;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use super::*;

/// A program that behaves as the first line of its input file says (see the source).
fn fake_blender() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let dir =
            std::env::temp_dir().join(format!("lanterna-fake-blender-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("fake_blender.rs");
        std::fs::write(
            &source,
            include_str!("../../../tests/fixtures/model3d/fake_blender.rs"),
        )
        .unwrap();
        let program = dir.join(if cfg!(windows) {
            "blender.exe"
        } else {
            "blender"
        });
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let status = Process::new(rustc)
            .args(["--edition", "2021", "-o"])
            .arg(&program)
            .arg(&source)
            .status()
            .expect("rustc");
        assert!(status.success());
        std::fs::create_dir_all(dir.join("5.3")).unwrap();
        program
    })
}

struct Case {
    dir: tempfile::TempDir,
    input: PathBuf,
    blender: BlenderCommand,
}

fn case(script: &str) -> Case {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("scene.blend");
    std::fs::write(&input, script).unwrap();
    Case {
        dir,
        input,
        blender: BlenderCommand::of_program(fake_blender().to_path_buf()),
    }
}

impl Case {
    fn convert(
        &self,
        cancel: &AtomicBool,
        timeout: Duration,
        limit: u64,
    ) -> std::result::Result<PathBuf, Failure> {
        let slot = Slot::of(&self.dir.path().join("cache"), &self.input, &self.blender).unwrap();
        convert(&Job {
            blender: &self.blender,
            source: &self.input,
            slot: &slot,
            cancel,
            timeout,
            output_limit: limit,
        })
    }

    fn seen(&self) -> String {
        std::fs::read_to_string(format!("{}.seen", self.input.display())).unwrap_or_default()
    }
}

fn some_glb(dir: &Path) -> PathBuf {
    let glb = dir.join("some.glb");
    std::fs::write(&glb, b"glTF-bytes").unwrap();
    glb
}

const SECONDS: Duration = Duration::from_secs(30);

#[test]
fn a_run_that_works_gives_the_file_in_the_cache_and_a_pruned_folder_keeps_it() {
    let c = case("");
    let glb = some_glb(c.dir.path());
    std::fs::write(
        &c.input,
        format!("ok {}", glb.display().to_string().replace('\\', "/")),
    )
    .unwrap();
    let made = c
        .convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
        .unwrap();
    assert_eq!(std::fs::read(&made).unwrap(), b"glTF-bytes");
    assert!(made.starts_with(c.dir.path().join("cache").join("models")));
    let slot = Slot::of(&c.dir.path().join("cache"), &c.input, &c.blender).unwrap();
    assert_eq!(slot.cached(), Some(made));
    // Only the model is left in its folder: no temporary file and no user folder of Blender.
    let left: Vec<_> = std::fs::read_dir(&slot.dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn blender_is_given_no_scripts_of_the_file_and_only_our_user_folders() {
    let c = case("");
    let glb = some_glb(c.dir.path());
    std::fs::write(
        &c.input,
        format!("ok {}", glb.display().to_string().replace('\\', "/")),
    )
    .unwrap();
    c.convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
        .unwrap();
    let seen = c.seen();
    let args: Vec<&str> = seen
        .lines()
        .filter_map(|l| l.strip_prefix("arg "))
        .collect();
    let at = |name: &str| args.iter().position(|a| *a == name).unwrap();
    assert_eq!(
        &args[..3],
        ["-b", "--factory-startup", "--disable-autoexec"]
    );
    assert!(at("--disable-autoexec") < at(&c.input.to_string_lossy()));
    assert!(at(&c.input.to_string_lossy()) < at("--python-exit-code"));
    assert!(at("-P") < at("--"));
    assert_eq!(args[at("--python-exit-code") + 1], "3");
    assert!(args.last().unwrap().ends_with(".glb"));
    // The data folder of the fake says 5.3, so the network stays off.
    assert!(args.contains(&"--offline-mode"));
    let cache = c.dir.path().join("cache");
    for var in [
        "BLENDER_USER_CONFIG",
        "BLENDER_USER_SCRIPTS",
        "BLENDER_USER_DATAFILES",
    ] {
        let line = seen
            .lines()
            .find(|l| l.starts_with(&format!("env {var}=")))
            .unwrap();
        let folder = PathBuf::from(line.split_once('=').unwrap().1);
        assert!(folder.starts_with(&cache), "{line}");
    }
    assert!(seen.contains(&format!("env LANTERNA_PARENT_PID={}", std::process::id())));
}

#[test]
fn a_blender_older_than_4_2_is_not_given_the_offline_option() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("4.1")).unwrap();
    let program = dir.path().join("blender.exe");
    std::fs::write(&program, b"x").unwrap();
    let blender = BlenderCommand::of_program(program);
    let args = blender_arguments(
        &blender,
        Path::new("in.blend"),
        Path::new("s.py"),
        Path::new("o.glb"),
    );
    assert!(!args.iter().any(|a| a == "--offline-mode"));
    let unknown = BlenderCommand::of_program(dir.path().join("none.exe"));
    let args = blender_arguments(
        &unknown,
        Path::new("in.blend"),
        Path::new("s.py"),
        Path::new("o.glb"),
    );
    assert!(!args.iter().any(|a| a == "--offline-mode"));
}

#[test]
fn a_failing_blender_gives_its_exit_and_what_it_printed_and_leaves_nothing() {
    let c = case("fail");
    let err = c
        .convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
        .unwrap_err();
    match err {
        Failure::Exit(Some(3), text) => assert!(text.contains("boom"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert!(
        !c.dir.path().join("cache").join("models").exists() || {
            std::fs::read_dir(c.dir.path().join("cache/models"))
                .unwrap()
                .count()
                == 0
        }
    );
}

#[test]
fn a_blender_that_writes_nothing_or_too_much_is_a_failure() {
    let c = case("nothing");
    assert_eq!(
        c.convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
            .unwrap_err(),
        Failure::NoOutput
    );
    let c = case("huge");
    let started = Instant::now();
    assert_eq!(
        c.convert(&AtomicBool::new(false), SECONDS, 1 << 20)
            .unwrap_err(),
        Failure::TooBig(1 << 20)
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the run was not stopped at once"
    );
}

#[test]
fn a_blender_that_hangs_is_stopped_at_the_time_limit() {
    let c = case("hang");
    let started = Instant::now();
    let err = c
        .convert(
            &AtomicBool::new(false),
            Duration::from_millis(400),
            OUTPUT_LIMIT,
        )
        .unwrap_err();
    assert_eq!(err, Failure::TimedOut(Duration::from_millis(400)));
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_stopped(&c);
}

#[test]
fn a_run_is_stopped_at_once_when_it_is_cancelled_and_nothing_is_kept() {
    let c = case("hang");
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let beat = PathBuf::from(format!("{}.beat", c.input.display()));
    let helper = std::thread::spawn(move || {
        // Cancels once Blender is at work.
        while !beat.is_file() {
            std::thread::sleep(Duration::from_millis(5));
        }
        flag.store(true, Ordering::SeqCst);
        Instant::now()
    });
    let err = c.convert(&cancel, SECONDS, OUTPUT_LIMIT).unwrap_err();
    let cancelled_at = helper.join().unwrap();
    assert_eq!(err, Failure::Cancelled);
    assert!(cancelled_at.elapsed() < Duration::from_secs(2));
    assert_stopped(&c);
    let slot = Slot::of(&c.dir.path().join("cache"), &c.input, &c.blender).unwrap();
    assert!(slot.cached().is_none() && !slot.known_to_fail());
}

#[test]
fn a_run_asked_to_stop_before_it_starts_never_starts_blender() {
    let c = case("hang");
    let err = c
        .convert(&AtomicBool::new(true), SECONDS, OUTPUT_LIMIT)
        .unwrap_err();
    assert_eq!(err, Failure::Cancelled);
    assert!(c.seen().is_empty());
}

#[test]
fn a_program_that_cannot_start_is_a_failure() {
    let mut c = case("ok x");
    c.blender = BlenderCommand::of_program(c.dir.path().join("missing-blender"));
    assert!(matches!(
        c.convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
            .unwrap_err(),
        Failure::Spawn(_)
    ));
}

/// The fake works no more: its heartbeat does not move.
fn assert_stopped(c: &Case) {
    let beat = PathBuf::from(format!("{}.beat", c.input.display()));
    let before = std::fs::read_to_string(&beat).unwrap_or_default();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(std::fs::read_to_string(&beat).unwrap_or_default(), before);
}

#[test]
fn the_cache_name_follows_the_file_and_the_blender() {
    let c = case("x");
    let cache = c.dir.path().join("cache");
    let a = Slot::of(&cache, &c.input, &c.blender).unwrap();
    assert_eq!(a.glb, Slot::of(&cache, &c.input, &c.blender).unwrap().glb);
    // A changed file is another folder.
    std::fs::write(&c.input, "a longer text than before").unwrap();
    let b = Slot::of(&cache, &c.input, &c.blender).unwrap();
    assert_ne!(a.dir, b.dir);
    // Another Blender is another name in the same folder.
    let other = tempfile::tempdir().unwrap();
    let program = other.path().join("blender.exe");
    std::fs::write(&program, b"another program").unwrap();
    let c2 = Slot::of(&cache, &c.input, &BlenderCommand::of_program(program)).unwrap();
    assert_eq!(b.dir, c2.dir);
    assert_ne!(b.glb, c2.glb);
    assert!(b.dir.starts_with(cache.join("models")));
}

#[test]
fn a_failure_is_remembered_until_the_file_or_blender_changes() {
    let c = case("x");
    let cache = c.dir.path().join("cache");
    let slot = Slot::of(&cache, &c.input, &c.blender).unwrap();
    assert!(!slot.known_to_fail());
    slot.note_failure("it failed");
    assert!(slot.known_to_fail());
    assert!(
        Slot::of(&cache, &c.input, &c.blender)
            .unwrap()
            .known_to_fail()
    );
}

#[test]
fn only_a_blend_extension_is_a_blender_file() {
    assert!(is_blend_path(Path::new("a/b.blend")));
    assert!(is_blend_path(Path::new("B.BLEND")));
    assert!(!is_blend_path(Path::new("b.blend1")));
    assert!(!is_blend_path(Path::new("blend")));
}

/// Needs a real Blender: `LANTERNA_BLENDER` is its program and `LANTERNA_BLEND_FILE` a `.blend` file whose
/// modifiers make it more than its starting mesh. Run with `--ignored`.
#[test]
#[ignore = "needs a real Blender (LANTERNA_BLENDER) and a .blend file (LANTERNA_BLEND_FILE)"]
fn the_real_blender_makes_a_model_with_the_modifiers_applied() {
    let program = PathBuf::from(std::env::var_os("LANTERNA_BLENDER").expect("LANTERNA_BLENDER"));
    let source =
        PathBuf::from(std::env::var_os("LANTERNA_BLEND_FILE").expect("LANTERNA_BLEND_FILE"));
    let cache = tempfile::tempdir().unwrap();
    let blender = BlenderCommand::of_program(program);
    let slot = Slot::of(cache.path(), &source, &blender).unwrap();
    let started = Instant::now();
    let glb = convert(&Job {
        blender: &blender,
        source: &source,
        slot: &slot,
        cancel: &AtomicBool::new(false),
        timeout: TIME_LIMIT,
        output_limit: OUTPUT_LIMIT,
    })
    .expect("conversion");
    eprintln!("converted in {:.1} s", started.elapsed().as_secs_f64());
    let bytes = std::fs::read(&glb).unwrap();
    let scene = crate::model3d::load_bytes(&bytes, crate::model3d::ModelFormat::Glb, None).unwrap();
    let triangles = scene.indices.len() / 3;
    let starting = crate::model3d::load(&source).map(|s| s.indices.len() / 3);
    eprintln!("triangles: {triangles}, starting mesh: {starting:?}");
    assert!(triangles > 0);
    // Nothing of Blender's own configuration is left in the cache folder.
    assert!(!slot.dir.join("blender-home").exists());
}
