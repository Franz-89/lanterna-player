use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::thread;
use std::time::Instant;

use super::super::tests::NOT_KILLED;
use super::*;

#[test]
fn a_refusal_of_the_muxer_is_told_from_a_fault_of_the_disk() {
    let refusal = "[webm @ 0x1] Only VP8 or VP9 or AV1 video is supported\n\
        [out#0/webm @ 0x2] Could not write header (incorrect codec parameters ?): Invalid argument\n\
        Conversion failed!\n";
    let line = refused(refusal.as_bytes()).unwrap();
    assert!(line.contains("Could not write header"), "{line}");
    let times = "[matroska @ 0x1] Can't write packet with unknown timestamp\n";
    assert!(refused(times.as_bytes()).is_some());
    let gone = "[out#0/mp4 @ 0x2] Error muxing a packet\n\
        [out#0/mp4 @ 0x2] Error writing trailer: Input/output error\n";
    assert_eq!(refused(gone.as_bytes()), None);
    let large = "[vost#0:0/copy @ 0x1] Error submitting a packet to the muxer: File too large\n";
    assert_eq!(refused(large.as_bytes()), None);
    assert_eq!(
        refused(b"[libsvtav1 @ 0x1] Error setting encoder parameters"),
        None
    );
}
use crate::common::process::{
    CANCELLED, ENOUGH, STALLED, file_arg, run_progress, run_progress_fed, run_progress_seen,
};

/// AMF as it was seen; NVENC and VideoToolbox by the sources of FFmpeg.
#[test]
fn an_encoder_that_gives_up_is_told_from_the_rest() {
    let opening = "Error while opening encoder - maybe incorrect parameters such as bit_rate, rate, width or height.";
    for own in [
        "[h264_amf @ 0x1] encoder->Init() failed with error 5",
        "[h264_nvenc @ 0x1] OpenEncodeSessionEx failed: incompatible client key (21): (no details)",
        "[h264_videotoolbox @ 0x1] Cannot create compression session: -12903",
    ] {
        let said = format!(
            "{own}\n[vost#0:0/x @ 0x2] [enc:x @ 0x3] {opening}\n\
             [vf#0:0 @ 0x4] Task finished with error: Invalid argument\n\
             [out#0/mp4 @ 0x5] Nothing was written into output file\n"
        );
        assert_eq!(encoder_gave_up(said.as_bytes()).as_deref(), Some(own));
    }
    let alone = format!("[vost#0:0/x @ 0x2] [enc:x @ 0x3] {opening}\r\n");
    assert_eq!(
        encoder_gave_up(alone.as_bytes()).as_deref(),
        Some(alone.trim_end())
    );
    let later = b"[h264_amf @ 0x1] SubmitInput() failed with error 1\n\
        [vost#0:0/h264_amf @ 0x2] [enc:h264_amf @ 0x3] Error submitting video frame to the encoder\n";
    assert!(encoder_gave_up(later).is_some());
    // The encoder of a sound, and one that no picture reached.
    let sound = format!("[aost#0:1/libopus @ 0x2] [enc:libopus @ 0x3] {opening}\n");
    assert_eq!(encoder_gave_up(sound.as_bytes()), None);
    let empty =
        b"[vost#0:0/h264_amf @ 0x2] [enc:h264_amf @ 0x3] Could not open encoder before EOF\n";
    assert_eq!(encoder_gave_up(empty), None);
}

/// What VA-API needs before its encoder, by the sources of FFmpeg but for the lines of `ffmpeg`
/// itself, seen with another device.
#[test]
fn a_device_or_an_upload_that_fails_is_of_the_encoder() {
    let device = "[AVHWDeviceContext @ 0x1] No VA display found for any default device.\n\
        Device creation failed: -22.\n\
        Failed to set value 'vaapi=va' for option 'init_hw_device': Invalid argument\n\
        Error parsing global options: Invalid argument\n";
    assert_eq!(
        encoder_gave_up(device.as_bytes()).as_deref(),
        Some("Device creation failed: -22.")
    );
    for own in [
        "[Parsed_hwupload_1 @ 0x1] Failed to upload frame: -5.",
        "[Parsed_hwupload_1 @ 0x1] Failed to configure output pad on Parsed_hwupload_1",
        "[hwupload @ 0x1] A hardware device reference is required to upload frames to.",
    ] {
        let said = format!("{own}\n[vf#0:0 @ 0x4] Error while filtering: Input/output error\n");
        assert_eq!(encoder_gave_up(said.as_bytes()).as_deref(), Some(own));
    }
    // The decoder has devices and filters too, and is done without first.
    let decoder = "Device creation failed: -22.\n\
        [dec:hevc @ 0x1] Hardware device setup failed for decoder: Invalid argument\n\
        [vf#0:0 @ 0x4] Error reinitializing filters!\n";
    assert_eq!(encoder_gave_up(decoder.as_bytes()), None);
}

