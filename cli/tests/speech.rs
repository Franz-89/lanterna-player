//! `subtitles` and `transcribe` as they are run, with the real libmpv and ffmpeg, stand-in speech
//! and translation servers (`examples/fake_engine.rs`) and model files of the right size that hold
//! nothing. Skipped without libmpv or ffmpeg (`LANTERNA_MPV_DLL`, `LANTERNA_TEST_FFMPEG`).

#[path = "common/media.rs"]
mod media;
#[allow(dead_code)]
#[path = "../../core/tests/common/mpv.rs"]
mod mpv;
#[allow(dead_code)]
#[path = "../../core/tests/common/paths.rs"]
mod paths;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use lanterna_core::speech::catalog::{
    Component, HY_MT3_ACCURATE, HY_MT3_LIGHT, LEGACY_TRANSLATION_FILES, WHISPER_SMALL,
    WHISPER_TURBO, megabytes,
};
use serde_json::{Value, json};

const HELLO: &str = "Hello there, how are you?|I am fine, thank you.|Good to hear";

/// The stand-in server, which `cargo test` builds with the examples.
fn fake_engine() -> PathBuf {
    let built = Path::new(env!("CARGO_BIN_EXE_lanterna-cli"))
        .with_file_name("examples")
        .join(format!("fake_engine{}", std::env::consts::EXE_SUFFIX));
    assert!(
        built.is_file(),
        "build it: cargo build --examples -p lanterna-cli"
    );
    built
}

struct Setup {
    dir: tempfile::TempDir,
    mpv: PathBuf,
    ffmpeg: PathBuf,
}

