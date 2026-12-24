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
            memory_limit: u64::MAX,
        })
    }

    fn convert_with_memory(
        &self,
        cancel: &AtomicBool,
        timeout: Duration,
        memory_limit: u64,
    ) -> std::result::Result<PathBuf, Failure> {
        convert(&Job {
            blender: &self.blender,
            source: &self.input,
            slot: &self.slot(),
            cancel,
            timeout,
            output_limit: OUTPUT_LIMIT,
            memory_limit,
        })
    }

    fn slot(&self) -> Slot {
        Slot::of(&self.dir.path().join("cache"), &self.input, &self.blender).unwrap()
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

const SECONDS: Duration = Duration::from_secs(300);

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
    let input = run::plain_absolute(&c.input).to_string_lossy().into_owned();
    assert!(at("--disable-autoexec") < at(&input));
    assert!(at("--python-exit-code") < at(&input));
    assert!(at("-P") < at("--"));
    // The script that watches the parent comes before the file is read (not where the system or
    // Flatpak does it), the one that writes the model after.
    let scripts: Vec<usize> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| **a == "-P")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(scripts.len(), if cfg!(unix) { 2 } else { 1 }, "{args:?}");
    assert_eq!(scripts[0] < at(&input), cfg!(unix), "{args:?}");
    assert!(*scripts.last().unwrap() > at(&input));
    // Blender starts in the folder of the run, never in the folder of the model.
    let cwd = seen
        .lines()
        .find_map(|l| l.strip_prefix("cwd "))
        .map(PathBuf::from)
        .unwrap();
    // The system may tell the folder by its real name (the temporary folder of macOS is a link).
    let real = c.dir.path().canonicalize().unwrap();
    assert!(
        [c.dir.path(), &real]
            .iter()
            .any(|root| cwd.starts_with(root.join("cache"))),
        "{cwd:?}"
    );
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
        None,
        Path::new("s.py"),
        Path::new("o.glb"),
    );
    assert!(!args.iter().any(|a| a == "--offline-mode"));
    // A version that is not known gets no option an old Blender would take for a file to open.
    let unknown = BlenderCommand::of_program(dir.path().join("none.exe"));
    let args = blender_arguments(
        &unknown,
        Path::new("in.blend"),
        None,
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
    // Only the note that it failed is left, no output and no folder of the run.
    let slot = c.slot();
    assert!(slot.known_to_fail() && slot.cached().is_none());
    assert_eq!(std::fs::read_dir(&slot.dir).unwrap().count(), 1);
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
    assert_eq!(
        c.convert(&AtomicBool::new(false), SECONDS, 1 << 20)
            .unwrap_err(),
        Failure::TooBig(1 << 20)
    );
}

#[test]
fn a_blender_that_hangs_is_stopped_at_the_time_limit() {
    let c = case("hang");
    let err = c
        .convert(
            &AtomicBool::new(false),
            Duration::from_millis(400),
            OUTPUT_LIMIT,
        )
        .unwrap_err();
    assert_eq!(err, Failure::TimedOut(Duration::from_millis(400)));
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
    });
    let err = c.convert(&cancel, SECONDS, OUTPUT_LIMIT).unwrap_err();
    helper.join().unwrap();
    assert_eq!(err, Failure::Cancelled);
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

/// What a failed run leaves in the memory of the slot, for every way a run can end.
#[test]
fn only_a_failure_about_the_file_is_remembered() {
    // Blender ended with an error, or wrote nothing: about the file.
    for script in ["fail", "nothing"] {
        let c = case(script);
        assert!(
            c.convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
                .unwrap_err()
                .is_about_the_file()
        );
        assert!(c.slot().known_to_fail(), "{script}");
    }
    // Too long.
    let c = case("hang");
    let err = c
        .convert(
            &AtomicBool::new(false),
            Duration::from_millis(300),
            OUTPUT_LIMIT,
        )
        .unwrap_err();
    assert!(matches!(err, Failure::TimedOut(_)));
    assert!(!c.slot().known_to_fail(), "timeout");
    // Too much written.
    let c = case("huge");
    let err = c
        .convert(&AtomicBool::new(false), SECONDS, 1 << 20)
        .unwrap_err();
    assert!(matches!(err, Failure::TooBig(_)));
    assert!(!c.slot().known_to_fail(), "too big");
    // Too much memory.
    let c = case("mem");
    let err = c
        .convert_with_memory(&AtomicBool::new(false), SECONDS, 24 << 20)
        .unwrap_err();
    assert!(matches!(err, Failure::OutOfMemory(_)), "{err:?}");
    assert!(!c.slot().known_to_fail(), "memory");
    assert_stopped(&c);
    // Not started.
    let mut c = case("ok x");
    c.blender = BlenderCommand::of_program(c.dir.path().join("missing-blender"));
    assert!(matches!(
        c.convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
            .unwrap_err(),
        Failure::Spawn(_)
    ));
    assert!(!c.slot().known_to_fail(), "spawn");
    // Cancelled, before it starts.
    let c = case("hang");
    assert_eq!(
        c.convert(&AtomicBool::new(true), SECONDS, OUTPUT_LIMIT)
            .unwrap_err(),
        Failure::Cancelled
    );
    assert!(!c.slot().known_to_fail(), "cancelled");
    // The cache cannot be used (its place is a file).
    let c = case("ok x");
    std::fs::write(c.dir.path().join("cache"), b"not a folder").unwrap();
    let err = c
        .convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
        .unwrap_err();
    assert!(matches!(err, Failure::Io(_)), "{err:?}");
    assert!(!err.is_about_the_file());
    assert!(!c.slot().known_to_fail(), "io");
    assert!(!Failure::StoreOutput.is_about_the_file());
}