/// The bundled `ffmpeg`, on Linux the one on PATH; `None` skips the test.
fn ffmpeg() -> Option<PathBuf> {
    let found = if cfg!(windows) {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/libmpv/ffmpeg.exe")
    } else if cfg!(target_os = "macos") {
        PathBuf::new()
    } else {
        std::env::var_os("PATH")
            .and_then(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join("ffmpeg"))
                    .find(|c| c.is_file())
            })
            .unwrap_or_default()
    };
    if !found.is_file() {
        eprintln!("SKIPPED: ffmpeg is missing");
        return None;
    }
    Some(found)
}

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

fn run(program: &Path, args: &[OsString]) -> Result<(), String> {
    run_progress(
        program,
        args,
        Duration::from_secs(30),
        &AtomicBool::new(false),
        &|_| {},
    )
    .map(drop)
}

/// A WAV file with `seconds` of silence, 48 kHz 16-bit stereo. The bundled `ffmpeg` cannot make
/// one by itself: it has no `lavfi`.
fn silence(path: &Path, seconds: u32) {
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
    wav.resize(wav.len() + data as usize, 0);
    std::fs::write(path, wav).unwrap();
}

/// The arguments that write `input`, read with the options `before`, as WAV to `output`.
fn to_wav(before: &[&str], input: OsString, output: &Path) -> Vec<OsString> {
    let mut a = args(before);
    a.extend(["-i".into(), input, "-f".into(), "wav".into()]);
    a.push(file_arg(output));
    a
}

/// A local server that takes a connection, sends `bytes` and then nothing, and its address.
fn silent_after(bytes: usize) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("tcp://{}", server.local_addr().unwrap());
    // Never joined: it waits for good when nothing connects.
    thread::spawn(move || {
        let (mut client, _) = server.accept().unwrap();
        let _ = client.write_all(&vec![0; bytes]);
        // Held open until the other side goes away.
        let _ = client.read(&mut [0]);
    });
    url
}

#[test]
fn progress_lines_give_seconds() {
    let mut progress = Progress::default();
    for line in [
        "frame=12\n",
        "total_size=4096\r\n",
        "out_time_us=1500000\n",
        "out_time_ms=9000000\n",
    ] {
        progress.read(line.as_bytes());
    }
    assert_eq!(progress.seconds(), Some(1.5));
    assert_eq!(progress.frame, Some(12));
    assert_eq!(progress.total_size, Some(4096));
}

#[test]
fn a_full_disk_is_told_by_any_of_its_lines() {
    // What ffmpeg says of a failed write, with the error in the place of the reason.
    let written = |reason: &str| {
        format!(
            "[aost#0:0/pcm_s16le @ 01] Error submitting a packet to the muxer: {reason}\r\n\
             [out#0/wav @ 02] Error writing trailer: {reason}\r\n\
             [out#0/wav @ 02] Error closing file: {reason}\r\n\
             Conversion failed!\r\n"
        )
    };
    assert!(says_disk_full(
        written("No space left on device").as_bytes()
    ));
    assert!(says_disk_full(written("Disk quota exceeded").as_bytes()));
    assert!(!says_disk_full(written("Permission denied").as_bytes()));
    let named = b"file:C:\\No space left on device.flac: Invalid data found\n";
    assert!(!says_disk_full(named));
}