impl Setup {
    /// A profile with the small speech model and the light translation model installed.
    fn new() -> Option<Setup> {
        let setup = Setup {
            mpv: mpv::dll()?,
            ffmpeg: paths::ffmpeg()?,
            dir: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(setup.path("profile")).unwrap();
        std::fs::create_dir_all(setup.path("fake")).unwrap();
        std::fs::write(
            setup.path("profile/settings.toml"),
            "speech_model = \"fast\"\ntranslation_choice = \"light\"\n\
             audio_languages = [\"it\", \"en\"]\n",
        )
        .unwrap();
        Some(setup)
    }

    fn install(&self, component: &Component) {
        let file = component.main_file(&self.path("profile/models"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        // Of the size the app looks for, and empty on the disk.
        let placeholder = std::fs::File::create(&file).unwrap();
        // NTFS takes the whole size on the disk unless the file is marked sparse first.
        #[cfg(windows)]
        let _ = Command::new("fsutil")
            .args(["sparse", "setflag"])
            .arg(&file)
            .output();
        placeholder.set_len(component.size).unwrap();
    }

    fn with_models() -> Option<Setup> {
        let setup = Setup::new()?;
        setup.install(&WHISPER_SMALL);
        Some(setup)
    }

    /// [`Setup::with_models`] and the translation model.
    fn to_translate() -> Option<Setup> {
        let setup = Setup::with_models()?;
        setup.install(&HY_MT3_LIGHT);
        Some(setup)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lanterna-cli"));
        command
            .args(args)
            .arg("--profile-dir")
            .arg(self.path("profile"))
            .current_dir(self.dir.path())
            .env("LANTERNA_MPV_DLL", &self.mpv)
            .env("LANTERNA_FFMPEG", &self.ffmpeg)
            .env("LANTERNA_WHISPER_SERVER", fake_engine())
            .env("LANTERNA_LLAMA_SERVER", fake_engine())
            .env("LANTERNA_DEBUG_VRAM_GIB", "16")
            .env_remove("LANTERNA_MODELS_DIR")
            .env("FAKE_DIR", self.path("fake"))
            .env("FAKE_LINES", HELLO)
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Runs, and expects the command to end well.
    #[track_caller]
    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {}", said(&out));
        String::from_utf8(out.stdout).unwrap()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }

    /// How many servers were started.
    fn started(&self) -> usize {
        std::fs::read_to_string(self.path("fake/started")).map_or(0, |all| all.lines().count())
    }

    /// The files of the test's own folder, in name order.
    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.dir.path())
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_type().unwrap().is_file())
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn said(out: &Output) -> String {
    format!(
        "{:?}\n{}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn subtitles_are_written_beside_the_video_and_reused() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::mkv(&setup.path("film.mkv"), 8, &["eng"]);
    assert_eq!(setup.ok(&["subtitles", "film.mkv"]), "film.en.srt\n");
    let srt = setup.read("film.en.srt");
    assert_eq!(srt.matches("-->").count(), 3, "{srt}");
    assert!(srt.contains("I am fine, thank you."));
    assert_eq!(setup.started(), 1);
    let written = std::fs::metadata(setup.path("film.en.srt")).unwrap();
    assert_eq!(setup.ok(&["subtitles", "film.mkv"]), "film.en.srt\n");
    assert_eq!(setup.started(), 1, "the cache is used");
    assert_eq!(setup.files(), ["film.en.srt", "film.mkv"]);
    let again = std::fs::metadata(setup.path("film.en.srt")).unwrap();
    assert_eq!(written.modified().unwrap(), again.modified().unwrap());
}

#[test]
fn a_translation_writes_only_the_translated_file_and_replaces_nothing() {
    let Some(setup) = Setup::to_translate() else {
        return;
    };
    let old = setup
        .path("profile/models/translation")
        .join(LEGACY_TRANSLATION_FILES[0]);
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, "an old model").unwrap();
    media::mkv(&setup.path("film.mkv"), 8, &["eng"]);
    let args = ["subtitles", "film.mkv", "--translate", "it"];
    assert_eq!(setup.ok(&args), "film.it.srt\n");
    assert_eq!(setup.files(), ["film.it.srt", "film.mkv"]);
    assert!(setup.read("film.it.srt").contains("IT: I am fine"));
    assert!(old.is_file(), "an old model is never deleted");
    let servers = setup.started();
    assert_eq!(setup.ok(&args), "film.it.srt\n");
    assert_eq!(setup.started(), servers, "the saved translation is used");

    std::fs::write(setup.path("film.it.srt"), "someone's own").unwrap();
    assert_eq!(setup.ok(&args), "film.it.ai.srt\n");
    assert_eq!(setup.read("film.it.srt"), "someone's own");
    assert!(setup.read("film.it.ai.srt").contains("IT: "));
}

#[test]
fn a_translation_into_the_language_spoken_is_the_original() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let out = setup.ok(&["subtitles", "memo.wav", "--translate", "en", "--json"]);
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["failed"], json!([]));
    let [file] = out["files"].as_array().unwrap().as_slice() else {
        panic!("{out}");
    };
    assert_eq!(file["language"], "en");
    assert_eq!(file["translated_from"], Value::Null);
    // Whole paths. A folder has more names than one (a link on a Mac, a short name on Windows), so
    // the files are compared where the disk says they are.
    for (what, name) in [("source", "memo.wav"), ("output", "memo.en.srt")] {
        let said = Path::new(file[what].as_str().unwrap());
        assert!(said.is_absolute(), "{said:?}");
        let there = setup.path(name).canonicalize().unwrap();
        assert_eq!(said.canonicalize().unwrap(), there);
    }
    assert_eq!(setup.started(), 1, "no translation server");
}

#[test]
fn a_file_of_unknown_duration_fails_at_once() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::mkv(&setup.path("film.mkv"), 0, &["eng"]);
    let began = Instant::now();
    let out = setup.run(&["subtitles", "film.mkv"]);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("duration"), "{}", said(&out));
    assert!(began.elapsed() < Duration::from_secs(20));
    assert_eq!(setup.started(), 0);
}

#[test]
fn nobody_speaking_is_said_and_writes_nothing() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let out = setup
        .command(&["subtitles", "memo.wav"])
        .env("FAKE_LINES", "")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert!(said(&out).contains("no speech"), "{}", said(&out));
    assert!(out.stdout.is_empty());
    assert_eq!(setup.files(), ["memo.wav"]);
}

