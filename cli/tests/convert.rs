//! `convert` with the real libmpv and `ffmpeg` (skipped when one of them is missing).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use lanterna_cli::args::{Cli, Command as Asked};

#[allow(dead_code)]
#[path = "../../core/tests/common/mpv.rs"]
mod mpv;
#[allow(dead_code)]
#[path = "../../core/tests/common/paths.rs"]
mod paths;

const LONGEST: Duration = Duration::from_secs(120);

/// The `ffmpeg` and the libmpv the tests run with.
#[derive(Clone)]
struct Tools {
    ffmpeg: PathBuf,
    libmpv: PathBuf,
}

fn tools() -> Option<Tools> {
    Some(Tools {
        ffmpeg: paths::ffmpeg()?,
        libmpv: mpv::dll()?,
    })
}

/// A folder of its own with the profile of the command inside it.
struct Place(tempfile::TempDir);

impl Place {
    fn new() -> Place {
        Place(tempfile::tempdir().unwrap())
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn command(&self, tools: &Tools, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lanterna-cli"));
        command
            .args(args)
            .args(["--profile-dir", ".profile"])
            .current_dir(self.path())
            .env("LANTERNA_FFMPEG", &tools.ffmpeg)
            .env("LANTERNA_MPV_DLL", &tools.libmpv)
            .stdin(Stdio::null());
        command
    }

    fn convert(&self, tools: &Tools, args: &[&str]) -> Output {
        self.command(tools, &[&["convert"], args].concat())
            .output()
            .unwrap()
    }

    /// The names of everything in the folder, hidden files too, without the profile.
    fn names(&self, folder: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.path().join(folder))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != ".profile")
            .collect();
        names.sort();
        names
    }
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[track_caller]
fn ended(out: &Output, code: i32) {
    assert_eq!(
        out.status.code(),
        Some(code),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A picture of one colour, as a 24-bit BMP made by hand: the bundled `ffmpeg` has no source of
/// its own.
fn bmp(path: &Path) {
    let (width, height) = (64u32, 48u32);
    let data = width * 3 * height;
    let mut bmp = Vec::new();
    bmp.extend(b"BM");
    for field in [54 + data, 0, 54, 40, width, height, 0x0018_0001, 0, data] {
        bmp.extend(field.to_le_bytes());
    }
    bmp.resize(54, 0);
    bmp.extend([30, 120, 200].repeat((width * height) as usize));
    fs::write(path, bmp).unwrap();
}

/// A 48 kHz 16-bit stereo WAV file of `seconds` of noise.
fn wav(path: &Path, seconds: u32) {
    let data = seconds * 192_000;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for field in [16, 0x0002_0001, 48_000, 192_000, 0x0010_0004_u32] {
        wav.extend(field.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    let mut state = 1u32;
    for _ in 0..data / 2 {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        wav.extend(((state >> 18) as i16).to_le_bytes());
    }
    fs::write(path, wav).unwrap();
}

#[test]
fn a_picture_beside_its_original_and_never_over_another() {
    let Some(tools) = tools() else { return };
    let place = Place::new();
    bmp(&place.path().join("città 日本.bmp"));
    let first = place.convert(&tools, &["città 日本.bmp", "--to", "jpg"]);
    ended(&first, 0);
    assert_eq!(text(&first.stdout), "città 日本.jpg\n");
    assert!(text(&first.stderr).contains("1 converted"));
    let second = place.convert(&tools, &["città 日本.bmp", "--to", "jpg"]);
    ended(&second, 0);
    assert_eq!(text(&second.stdout), "città 日本 (2).jpg\n");
    assert_eq!(
        place.names(""),
        ["città 日本 (2).jpg", "città 日本.bmp", "città 日本.jpg"]
    );
}

#[test]
fn the_folder_asked_for_is_made() {
    let Some(tools) = tools() else { return };
    let place = Place::new();
    bmp(&place.path().join("a.bmp"));
    let out = place.convert(&tools, &["a.bmp", "--to", "jpg", "--out", "new/deeper"]);
    ended(&out, 0);
    let made = Path::new("new/deeper").join("a.jpg");
    assert_eq!(text(&out.stdout), format!("{}\n", made.display()));
    assert!(place.path().join(made).is_file());
}

#[test]
fn a_folder_that_cannot_be_made() {
    let Some(tools) = tools() else { return };
    let place = Place::new();
    bmp(&place.path().join("a.bmp"));
    let out = place.convert(&tools, &["a.bmp", "--to", "jpg", "--out", "a.bmp/in"]);
    ended(&out, 1);
    assert_eq!(text(&out.stdout), "");
    assert_eq!(text(&out.stderr).lines().count(), 1, "{out:?}");
    assert!(text(&out.stderr).contains("cannot create the folder"));

    let args = ["a.bmp", "--to", "jpg", "--out", "a.bmp/in", "--json"];
    let out = place.convert(&tools, &args);
    ended(&out, 1);
    let document: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let failed = &document["failed"][0];
    assert_eq!(failed["source"], serde_json::Value::Null);
    assert_eq!(failed["reason"], "out_folder");
    assert!(
        failed["message"]
            .as_str()
            .unwrap()
            .contains("cannot create the folder")
    );
    assert_eq!(document["made"], serde_json::json!([]));
    assert_eq!(document["left"], 1);
}

#[test]
fn what_cannot_become_the_format() {
    let Some(tools) = tools() else { return };
    let place = Place::new();
    let folder = place.path().join("in");
    fs::create_dir(&folder).unwrap();
    bmp(&folder.join("a.bmp"));
    wav(&folder.join("b.wav"), 1);
    fs::write(folder.join("notes.txt"), "words").unwrap();

    // Named: a failure, and the others are converted all the same.
    let out = place.convert(
        &tools,
        &[
            "in/b.wav",
            "in/notes.txt",
            "in/a.bmp",
            "--to",
            "jpg",
            "--json",
        ],
    );
    ended(&out, 1);
    let said: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(said["made"].as_array().unwrap().len(), 1, "{said}");
    let failed = said["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 2, "{said}");
    assert!(failed[0]["source"].as_str().unwrap().ends_with("b.wav"));
    assert_eq!(failed[0]["reason"], "convert_error");
    assert_eq!(failed[0]["message"], "a sound file cannot become JPG");
    assert_eq!(failed[1]["reason"], "convert_unreadable");
    assert!(Path::new(failed[0]["source"].as_str().unwrap()).is_absolute());
    assert!(Path::new(said["made"][0].as_str().unwrap()).is_absolute());
    assert_eq!(said["cancelled"], false);
    assert_eq!(said["left"], 0);
    assert_eq!(said["skipped"], 0);
    assert_eq!(said["lost"].as_array().unwrap().len(), 0);

    // Found in a folder: left out and counted.
    fs::remove_file(folder.join("a.jpg")).unwrap();
    let out = place.convert(&tools, &["in", "--to", "jpg"]);
    ended(&out, 0);
    assert_eq!(
        text(&out.stdout),
        format!("{}\n", Path::new("in").join("a.jpg").display())
    );
    let said = text(&out.stderr);
    assert!(said.contains("1 converted"), "{said}");
    assert!(said.contains("1 of another kind left out"), "{said}");

    // Already in the format: done.
    let out = place.convert(&tools, &["in/a.jpg", "--to", "jpg"]);
    ended(&out, 0);
    assert_eq!(text(&out.stdout), "");
    assert!(text(&out.stderr).contains("1 already in this format"));
}

#[test]
fn a_damaged_file_and_a_sound_file() {
    let Some(tools) = tools() else { return };
    let place = Place::new();
    wav(&place.path().join("good.wav"), 1);
    fs::write(place.path().join("bad.wav"), "not a sound").unwrap();
    let out = place.convert(&tools, &["bad.wav", "good.wav", "--to", "flac"]);
    ended(&out, 1);
    assert_eq!(text(&out.stdout), "good.flac\n");
    let said = text(&out.stderr);
    assert!(said.contains("bad.wav: "), "{said}");
    assert!(said.contains("1 not converted"), "{said}");
}

#[test]
fn a_tool_that_is_missing_is_named() {
    let Some(tools) = tools() else { return };
    let place = Place::new();
    wav(&place.path().join("a.wav"), 1);
    let without = |ffmpeg: &Path, libmpv: &Path| {
        let tools = Tools {
            ffmpeg: ffmpeg.to_path_buf(),
            libmpv: libmpv.to_path_buf(),
        };
        let out = place.convert(&tools, &["a.wav", "--to", "flac"]);
        ended(&out, 1);
        text(&out.stderr).to_owned()
    };
    let gone = place.path().join("gone");
    let said = without(&gone, &tools.libmpv);
    assert!(
        said.contains("ffmpeg") && said.contains("cannot be run"),
        "{said}"
    );
    let said = without(&tools.ffmpeg, &gone);
    assert!(said.contains("libmpv cannot be loaded"), "{said}");
}

/// What a command said, kept to be looked at.
#[derive(Clone, Default)]
struct Said(Arc<Mutex<Vec<u8>>>);

impl Write for Said {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Whether a file half written is in `folder`.
fn writing(folder: &Path) -> bool {
    written(folder).is_some()
}

/// The bytes of a file half written in `folder`, when there is one.
fn written(folder: &Path) -> Option<u64> {
    fs::read_dir(folder)
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".converting.tmp")
        })
        .map(|entry| entry.metadata().map_or(0, |found| found.len()))
        .max()
}

/// The `ffmpeg` processes this one has started and that still live.
#[cfg(unix)]
fn ffmpeg_children() -> Vec<String> {
    let out = Command::new("ps")
        .args(["-A", "-o", "ppid=", "-o", "comm="])
        .output()
        .unwrap();
    let own = std::process::id().to_string();
    text(&out.stdout)
        .lines()
        .filter_map(|line| line.trim().split_once(char::is_whitespace))
        .filter(|(parent, name)| *parent == own && name.contains("ffmpeg"))
        .map(|(_, name)| name.trim().to_owned())
        .collect()
}

/// Sound files long enough to still be in the making when a test acts.
fn long_batch(folder: &Path) {
    for name in ["a.wav", "b.wav", "c.wav"] {
        wav(&folder.join(name), 200);
    }
}

#[test]
fn a_stop_in_the_middle_leaves_nothing_behind() {
    let Some(tools) = tools() else { return };
    let place = Place::new();
    let folder = place.path().join("in");
    fs::create_dir(&folder).unwrap();
    long_batch(&folder);
    let parsed = <Cli as clap::Parser>::try_parse_from([
        "lanterna".as_ref(),
        "convert".as_ref(),
        folder.as_os_str(),
        "--to".as_ref(),
        "mp3".as_ref(),
        "--json".as_ref(),
        "--profile-dir".as_ref(),
        place.path().join(".profile").as_os_str(),
    ])
    .unwrap();
    let Asked::Convert(args) = parsed.command else {
        panic!("not convert");
    };
    let host = lanterna_cli::Host {
        libmpv: tools.libmpv,
        ffmpeg: Some(tools.ffmpeg),
        open: Box::new(|_| Ok(())),
    };
    let said = Said::default();
    let mut out = lanterna_cli::output::Output::with(
        true,
        false,
        false,
        Box::new(said.clone()),
        Box::new(io::sink()),
    );
    let stop = Arc::new(AtomicBool::new(false));
    let asked = Arc::clone(&stop);
    let watched = folder.clone();
    let watch = thread::spawn(move || {
        let start = Instant::now();
        while !writing(&watched) && start.elapsed() < LONGEST {
            thread::sleep(Duration::from_millis(5));
        }
        asked.store(true, Ordering::SeqCst);
    });
    let code = lanterna_cli::convert::run(&args, &host, &mut out, &stop);
    watch.join().unwrap();
    assert_eq!(code, lanterna_cli::STOPPED);
    let said: serde_json::Value = serde_json::from_slice(&said.0.lock().unwrap()).unwrap();
    assert_eq!(said["cancelled"], true, "{said}");
    assert_eq!(said["failed"].as_array().unwrap().len(), 0, "{said}");
    let made = said["made"].as_array().unwrap().len();
    let left = said["left"].as_u64().unwrap() as usize;
    assert_eq!(made + left, 3, "{said}");
    assert!(left > 0, "{said}");
    assert!(!writing(&folder));
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 3 + made);
    #[cfg(unix)]
    assert_eq!(ffmpeg_children(), Vec::<String>::new());
}

/// Signals to the program, as a terminal that is closed or a second shell sends them.
#[cfg(unix)]
mod signals {
    use std::os::unix::process::CommandExt;

    use super::*;

    /// Starts a long batch, with SIGHUP ignored or not, and sends `signal` once it writes.
    fn signalled(signal: &str, ignore_hangup: bool) -> Option<(Place, Output)> {
        let tools = tools()?;
        let place = Place::new();
        long_batch(place.path());
        let mut command = place.command(&tools, &["convert", ".", "--to", "mp3"]);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let hangup = if ignore_hangup {
            libc::SIG_IGN
        } else {
            libc::SIG_DFL
        };
        // SAFETY: `signal` is one of the calls allowed between fork and exec.
        unsafe {
            command.pre_exec(move || {
                libc::signal(libc::SIGHUP, hangup);
                Ok(())
            });
        }
        let child = command.spawn().unwrap();
        let start = Instant::now();
        while !writing(place.path()) && start.elapsed() < LONGEST {
            thread::sleep(Duration::from_millis(5));
        }
        let sent = Command::new("kill")
            .args([format!("-{signal}"), child.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        Some((place, child.wait_with_output().unwrap()))
    }

    #[test]
    fn ctrl_c_and_a_closed_terminal_stop_the_batch() {
        for signal in ["INT", "HUP"] {
            let Some((place, out)) = signalled(signal, false) else {
                return;
            };
            ended(&out, 130);
            assert!(!writing(place.path()), "{signal}");
            assert!(text(&out.stderr).contains("stopped"), "{signal}: {out:?}");
        }
    }

    /// Ctrl+C in a terminal reaches the whole group of processes, the `ffmpeg` of the batch too,
    /// which may end before the command has asked the batch to.
    #[test]
    fn ctrl_c_in_a_terminal_reaches_ffmpeg_too() {
        let Some(tools) = tools() else { return };
        let place = Place::new();
        let folder = place.path().join("in");
        fs::create_dir(&folder).unwrap();
        long_batch(&folder);
        let mut command = place.command(&tools, &["convert", "in", "--to", "mp3", "--json"]);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = command.process_group(0).spawn().unwrap();
        let start = Instant::now();
        // Once `ffmpeg` has written some of it, so that it is at work.
        while written(&folder).unwrap_or(0) < 10_000 && start.elapsed() < LONGEST {
            thread::sleep(Duration::from_millis(5));
        }
        let sent = Command::new("kill")
            .args(["-INT", "--", &format!("-{}", child.id())])
            .status()
            .unwrap();
        assert!(sent.success());
        let out = child.wait_with_output().unwrap();
        ended(&out, 130);
        let said: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(said["cancelled"], true, "{said}");
        assert_eq!(said["failed"].as_array().unwrap().len(), 0, "{said}");
        let made = said["made"].as_array().unwrap().len();
        let left = said["left"].as_u64().unwrap() as usize;
        assert_eq!(made + left, 3, "{said}");
        assert!(left > 0, "{said}");
        assert!(!writing(&folder));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3 + made);
    }

    #[test]
    fn under_nohup_a_closed_terminal_changes_nothing() {
        let Some((place, out)) = signalled("HUP", true) else {
            return;
        };
        ended(&out, 0);
        assert_eq!(text(&out.stdout).lines().count(), 3);
        assert_eq!(place.names("").len(), 6);
    }
}