#[test]
fn an_input_that_could_not_be_read_is_told_from_a_damaged_one() {
    let demuxing = |reason: &str| {
        format!(
            "[in#0/flac @ 01] Error during demuxing: {reason}\r\n\
             [flac @ 02] invalid residual\r\n"
        )
    };
    for reason in [
        "Permission denied",
        "Input/output error",
        "Invalid argument",
    ] {
        let said = read_error(demuxing(reason).as_bytes(), &[]);
        assert_eq!(said.as_deref(), Some(reason));
    }
    // What damaged content gives, which is converted as far as it goes.
    for reason in [
        "Invalid data found when processing input",
        "Cannot allocate memory",
        "Not yet implemented in FFmpeg, patches welcome",
    ] {
        assert_eq!(read_error(demuxing(reason).as_bytes(), &[]), None);
    }
    let named = b"[out#0/wav @ 01] Error during demuxing: Permission denied\n\
        file:a] Error during demuxing: x.flac: Invalid data found\n";
    assert_eq!(read_error(named, &[]), None);
}

#[test]
fn n_a_and_cut_lines_are_ignored() {
    let mut progress = Progress::default();
    progress.read(b"out_time_us=2000000\n");
    let before = progress;
    for line in [
        "out_time_us=N/A\n",
        "total_size=N/A\n",
        "out_time_us=3",
        "out_time_",
        "frame=\n",
        "\n",
    ] {
        progress.read(line.as_bytes());
    }
    assert_eq!(progress, before);
    assert_eq!(progress.seconds(), Some(2.0));
}

#[test]
fn the_error_is_the_last_line_with_text_even_after_a_long_output() {
    let mut text = "noise\n".repeat(STDERR_LIMIT as usize / 2);
    text.push_str("C:\\a folder\\ x .wav: broken\r\n\n  \n");
    let (tail, _) = read_tail(text.as_bytes(), STDERR_LIMIT);
    assert_eq!(tail.len() as u64, STDERR_LIMIT);
    assert_eq!(last_line(&tail), "C:\\a folder\\ x .wav: broken");
    assert_eq!(last_line(b""), "");
}

#[test]
fn a_line_of_subtitles_left_out_is_noticed_wherever_it_is_said() {
    let line = "[sist#0:1/subrip @ 02] [dec:srt @ 03] Error decoding subtitles: Invalid data\n";
    let noise = "noise\n".repeat(STDERR_LIMIT as usize / 2);
    for before in [0, 4060, 4096, 50_000] {
        for (said, lost) in [
            (line, true),
            (
                "[srt @ 02] Invalid UTF-8 in decoded subtitles text; maybe\n",
                true,
            ),
            ("Error decoding\n", false),
        ] {
            let text = format!("{}{said}{noise}", "x\n".repeat(before / 2));
            let (_, ended) = read_tail(text.as_bytes(), STDERR_LIMIT);
            assert_eq!(ended.subtitles_lost, lost, "{before}");
        }
    }
}

#[test]
fn a_path_becomes_a_file_argument_as_it_is() {
    let paths: &[&str] = if cfg!(windows) {
        &[
            r"C:\music\-a %d.wav",
            r"\\?\C:\music\dot.",
            r"\\server\share\x.wav",
            r"\\?\UNC\server\share\x.wav",
        ]
    } else {
        &["/music/-a %d: x.wav", "/music/../x."]
    };
    for path in paths {
        assert_eq!(
            file_arg(Path::new(path)),
            OsString::from(format!("file:{path}"))
        );
    }
    let relative = std::env::current_dir().unwrap().join("-x.wav");
    let mut expected = OsString::from("file:");
    expected.push(relative);
    assert_eq!(file_arg(Path::new("-x.wav")), expected);
}

#[cfg(unix)]
#[test]
fn a_name_that_is_not_text_keeps_its_bytes() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let path = Path::new(std::ffi::OsStr::from_bytes(b"/music/\xff.wav"));
    assert_eq!(file_arg(path).into_vec(), b"file:/music/\xff.wav");
}