#[test]
fn without_a_terminal_and_without_yes_nothing_is_downloaded() {
    let Some(setup) = Setup::new() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    media::wav(&setup.path("other.wav"), 8);
    let out = setup.run(&["subtitles", "memo.wav", "other.wav"]);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    let told = String::from_utf8_lossy(&out.stderr);
    assert!(told.contains("Total") && told.contains("MB"), "{told}");
    assert_eq!(told.matches("Total").count(), 1, "asked once: {told}");
    assert!(told.contains("--yes"), "{told}");
    assert!(out.stdout.is_empty());
    assert_eq!(setup.started(), 0);
    assert!(
        !WHISPER_SMALL
            .main_file(&setup.path("profile/models"))
            .exists()
    );
    assert!(
        !WHISPER_TURBO
            .main_file(&setup.path("profile/models"))
            .exists()
    );
    assert!(
        !HY_MT3_ACCURATE
            .main_file(&setup.path("profile/models"))
            .exists()
    );
}

/// Whoever says yes to the first download knows of the bigger one.
#[test]
fn every_download_of_a_translation_is_told_at_once_and_before_any_work() {
    let Some(setup) = Setup::new() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let told = |setup: &Setup, args: &[&str]| {
        let out = setup.run(args);
        assert_eq!(out.status.code(), Some(1), "{}", said(&out));
        assert!(out.stdout.is_empty());
        assert_eq!(setup.started(), 0, "no work before the answer");
        String::from_utf8(out.stderr).unwrap()
    };
    let megabytes = |parts: &[u64]| format!("{} MB", megabytes(parts.iter().sum()));
    let (speech, translation) = (WHISPER_SMALL.size, HY_MT3_LIGHT.size);

    let both = told(&setup, &["transcribe", "memo.wav", "--translate", "it"]);
    for size in [&[speech][..], &[translation], &[speech, translation]] {
        assert!(both.contains(&megabytes(size)), "{both}");
    }
    assert_eq!(both.matches("--yes").count(), 1, "one question: {both}");

    // Spoken in the target already: there is nothing to translate.
    let alone = [
        "transcribe",
        "memo.wav",
        "--language",
        "it",
        "--translate",
        "it",
    ];
    let alone = told(&setup, &alone);
    assert!(!alone.contains(&megabytes(&[translation])), "{alone}");
}

/// The speech may be in the target already, so a script goes on as far as it can.
#[test]
fn a_script_is_stopped_by_the_translation_only_when_it_needs_it() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let out = setup.run(&["transcribe", "memo.wav", "--translate", "it"]);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    let told = String::from_utf8_lossy(&out.stderr);
    let size = format!("{} MB", megabytes(HY_MT3_LIGHT.size));
    assert!(told.contains(&size), "{told}");
    assert_eq!(
        setup.started(),
        1,
        "the recognition, kept for the next time"
    );
}

#[test]
fn a_transcript_is_written_beside_the_original_and_only_its_path_is_shown() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let lines = "Perché è così, città?|これは日本語の文章です。";
    let out = setup
        .command(&["transcribe", "memo.wav"])
        .env("FAKE_LINES", lines)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "memo.en.txt\n");
    let text = setup.read("memo.en.txt");
    for part in ["Perché è così, città?", "これは日本語の文章です。"] {
        assert!(text.contains(part), "{text}");
        assert!(!said(&out).contains(part), "{}", said(&out));
    }
    // Another kind of file from the same entry.
    assert_eq!(
        setup.ok(&["transcribe", "memo.wav", "--format", "srt"]),
        "memo.en.srt\n"
    );
    assert!(setup.read("memo.en.srt").contains("-->"));
    assert_eq!(setup.started(), 1);
}