/// The Store Blender whose output cannot be found is not started again for the file in this run of
/// the app, and nothing is written on disk.
#[test]
fn a_missing_store_output_is_remembered_in_memory_only() {
    let c = case("ok x");
    let slot = c.slot();
    assert!(!slot.known_to_fail());
    slot.note_store_miss();
    assert!(slot.known_to_fail());
    assert!(!slot.dir.join(slot.failed.file_name().unwrap()).exists());
}

/// A run that is cancelled while Blender works is not remembered either.
#[test]
fn a_cancelled_run_is_not_remembered() {
    let c = case("hang");
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let beat = PathBuf::from(format!("{}.beat", c.input.display()));
    let helper = std::thread::spawn(move || {
        while !beat.is_file() {
            std::thread::sleep(Duration::from_millis(5));
        }
        flag.store(true, Ordering::SeqCst);
    });
    assert_eq!(
        c.convert(&cancel, SECONDS, OUTPUT_LIMIT).unwrap_err(),
        Failure::Cancelled
    );
    helper.join().unwrap();
    assert!(!c.slot().known_to_fail());
}

#[test]
fn a_run_cleans_up_only_its_own_folder() {
    let c = case("");
    let glb = some_glb(c.dir.path());
    std::fs::write(
        &c.input,
        format!("ok {}", glb.display().to_string().replace('\\', "/")),
    )
    .unwrap();
    // The folder of another run (still working, or one that was cancelled) is not touched.
    let slot = c.slot();
    let other = slot.dir.join(format!("{}.1-1.tmp", run::HOME_PREFIX));
    std::fs::create_dir_all(other.join("config")).unwrap();
    std::fs::write(other.join("convert.py"), b"script of another run").unwrap();
    c.convert(&AtomicBool::new(false), SECONDS, OUTPUT_LIMIT)
        .unwrap();
    assert_eq!(
        std::fs::read(other.join("convert.py")).unwrap(),
        b"script of another run"
    );
    // The home of this run is named by the run.
    let seen = c.seen();
    let cwd = seen.lines().find_map(|l| l.strip_prefix("cwd ")).unwrap();
    assert_ne!(Path::new(cwd), other);
}

#[test]
fn a_flatpak_blender_ends_with_us_by_flatpak_and_is_not_told_our_pid() {
    let options = run::flatpak_options(
        "org.blender.Blender",
        Path::new("/home/me/models/a.blend"),
        Path::new("/home/me/.cache/lanterna/models/k"),
        Path::new("/home/me/.cache/lanterna/models/k/blender-home.1-1.tmp"),
    );
    assert_eq!(options[..2], ["run", "--die-with-parent"]);
    assert_eq!(options.last().unwrap(), "org.blender.Blender");
    assert!(options.contains(&"--filesystem=/home/me/models:ro".to_string()));
    assert!(
        options
            .iter()
            .any(|o| o.starts_with("--env=BLENDER_USER_CONFIG="))
    );
    assert!(!options.iter().any(|o| o.contains("LANTERNA_PARENT_PID")));
}

#[test]
fn a_file_is_given_by_a_plain_absolute_path() {
    assert_eq!(
        run::without_verbatim_prefix(r"\\?\C:\Users\a\b.blend").as_deref(),
        Some(r"C:\Users\a\b.blend")
    );
    assert_eq!(
        run::without_verbatim_prefix(r"\\?\UNC\server\share\b.blend").as_deref(),
        Some(r"\\server\share\b.blend")
    );
    assert_eq!(run::without_verbatim_prefix(r"C:\Users\b.blend"), None);
    assert_eq!(run::without_verbatim_prefix("/home/a/b.blend"), None);
    assert!(run::plain_absolute(Path::new("some.blend")).is_absolute());
}

#[cfg(windows)]
#[test]
fn the_package_of_the_store_blender_is_looked_into_for_a_missing_model() {
    assert!(run::is_store_program(Path::new(
        r"C:\Users\a\AppData\Local\Microsoft\WindowsApps\blender.exe"
    )));
    assert!(run::is_store_program(Path::new(
        r"C:\Program Files\WindowsApps\BlenderFoundation.Blender_1_x64\blender.exe"
    )));
    assert!(!run::is_store_program(Path::new(
        r"C:\Program Files\Blender Foundation\Blender 5.3\blender.exe"
    )));
    let local = tempfile::tempdir().unwrap();
    let output = local.path().join("Lanterna").join("cache").join("m.glb");
    assert_eq!(run::store_copy_of(&output, local.path()), None);
    let private = local
        .path()
        .join("Packages")
        .join("BlenderFoundation.Blender_3zy_x64")
        .join("LocalCache")
        .join("Local")
        .join("Lanterna")
        .join("cache");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("m.glb"), b"glb").unwrap();
    assert_eq!(
        run::store_copy_of(&output, local.path()),
        Some(private.join("m.glb"))
    );
    // A model under another folder than the local data is not looked for.
    assert_eq!(
        run::store_copy_of(Path::new("/elsewhere/m.glb"), local.path()),
        None
    );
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
        memory_limit: memory_limit(),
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
    assert!(
        !std::fs::read_dir(&slot.dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("blender-home"))
    );
}