#[test]
fn names_that_look_like_options_patterns_or_protocols_are_read_and_written() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut names = vec!["-y.wav", "song 🎵.wav", "take %d %03d.wav"];
    if !cfg!(windows) {
        names.push("pipe:1.wav");
    }
    // The extended form is the only one under which Windows keeps a trailing dot.
    let folder = if cfg!(windows) {
        dir.path().canonicalize().unwrap()
    } else {
        dir.path().to_path_buf()
    };
    names.push("trailing dot.");
    let long = format!("{}.wav", "n".repeat(246));
    names.push(&long);
    let source = folder.join("source.wav");
    silence(&source, 1);
    for name in names {
        let first = folder.join(name);
        run(&ffmpeg, &to_wav(&[], file_arg(&source), &first)).unwrap();
        assert!(first.is_file(), "{name} was not written");
        // Cut at the front, so that the copy of a long name still fits.
        let skip = name.chars().count().saturating_sub(240);
        let second = folder.join(format!(
            "copy of {}",
            name.chars().skip(skip).collect::<String>()
        ));
        run(&ffmpeg, &to_wav(&[], file_arg(&first), &second)).unwrap();
        assert!(second.is_file(), "{name} was not read");
    }
}

#[test]
fn a_run_reports_growing_times() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.wav");
    silence(&source, 2);
    let a = to_wav(&["-re"], file_arg(&source), &dir.path().join("out.wav"));
    let times = Mutex::new(Vec::new());
    run_progress(
        &ffmpeg,
        &a,
        Duration::from_secs(10),
        &AtomicBool::new(false),
        &|time| times.lock().unwrap().push(time),
    )
    .unwrap();
    let times = times.into_inner().unwrap();
    assert!(times.len() >= 2, "{times:?}");
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]), "{times:?}");
    let last = times.last().copied().unwrap();
    assert!((1.9..=2.1).contains(&last), "{times:?}");
}

#[test]
fn cancel_ends_it_at_once() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.wav");
    silence(&source, 60);
    let a = to_wav(&["-re"], file_arg(&source), &dir.path().join("out.wav"));
    let cancel = AtomicBool::new(false);
    let asked = Mutex::new(None);
    // Cancelled at the first report, so that it is surely at work.
    let result = run_progress(&ffmpeg, &a, Duration::from_secs(30), &cancel, &|_| {
        asked.lock().unwrap().get_or_insert_with(Instant::now);
        cancel.store(true, Ordering::SeqCst);
    });
    let took = asked.lock().unwrap().expect("no report").elapsed();
    assert_eq!(result, Err(CANCELLED.to_string()));
    // The runner adds no delay, but a busy system takes a while to end a process.
    assert!(took < Duration::from_secs(1), "{took:?}");
}

#[test]
fn a_slow_listener_is_not_a_stall() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.wav");
    silence(&source, 8);
    let a = to_wav(&["-re"], file_arg(&source), &dir.path().join("out.wav"));
    let slept = AtomicBool::new(false);
    // Longer in the listener than the stall, while newer reports wait to be read.
    let result = run_progress(
        &ffmpeg,
        &a,
        Duration::from_secs(3),
        &AtomicBool::new(false),
        &|_| {
            if !slept.swap(true, Ordering::SeqCst) {
                thread::sleep(Duration::from_secs(4));
            }
        },
    );
    assert_eq!(result, Ok(Ended::default()));
}

#[test]
fn a_panic_of_the_listener_does_not_leave_ffmpeg_running() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.wav");
    silence(&source, 60);
    let out = dir.path().join("out.wav");
    let a = to_wav(&["-re"], file_arg(&source), &out);
    let result = std::panic::catch_unwind(|| {
        run_progress(
            &ffmpeg,
            &a,
            Duration::from_secs(30),
            &AtomicBool::new(false),
            &|_| panic!("listener"),
        )
    });
    assert!(result.is_err());
    // A running ffmpeg writes 192 kB a second.
    let size = || std::fs::metadata(&out).map_or(0, |m| m.len());
    let before = size();
    thread::sleep(Duration::from_secs(1));
    assert_eq!(size(), before);
}

/// Any program that stays for some seconds and says nothing.
fn idle() -> Reaped {
    let (program, args) = super::super::tests::idle();
    let child = Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .spawn();
    Reaped::new(child.unwrap(), Ending::KILL)
}