#[test]
fn several_files_go_on_after_a_failure_and_never_replace() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    media::wav(&setup.path("other.wav"), 8);
    std::fs::write(setup.path("broken.wav"), "not sound").unwrap();
    std::fs::write(setup.path("memo.en.txt"), "mine").unwrap();
    let out = setup.run(&["transcribe", "memo.wav", "broken.wav", "other.wav"]);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "memo.en.ai.txt\nother.en.txt\n"
    );
    assert!(said(&out).contains("broken.wav"), "{}", said(&out));
    assert_eq!(setup.read("memo.en.txt"), "mine");
}

#[test]
fn a_translated_transcript_is_the_only_file_in_the_folder_asked_for() {
    let Some(setup) = Setup::to_translate() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let out = setup.run(&[
        "transcribe",
        "memo.wav",
        "--translate",
        "it",
        "--out",
        "texts/new",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let made = Path::new("texts/new").join("memo.it.txt");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("{}\n", made.display())
    );
    assert!(!said(&out).contains("fine"), "{}", said(&out));
    assert_only_translated(&setup.read("texts/new/memo.it.txt"));
    assert_eq!(setup.files(), ["memo.wav"]);
    assert_eq!(
        std::fs::read_dir(setup.path("texts/new")).unwrap().count(),
        1
    );
}

/// Every line of text is a translated one: the stand-in puts `IT: ` before what it translates.
#[track_caller]
fn assert_only_translated(text: &str) {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.contains("-->") && line.parse::<u32>().is_err())
        .collect();
    assert!(!lines.is_empty(), "{text}");
    assert!(lines.iter().all(|line| line.starts_with("IT: ")), "{text}");
}

#[test]
fn a_translated_transcript_with_times_holds_the_translation_alone() {
    let Some(setup) = Setup::to_translate() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let args = [
        "transcribe",
        "memo.wav",
        "--translate",
        "it",
        "--format",
        "srt",
    ];
    assert_eq!(setup.ok(&args), "memo.it.srt\n");
    let text = setup.read("memo.it.srt");
    assert!(text.contains("-->"), "{text}");
    assert_only_translated(&text);
}

#[test]
fn a_file_written_in_two_ways_is_heard_once() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let dotted = format!(".{}memo.wav", std::path::MAIN_SEPARATOR);
    assert_eq!(
        setup.ok(&["transcribe", "memo.wav", &dotted]),
        "memo.en.txt\n"
    );
}

#[cfg(unix)]
#[test]
fn a_name_too_long_for_the_new_file_is_said_before_any_work() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    let name = format!("{}.wav", "a".repeat(245));
    media::wav(&setup.path(&name), 8);
    let out = setup.run(&["transcribe", &name]);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("too long"), "{}", said(&out));
    assert_eq!(setup.started(), 0);
    assert_eq!(setup.files(), [name]);
}

#[test]
fn a_failure_of_the_whole_command_is_in_the_document_too() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    let document = |out: Output, reason: &str| {
        assert_eq!(out.status.code(), Some(1), "{}", said(&out));
        let document: Value =
            serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", said(&out)));
        assert_eq!(document["files"], json!([]));
        assert_eq!(document["failed"][0]["source"], Value::Null);
        assert_eq!(document["failed"][0]["reason"], reason);
    };
    for command in ["subtitles", "transcribe"] {
        let out = setup
            .command(&[command, "memo.wav", "--json"])
            .env("LANTERNA_MPV_DLL", setup.path("gone"))
            .output()
            .unwrap();
        document(out, "libmpv");
        let out = setup.run(&[command, "memo.wav", "--out", "memo.wav/in", "--json"]);
        document(out, "out_folder");
    }
    assert_eq!(setup.started(), 0);
}