#[test]
fn a_run_that_does_not_end_is_left_behind() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.wav");
    silence(&source, 5);
    for (stall, cancelled, why) in [(300, false, STUCK), (60_000, true, CANCELLED)] {
        let out = dir.path().join(format!("{why}.wav"));
        // At the pace of the sound: 5 seconds, longer than it is waited for.
        let a = to_wav(&["-re"], file_arg(&source), &out);
        let stall = Duration::from_millis(stall);
        let cancel = AtomicBool::new(false);
        let start = Instant::now();
        let result = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                cancel.store(cancelled, Ordering::SeqCst);
            });
            run_ended_by(
                NOT_KILLED,
                &ffmpeg,
                &a,
                &[],
                stall,
                &cancel,
                &|_| None,
                &|_| {},
            )
        });
        assert_eq!(result, Err(why.to_string()));
        assert!(start.elapsed() < Duration::from_secs(3));
        // It ends by itself in the end, and lets go of its file.
        while std::fs::remove_file(&out).is_err() && out.exists() {
            assert!(start.elapsed() < Duration::from_secs(30));
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// A run seen by its times: one that may stand still for a minute.
fn watched(rewrites: bool) -> (Watch, Instant) {
    let patience = Patience {
        stall: Duration::from_secs(60),
        rewrites,
    };
    let start = Instant::now();
    (Watch::new(patience, start), start)
}

const HALF: Duration = Duration::from_millis(500);
const HOUR: Duration = Duration::from_secs(3600);

#[test]
fn the_time_asleep_is_no_stall() {
    // In the queue since before the sleep, one that came after it, or none at all.
    for waiting in [Some(true), Some(false), None] {
        let (mut watch, start) = watched(false);
        watch.turn(start + HALF);
        let at = start + HALF;
        assert!(!watch.stands_still(Report {
            at,
            values: written(20)
        }));
        // Fifty seconds without anything that moves, then the lid is closed.
        let mut now = at;
        for _ in 0..100 {
            now += HALF;
            watch.turn(now);
            assert!(!watch.stands_still(Report {
                at: now,
                values: written(20)
            }));
        }
        let before = now;
        now += HOUR;
        watch.turn(now);
        assert!(!watch.is_silent(now));
        if let Some(before_it) = waiting {
            let at = if before_it { before } else { now };
            assert!(!watch.stands_still(Report {
                at,
                values: written(20)
            }));
        }
        assert!(!watch.is_silent(now), "{waiting:?}");
        // The whole minute is there again, and no more than that.
        let awake = now;
        while now - awake < Duration::from_secs(59) {
            now += HALF;
            watch.turn(now);
            assert!(!watch.is_silent(now));
            assert!(!watch.stands_still(Report {
                at: now,
                values: written(20)
            }));
        }
        now = awake + Duration::from_secs(60);
        watch.turn(now);
        assert!(watch.stands_still(Report {
            at: now,
            values: written(20)
        }));
    }
}

#[test]
fn the_time_asleep_does_not_count_for_the_rewrite_or_the_exit() {
    let (mut watch, start) = watched(true);
    // 60 seconds, and 2 to read and write 10 MB.
    assert!(!watch.stands_still(Report {
        at: start,
        values: written(10)
    }));
    let turns = |watch: &mut Watch, from: Instant, seconds: u32| {
        (1..=2 * seconds).for_each(|n| watch.turn(from + HALF * n));
        from + HALF * (2 * seconds)
    };
    let now = turns(&mut watch, start, 50) + HOUR;
    watch.turn(now);
    assert!(!watch.is_silent(now));
    let now = turns(&mut watch, now, 61);
    assert!(!watch.is_silent(now));
    let now = turns(&mut watch, now, 1);
    assert!(watch.is_silent(now));

    let (mut watch, start) = watched(false);
    watch.output_ended(start);
    let now = turns(&mut watch, start, 50) + HOUR;
    watch.turn(now);
    assert!(!watch.does_not_exit(now));
    let now = turns(&mut watch, now, 60);
    assert!(watch.does_not_exit(now));
}

#[test]
fn a_child_that_closes_its_output_and_hangs_is_stalled() {
    // What counts is that no report can come any more.
    let mut child = idle();
    let (_, reports) = mpsc::channel();
    let start = Instant::now();
    let patience = Patience {
        stall: Duration::from_secs(1),
        rewrites: false,
    };
    let never = AtomicBool::new(false);
    let result = watch(
        child.child(),
        &reports,
        patience,
        &never,
        &|_| None,
        &|_| {},
    );
    assert_eq!(result, Err(STALLED.to_string()));
    assert!(start.elapsed() < Duration::from_secs(4));
}

#[test]
fn a_picture_says_how_long_the_run_may_stand_still_from_there() {
    let mut child = idle();
    let (send, reports) = mpsc::channel();
    let values = Progress {
        picture: Some(1.0),
        ..Progress::default()
    };
    send.send(Report {
        at: Instant::now(),
        values,
    })
    .unwrap();
    let patience = Patience {
        stall: Duration::from_secs(3600),
        rewrites: false,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let late = Arc::clone(&cancel);
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(5));
        late.store(true, Ordering::SeqCst);
    });
    let result = watch(
        child.child(),
        &reports,
        patience,
        &cancel,
        &|_| Some(Duration::from_millis(300)),
        &|_| {},
    );
    assert_eq!(result, Err(STALLED.to_string()));
}

/// How long a run is watched that is given up after 300 ms, may rewrite its file or not, and
/// reports what `say` sends; `None` when it is still there after 2 seconds.
fn given_up_after(
    rewrites: bool,
    say: impl Fn(&dyn Fn(Progress)) + Send + 'static,
) -> Option<Duration> {
    let mut child = idle();
    let (send, reports) = mpsc::channel();
    let kept = send.clone();
    let telling = thread::spawn(move || {
        say(&|values| {
            let at = Instant::now();
            let _ = send.send(Report { at, values });
        });
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let late = Arc::clone(&cancel);
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(2));
        late.store(true, Ordering::SeqCst);
    });
    let patience = Patience {
        stall: Duration::from_millis(300),
        rewrites,
    };
    let start = Instant::now();
    let result = watch(
        child.child(),
        &reports,
        patience,
        &cancel,
        &|_| None,
        &|_| {},
    );
    let took = start.elapsed();
    drop(kept);
    drop(reports);
    let _ = telling.join();
    match result.unwrap_err().as_str() {
        STALLED => Some(took),
        CANCELLED => None,
        other => panic!("{other}"),
    }
}

/// `megabytes` written in ten seconds of film.
fn written(megabytes: u64) -> Progress {
    Progress {
        out_time_us: Some(10_000_000),
        frame: Some(250),
        total_size: Some(megabytes * 1_000_000),
        ..Progress::default()
    }
}

#[test]
fn a_rewrite_is_silent_and_has_its_time() {
    // 20 MB written are read and written again: 4 seconds at the least speed.
    let silent = |tell: &dyn Fn(Progress)| tell(written(20));
    assert_eq!(given_up_after(true, silent), None);
    let took = given_up_after(false, silent).expect("no rewrite, so it hangs");
    assert!(took < Duration::from_secs(1), "{took:?}");
    // With nothing written there is nothing to rewrite: it hangs as it starts.
    let took = given_up_after(true, |tell| tell(written(0))).expect("it hangs");
    assert!(took < Duration::from_secs(1), "{took:?}");
}

#[test]
fn reports_that_stand_still_are_a_hang_also_where_a_rewrite_follows() {
    let took = given_up_after(true, |tell| {
        for _ in 0..60 {
            tell(written(20));
            thread::sleep(Duration::from_millis(20));
        }
    });
    let took = took.expect("it hangs");
    assert!(took < Duration::from_secs(1), "{took:?}");
}

#[test]
fn anything_that_moves_is_no_stall() {
    let moving: [fn(&mut Progress, u64); 3] = [
        |values, n| values.out_time_us = Some(n as i64),
        |values, n| values.frame = Some(n),
        |values, n| values.total_size = Some(n),
    ];
    for (one, step) in moving.into_iter().enumerate() {
        let took = given_up_after(false, move |tell| {
            let mut values = written(20);
            for n in 0..105 {
                step(&mut values, n);
                tell(values);
                thread::sleep(Duration::from_millis(20));
            }
        });
        assert_eq!(took, None, "{one}");
    }
}

#[test]
fn the_last_report_after_a_rewrite_is_no_stall() {
    // It says what the one before the rewrite said, a long time after.
    let took = given_up_after(true, |tell| {
        tell(written(20));
        thread::sleep(Duration::from_millis(1500));
        let mut last = written(20);
        last.read(b"progress=end\n");
        tell(last);
        thread::sleep(Duration::from_millis(200));
    });
    // Then the child itself is waited for, which hangs here.
    assert!(
        took.is_none_or(|took| took > Duration::from_millis(1700)),
        "{took:?}"
    );
}