#[test]
fn subtitles_and_a_transcript_of_one_video_have_lines_of_their_own() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::mkv(&setup.path("film.mkv"), 8, &["eng"]);
    // Pieces of one sentence: a transcript joins them, subtitles keep them as heard.
    let pieces = "we walked along the river|all through the day|and then went home";
    let run = |args: &[&str]| {
        let out = setup
            .command(args)
            .env("FAKE_LINES", pieces)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    };
    run(&["subtitles", "film.mkv"]);
    run(&["transcribe", "film.mkv", "--format", "srt", "--out", "text"]);
    let subtitles = setup.read("film.en.srt");
    let transcript = setup.read("text/film.en.srt");
    assert_ne!(subtitles, transcript);
    assert_eq!(setup.started(), 2, "two entries of the cache");
}

#[test]
fn any_language_of_whisper_names_the_file() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    assert_eq!(
        setup.ok(&["transcribe", "memo.wav", "--language", "cat"]),
        "memo.ca.txt\n"
    );
    // Found out from the audio, named in full by the server.
    let out = setup
        .command(&["subtitles", "memo.wav"])
        .env("FAKE_LANGUAGE", "welsh")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "memo.cy.srt\n");
}

#[test]
fn the_audio_track_asked_for_is_checked() {
    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::mkv(&setup.path("film.mkv"), 4, &["eng", "ita"]);
    let out = setup.run(&["subtitles", "film.mkv", "--track", "3"]);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("it has 2"), "{}", said(&out));
    // The preferred language is Italian: the second track, the same entry as `--track 2`.
    setup.ok(&["subtitles", "film.mkv"]);
    setup.ok(&["subtitles", "film.mkv", "--track", "2"]);
    assert_eq!(setup.started(), 1);
    setup.ok(&["subtitles", "film.mkv", "--track", "1"]);
    assert_eq!(setup.started(), 2);
}

#[cfg(unix)]
#[test]
fn a_folder_that_takes_no_file_is_said_before_any_work() {
    use std::os::unix::fs::PermissionsExt;

    let Some(setup) = Setup::with_models() else {
        return;
    };
    std::fs::create_dir(setup.path("locked")).unwrap();
    media::wav(&setup.path("locked/memo.wav"), 8);
    let lock = |mode| {
        std::fs::set_permissions(setup.path("locked"), std::fs::Permissions::from_mode(mode))
            .unwrap();
    };
    lock(0o555);
    let out = setup.run(&["subtitles", "locked/memo.wav"]);
    lock(0o755);
    assert_eq!(out.status.code(), Some(1), "{}", said(&out));
    assert!(said(&out).contains("cannot write"), "{}", said(&out));
    assert_eq!(setup.started(), 0);
}

/// Ctrl+C in a terminal signals the whole group of the command: its server too.
#[cfg(unix)]
#[test]
fn ctrl_c_ends_the_server_and_writes_nothing() {
    use std::os::unix::process::CommandExt;

    let Some(setup) = Setup::with_models() else {
        return;
    };
    media::wav(&setup.path("memo.wav"), 8);
    media::wav(&setup.path("other.wav"), 8);
    let signal = |args: &[&str]| Command::new("kill").args(args).status().unwrap().success();
    for group in [true, false] {
        let _ = std::fs::remove_dir_all(setup.path("fake"));
        std::fs::create_dir(setup.path("fake")).unwrap();
        let mut child = setup
            .command(&["subtitles", "memo.wav", "other.wav"])
            .env("FAKE_HANG", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        let began = Instant::now();
        while !setup.path("fake/asked").exists() {
            assert!(began.elapsed() < Duration::from_secs(60), "no recognition");
            std::thread::sleep(Duration::from_millis(50));
        }
        let pid = child.id();
        let target = if group {
            format!("-{pid}")
        } else {
            pid.to_string()
        };
        assert!(signal(&["-INT", "--", &target]));
        let began = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if began.elapsed() > Duration::from_secs(30) {
                let _ = child.kill();
                panic!("the command did not stop");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(130), "{}", said(&out));
        assert!(out.stdout.is_empty(), "{}", said(&out));
        assert_eq!(setup.files(), ["memo.wav", "other.wav"]);
        for server in setup.read("fake/pids").lines() {
            assert!(!signal(&["-0", server]), "server {server} is still there");
        }
    }
}