#[test]
fn a_cancelled_run_is_not_started() {
    let result = run_progress(
        Path::new("Z:/no/such/ffmpeg.exe"),
        &[],
        Duration::from_secs(1),
        &AtomicBool::new(true),
        &|_| {},
    );
    assert_eq!(result, Err(CANCELLED.to_string()));
}

#[test]
fn a_stalled_run_is_stopped() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let a = to_wav(&[], silent_after(0).into(), &dir.path().join("out.wav"));
    let start = Instant::now();
    let result = run_progress(
        &ffmpeg,
        &a,
        Duration::from_secs(1),
        &AtomicBool::new(false),
        &|_| {},
    );
    assert_eq!(result, Err(STALLED.to_string()));
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_run_that_stops_advancing_is_stopped_though_it_keeps_reporting() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let raw = ["-f", "s16le", "-ar", "48000", "-ch_layout", "stereo"];
    let a = to_wav(
        &raw,
        silent_after(20 * 192_000).into(),
        &dir.path().join("out.wav"),
    );
    // Longer than ffmpeg takes to start on a busy machine, so that reports come before the stall.
    let reports = AtomicUsize::new(0);
    let start = Instant::now();
    let result = run_progress(
        &ffmpeg,
        &a,
        Duration::from_secs(5),
        &AtomicBool::new(false),
        &|_| {
            reports.fetch_add(1, Ordering::SeqCst);
        },
    );
    assert_eq!(result, Err(STALLED.to_string()));
    assert!(reports.load(Ordering::SeqCst) >= 1);
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn an_error_gives_its_last_line() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.wav");
    silence(&source, 1);
    let missing = dir.path().join("no folder 🎵").join("out.wav");
    let error = run(&ffmpeg, &to_wav(&[], file_arg(&source), &missing)).unwrap_err();
    assert_eq!(
        error,
        "Error opening output files: No such file or directory"
    );
}

#[test]
fn a_missing_program_is_reported() {
    let error = run(Path::new("Z:/no/such/ffmpeg.exe"), &[]).unwrap_err();
    assert!(error.contains("cannot run"), "{error}");
}

/// More than a pipe holds, so that writing it waits for ffmpeg to read.
fn large_input() -> Vec<Arc<[u8]>> {
    vec![vec![b'x'; 8 << 20].into(), vec![b'y'; 1 << 20].into()]
}

#[test]
fn ffmpeg_ending_before_it_has_read_its_input_is_a_failure() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let mut a = vec![OsString::from("-i"), file_arg(&dir.path().join("none.wav"))];
    a.extend(args(&["-f", "ffmetadata", "-i", "pipe:0", "-f", "wav"]));
    a.push(file_arg(&dir.path().join("out.wav")));
    let started = Instant::now();
    let result = run_progress_fed(
        &ffmpeg,
        &a,
        &large_input(),
        Duration::from_secs(30),
        &AtomicBool::new(false),
        &|_| {},
    );
    let error = result.unwrap_err();
    assert!(error.contains("No such file"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn cancel_ends_it_while_its_input_is_being_written() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("in.wav");
    silence(&source, 60);
    // Nothing reads the standard input, so the writing waits for as long as ffmpeg lasts.
    let a = to_wav(&["-re"], file_arg(&source), &dir.path().join("out.wav"));
    let cancel = AtomicBool::new(false);
    let asked = Mutex::new(None);
    let result = run_progress_fed(
        &ffmpeg,
        &a,
        &large_input(),
        Duration::from_secs(30),
        &cancel,
        &|_| {
            asked.lock().unwrap().get_or_insert_with(Instant::now);
            cancel.store(true, Ordering::SeqCst);
        },
    );
    let took = asked.lock().unwrap().expect("no report").elapsed();
    assert_eq!(result, Err(CANCELLED.to_string()));
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn the_line_of_a_picture_gives_its_time() {
    let mut progress = Progress::default();
    progress.read(b"frame:12   pts:12      pts_time:1.5\n");
    assert_eq!(progress.picture, Some(1.5));
    // Two writers share the output.
    for garbled in [
        &b"frame:13   pts:13      pts_tiframe=13\n"[..],
        b"frame:13   pts:13      pts_time:nan\n",
        b"frame:13   pts:13      pts_time:2.5out_time_us=1\n",
        b"n=1\n",
    ] {
        progress.read(garbled);
    }
    assert_eq!((progress.picture, progress.frame), (Some(1.5), None));
}

#[test]
fn pictures_that_arrive_are_no_stall() {
    let (mut watch, start) = watched(false);
    let mut values = Progress::default();
    for n in 1..10 {
        let at = start + Duration::from_secs(50 * n);
        values.picture = Some(n as f64);
        watch.turn(at);
        assert!(!watch.stands_still(Report { at, values }), "{n}");
    }
}

#[test]
fn the_pictures_of_a_run_are_told_and_may_end_it() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/convert/h264-bframes.avi");
    let dir = tempfile::tempdir().unwrap();
    let mut line = args(&["-i"]);
    line.push(file_arg(&source));
    let filters = "metadata=mode=add:key=n:value=1,metadata=mode=print:file='pipe\\:1':direct=1";
    line.extend(args(&["-vf", filters, "-f", "gif"]));
    line.push(file_arg(&dir.path().join("out.gif")));
    let run = |most: f64| {
        let told = Mutex::new(Vec::new());
        let done = run_progress_seen(
            &ffmpeg,
            &line,
            &[],
            Duration::from_secs(30),
            &AtomicBool::new(false),
            &|time| {
                told.lock().unwrap().push(time);
                (time <= most).then_some(Duration::from_secs(30))
            },
            &|_| {},
        );
        (told.into_inner().unwrap(), done)
    };
    let (told, done) = run(f64::INFINITY);
    assert_eq!(done, Ok(Ended::default()));
    assert_eq!(told.len(), 25, "{told:?}");
    assert!(told.windows(2).all(|pair| pair[0] < pair[1]), "{told:?}");
    let (told, done) = run(0.5);
    assert_eq!(done, Err(ENOUGH.to_string()));
    assert!(
        told.last().is_some_and(|&time| time > 0.5 && time < 0.6),
        "{told:?}"
    );
}

#[test]
fn an_older_ffmpeg_says_a_read_error_after_the_name_of_the_input() {
    // A name with the words of a failure in it.
    let input = "file:/m/Input/output error: Permission denied.flac";
    let args = ["-i", input, "-vn", "file:/m/out.wav"].map(OsString::from);
    for reason in ["Input/output error", "Permission denied", "I/O error"] {
        let said = format!("{input}: {reason}\r\n[flac @ 02] invalid residual\r\n");
        let said = read_error(said.as_bytes(), &args);
        assert_eq!(said.as_deref(), Some(reason));
    }
    for other in [
        // Damaged content.
        format!("{input}: Invalid data found when processing input\n"),
        // The name alone, or as a part of another line.
        format!("{input}\n"),
        format!("Error opening input file {input}: x\n"),
        format!("[flac @ 02] {input}: Input/output error\n"),
        // Not the input.
        "file:/m/out.wav: Input/output error\n".to_string(),
    ] {
        assert_eq!(read_error(other.as_bytes(), &args), None, "{other}");
    }
}

#[test]
fn what_a_run_that_ends_well_could_not_do_is_heard() {
    let heard = |text: &str| read_tail(text.as_bytes(), STDERR_LIMIT).1;
    for undecoded in [
        "[aist#0:0/flac @ 01] [dec:flac @ 02] Decoding error: Invalid data found when processing input\n",
        "[dec:aac @ 02] Error submitting packet to decoder: Invalid data found when processing input\n",
        "[in#0/ogg @ 01] Error during demuxing: Invalid data found when processing input\n",
    ] {
        assert!(heard(undecoded).undecoded, "{undecoded}");
    }
    // The last packet of PCM cut short: what is missing shows in the length.
    let odd = "[aist#0:0/pcm_s16le @ 01] [dec:pcm_s16le @ 02] Decoding error: Invalid data found when processing input\n";
    assert_eq!(heard(odd), Ended::default());
    let picture = "[flac @ 01] Picture block too big 17287759 >= 16777216\r\n";
    assert!(heard(picture).picture_dropped);
    // Heard however much is said after it, past what is kept.
    let long = format!("{picture}{}", "[aac @ 01] something\n".repeat(20_000));
    assert!(heard(&long).picture_dropped);
}
