use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Instant;

use super::*;
use crate::cast::media::{AudioCodec, Hdr, VideoCodec};
use crate::convert::{libmpv, paths};

const SONG: &str = "audio/cover-embedded.mp3";

fn samples(names: &[&str]) -> Option<Vec<PathBuf>> {
    names
        .iter()
        .all(|name| paths::sample_or_skip(name, true))
        .then(|| names.iter().map(|name| paths::sample(name, true)).collect())
}

/// Runs `body` with a reader of the real libmpv.
fn with_reader(body: impl FnOnce(&mut Reader) + Send + 'static) {
    libmpv::run_mpv(60, |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        body(&mut Reader::new(&lib).unwrap());
    });
}

fn read(reader: &mut Reader, path: &Path) -> Result<MediaFacts, Failure> {
    reader.media(path, &AtomicBool::new(false))
}

/// A WAV file with a tenth of a second of silence, stereo 48 kHz, of `bits` per sample as integers
/// (`tag` 1) or floats (`tag` 3).
fn wav(path: &Path, tag: u16, bits: u16) {
    let frame = u32::from(bits / 8 * 2);
    let data = 4800 * frame;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(tag.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(48_000u32.to_le_bytes());
    wav.extend((48_000 * frame).to_le_bytes());
    wav.extend((bits / 8 * 2).to_le_bytes());
    wav.extend(bits.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 0);
    fs::write(path, wav).unwrap();
}

fn assert_song(facts: &MediaFacts) {
    assert_eq!(facts.media.container, Container::Mp3);
    assert_eq!(facts.media.video, None);
    assert_eq!(facts.media.audio.len(), 1);
    assert_eq!(facts.media.audio[0].codec, AudioCodec::Mp3);
    assert_eq!(facts.media.audio[0].channels, 1);
}

#[test]
fn a_song_gives_codec_rate_channels_and_cover() {
    let Some(files) = samples(&[SONG]) else {
        return;
    };
    with_reader(move |reader| {
        let facts = read(reader, &files[0]).unwrap();
        assert_song(&facts);
        assert!((4.9..5.2).contains(&facts.media.duration.unwrap()));
        assert_eq!(
            facts.audio,
            [AudioFacts {
                ff_index: 0,
                codec_name: "mp3".into(),
                sample_rate: 44_100,
                layout: Some("mono".into()),
                depth: 16,
                language: None,
                title: None,
                bitrate: Some(64_000),
                delay: std::time::Duration::ZERO,
                over_24_bits: false,
            }]
        );
        assert_eq!(
            facts.cover,
            Some(Cover {
                stream: Some("0:1".into()),
                codec: "mjpeg".into(),
                // From its ID3 tag.
                bytes: Some(17582),
            })
        );
        assert_eq!(facts.chapters, []);
        assert_eq!(facts.bytes, fs::metadata(&files[0]).unwrap().len());
    });
}

#[test]
fn one_reader_reads_three_files_in_a_row() {
    let Some(files) = samples(&[SONG, "audio/no-cover.opus", "audio/flac-folder/track.flac"])
    else {
        return;
    };
    with_reader(move |reader| {
        let codecs: Vec<_> = files
            .iter()
            .map(|file| {
                let facts = read(reader, file).unwrap();
                assert_eq!(facts.audio.len(), 1);
                (facts.media.audio[0].codec.clone(), facts.cover.is_some())
            })
            .collect();
        assert_eq!(
            codecs,
            [
                (AudioCodec::Mp3, true),
                (AudioCodec::Opus, false),
                (AudioCodec::Flac, false)
            ]
        );
    });
}

#[test]
fn depth_is_24_only_for_lossless_sound_wider_than_16_bits() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = [(1, 16), (1, 24), (1, 32), (3, 32)]
        .into_iter()
        .map(|(tag, bits)| {
            let path = dir.path().join(format!("{tag}-{bits}.wav"));
            wav(&path, tag, bits);
            path
        })
        .collect();
    with_reader(move |reader| {
        let _dir = dir;
        let depths: Vec<_> = files
            .iter()
            .map(|file| read(reader, file).unwrap().audio[0].depth)
            .collect();
        assert_eq!(depths, [16, 24, 24, 24]);
    });
}

/// A short sound or a still picture is soon at its end, paused or not, and on a busy machine its
/// properties may be asked only then.
#[test]
fn a_file_read_late_is_still_there() {
    let dir = tempfile::tempdir().unwrap();
    let short = dir.path().join("short.wav");
    wav(&short, 1, 24);
    let tracks = paths::repo_root().join("core/tests/fixtures/convert/two-alac.m4a");
    let mut files = vec![short, tracks];
    files.extend(
        samples(&["audio/flac-folder/cover.jpg"])
            .into_iter()
            .flatten(),
    );
    with_reader(move |reader| {
        let _dir = dir;
        let mpv = reader.mpv.as_ref().unwrap();
        for file in &files {
            let cancel = AtomicBool::new(false);
            let mut load = Load {
                mpv,
                cancel: &cancel,
                limit: LOAD_LIMIT,
                started: false,
                ended: false,
                settled: false,
            };
            mpv.command(&["loadfile", file.to_str().unwrap()]).unwrap();
            load.wait_loaded(Instant::now() + LOAD_LIMIT).unwrap();
            std::thread::sleep(Duration::from_millis(1500));
            let facts = load.facts(0);
            assert!(load.unload(), "{file:?}");
            assert!(facts.is_ok(), "{file:?}: {facts:?}");
        }
    });
}

/// A Sony Wave64 file with a tenth of a second of silence, stereo 48 kHz, 16 bits.
fn w64(path: &Path) {
    const CHUNK: [u8; 12] = [
        0xf3, 0xac, 0xd3, 0x11, 0x8c, 0xd1, 0x00, 0xc0, 0x4f, 0x8e, 0xdb, 0x8a,
    ];
    const RIFF: [u8; 12] = [
        0x2e, 0x91, 0xcf, 0x11, 0xa5, 0xd6, 0x28, 0xdb, 0x04, 0xc1, 0x00, 0x00,
    ];
    let data = 4800 * 4u64;
    let mut w64 = Vec::new();
    w64.extend(b"riff");
    w64.extend(RIFF);
    // Sizes count their own header of 24 bytes.
    w64.extend((40 + 40 + 24 + data).to_le_bytes());
    w64.extend(b"wave");
    w64.extend(CHUNK);
    w64.extend(b"fmt ");
    w64.extend(CHUNK);
    w64.extend(40u64.to_le_bytes());
    w64.extend(1u16.to_le_bytes());
    w64.extend(2u16.to_le_bytes());
    w64.extend(48_000u32.to_le_bytes());
    w64.extend(192_000u32.to_le_bytes());
    w64.extend(4u16.to_le_bytes());
    w64.extend(16u16.to_le_bytes());
    w64.extend(b"data");
    w64.extend(CHUNK);
    w64.extend((24 + data).to_le_bytes());
    w64.resize(w64.len() + data as usize, 0);
    fs::write(path, w64).unwrap();
}

#[test]
fn a_w64_is_told_from_a_wav() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sound.w64");
    w64(&path);
    with_reader(move |reader| {
        let _dir = dir;
        let facts = read(reader, &path).unwrap();
        assert_eq!(facts.media.container, Container::Other("w64".into()));
        assert_eq!(facts.audio[0].sample_rate, 48_000);
    });
}

/// The demuxer does not know the sample format of ALAC. Of the only track of a song the decoder says
/// it; of one of several nobody does here, and it is never taken for less than it may be.
#[test]
fn a_depth_that_is_not_known_is_24() {
    let file = paths::repo_root().join("core/tests/fixtures/convert/two-alac.m4a");
    let bytes = fs::read(&file).unwrap();
    // The settings of the codec of the second track, broken: the bits of a sample.
    let settings = (0..bytes.len() - 4)
        .filter(|&at| &bytes[at..at + 4] == b"alac")
        .nth(3)
        .unwrap();
    let mut broken = bytes.clone();
    assert_eq!(broken[settings + 13], 24);
    broken[settings + 13] = 77;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.m4a");
    fs::write(&path, broken).unwrap();
    // Without the box of the first track, or of the second, the other is a song by itself.
    let track = |nth: usize| {
        let found = |at: &usize| &bytes[*at..at + 4] == b"trak";
        (0..bytes.len() - 4).filter(found).nth(nth).unwrap()
    };
    let songs = [1, 0].map(|left_out| {
        let mut song = bytes.clone();
        song[track(left_out)..][..4].copy_from_slice(b"free");
        let path = dir.path().join(format!("song-{left_out}.m4a"));
        fs::write(&path, song).unwrap();
        path
    });
    with_reader(move |reader| {
        let _dir = dir;
        for _ in 0..10 {
            let mut depths = |path: &Path| -> Vec<u8> {
                let facts = read(reader, path).unwrap();
                facts.audio.iter().map(|a| a.depth).collect()
            };
            assert_eq!(depths(&file), [24, 24]);
            assert_eq!(depths(&path), [24, 24]);
            assert_eq!(depths(&songs[0]), [16]);
            assert_eq!(depths(&songs[1]), [24]);
        }
    });
}

/// Runs the test `name` of this module again on one processor, where the threads of libmpv take turns
/// and what comes late always does. `true` in that second run, which is to do the work.
#[cfg(windows)]
fn on_one_processor(name: &str) -> bool {
    const CHILD: &str = "LANTERNA_ONE_PROCESSOR";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let done = std::process::Command::new("cmd")
        .args(["/c", "start", "", "/affinity", "1", "/b", "/wait"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", &format!("convert::read::tests::{name}")])
        .arg("--nocapture")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    let why = String::from_utf8_lossy(&done.stderr);
    let passed = done.status.success() && said.contains("1 passed");
    assert!(passed, "{said}\n{why}");
    false
}

#[test]
fn a_video_gives_its_picture_and_its_tracks_in_order() {
    let Some(files) = samples(&["hevc10-hdr10-2160p.mp4", "multi-audio-subs.mkv"]) else {
        return;
    };
    with_reader(move |reader| {
        let video = read(reader, &files[0]).unwrap().media.video.unwrap();
        assert_eq!(
            (video.codec, video.hdr, video.bit_depth, video.width),
            (VideoCodec::Hevc, Hdr::Hdr10, 10, 3840)
        );
        let facts = read(reader, &files[1]).unwrap();
        let languages: Vec<_> = facts.audio.iter().map(|a| a.language.as_deref()).collect();
        assert_eq!(languages, [Some("ita"), Some("eng")]);
        let indexes: Vec<_> = facts.media.audio.iter().map(|a| a.ff_index).collect();
        assert_eq!(
            facts
                .audio
                .iter()
                .map(|a| Some(a.ff_index))
                .collect::<Vec<_>>(),
            indexes
        );
    });
}

#[test]
fn every_picture_and_subtitle_track_says_what_it_is() {
    let Some(files) = samples(&["multi-audio-subs.mkv"]) else {
        return;
    };
    with_reader(move |reader| {
        let facts = read(reader, &files[0]).unwrap();
        let [video] = &facts.videos[..] else {
            panic!("{:?}", facts.videos);
        };
        assert_eq!((video.codec.as_str(), video.default), ("h264", false));
        assert_eq!(video.profile.as_deref(), Some("High"));
        assert!(video.width > 0 && video.height > 0 && video.fps.is_some());
        let subtitles: Vec<_> = facts
            .subtitles
            .iter()
            .map(|s| (s.codec.as_str(), s.language.as_deref(), s.forced))
            .collect();
        assert_eq!(subtitles.len(), facts.media.subtitles.len());
        assert_eq!(subtitles[0], ("ass", Some("ita"), false));
    });
}

#[test]
fn a_text_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = ["notes.txt", "notes.mp3", "lines.srt"]
        .into_iter()
        .map(|name| {
            let path = dir.path().join(name);
            fs::write(&path, "1\n00:00:01,000 --> 00:00:02,000\nSome words.\n").unwrap();
            path
        })
        .collect();
    with_reader(move |reader| {
        for file in &files {
            let refused = Err(Failure::Refused(Refusal::NotMedia));
            assert_eq!(read(reader, file), refused, "{file:?}");
        }
        assert_eq!(read(reader, dir.path()), refused_as_not_media());
        assert_eq!(
            read(reader, &dir.path().join("gone.mp3")),
            Err(Failure::Missing)
        );
    });
}

fn refused_as_not_media() -> Result<MediaFacts, Failure> {
    Err(Failure::Refused(Refusal::NotMedia))
}

#[test]
fn a_cut_file_does_not_hang() {
    let Some(files) = samples(&["audio/audiobook.m4b", SONG]) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let empty = dir.path().join("empty.mp3");
    fs::write(&empty, []).unwrap();
    let cut: Vec<_> = files
        .iter()
        .map(|file| {
            let bytes = fs::read(file).unwrap();
            let path = dir.path().join(file.file_name().unwrap());
            fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
            path
        })
        .collect();
    with_reader(move |reader| {
        let _dir = dir;
        let start = Instant::now();
        assert_eq!(read(reader, &empty), refused_as_not_media());
        for file in &cut {
            // What is left may still read as a shorter file.
            let result = read(reader, file);
            assert!(
                matches!(result, Ok(_) | Err(Failure::Refused(_))),
                "{result:?}"
            );
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_song(&read(reader, &files[1]).unwrap());
    });
}

#[test]
fn a_reader_that_gave_up_reads_the_next_file() {
    let Some(files) = samples(&["audio/flac-folder/track.flac", SONG]) else {
        return;
    };
    with_reader(move |reader| {
        for _ in 0..10 {
            assert_eq!(
                reader.media(&files[0], &AtomicBool::new(true)),
                Err(Failure::Cancelled)
            );
            assert_song(&read(reader, &files[1]).unwrap());
            assert_eq!(
                reader.media_within(&files[0], &AtomicBool::new(false), Duration::ZERO),
                Err(Failure::Stalled)
            );
            assert_song(&read(reader, &files[1]).unwrap());
        }
    });
}

/// A cancel that lands anywhere in the loading of a large video.
#[test]
fn a_cancel_while_loading_leaves_the_reader_ready() {
    let Some(files) = samples(&["hevc10-hdr10-2160p.mp4", SONG]) else {
        return;
    };
    with_reader(move |reader| {
        let mut cancelled = 0;
        for delay in (0..=50).step_by(2) {
            let cancel = AtomicBool::new(false);
            let result = std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(Duration::from_millis(delay));
                    cancel.store(true, Ordering::SeqCst);
                });
                reader.media(&files[0], &cancel)
            });
            match result {
                Err(Failure::Cancelled) => cancelled += 1,
                Ok(facts) => assert_eq!(facts.media.video.unwrap().hdr, Hdr::Hdr10),
                other => panic!("{delay} ms: {other:?}"),
            }
            assert_song(&read(reader, &files[1]).unwrap());
        }
        assert!(cancelled > 0);
    });
}

#[cfg(windows)]
#[test]
fn the_file_is_closed_when_the_answer_comes() {
    use std::os::windows::fs::OpenOptionsExt;

    let Some(files) = samples(&["hevc10-hdr10-2160p.mp4"]) else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("video.mp4");
    fs::copy(&files[0], &copy).unwrap();
    with_reader(move |reader| {
        let _dir = dir;
        let alone = || fs::OpenOptions::new().read(true).share_mode(0).open(&copy);
        for run in 0..30 {
            read(reader, &copy).unwrap();
            alone().unwrap_or_else(|e| panic!("run {run}: {e}"));
            let cancelled = reader.media(&copy, &AtomicBool::new(true));
            assert_eq!(cancelled, Err(Failure::Cancelled));
            alone().unwrap_or_else(|e| panic!("cancelled run {run}: {e}"));
        }
    });
}

/// A pipe, which stands for a file on a disk that answers late or never, and its name.
#[cfg(windows)]
#[allow(unsafe_code)]
fn pipe(name: &str) -> (fs::File, String) {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_OUTBOUND;
    use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};
    use windows::core::HSTRING;

    let path = format!(r"\\.\pipe\lanterna-{name}-{}", std::process::id());
    let (mode, space) = (PIPE_ACCESS_OUTBOUND, 1 << 20);
    // SAFETY: the name outlives the call, and the handle, which is checked, is owned from here on.
    let handle = unsafe {
        let name = HSTRING::from(path.as_str());
        let handle = CreateNamedPipeW(&name, mode, PIPE_TYPE_BYTE, 1, space, 0, 0, None);
        assert!(!handle.is_invalid());
        OwnedHandle::from_raw_handle(handle.0)
    };
    (handle.into(), path)
}

/// A reader of a video whose pictures come `late` after the rest, or never, given `limit` for each
/// of its waits: what it says of the video.
#[cfg(windows)]
fn of_late_pictures(late: Option<Duration>, limit: Duration) -> VideoFacts {
    use std::io::Write;

    let file = paths::repo_root().join("core/tests/fixtures/convert/alpha-vp9.webm");
    let mut bytes = fs::read(file).unwrap();
    let find = |name: [u8; 4]| bytes.windows(4).position(|w| w == name).unwrap();
    let (segment, cluster) = (
        find([0x18, 0x53, 0x80, 0x67]),
        find([0x1f, 0x43, 0xb6, 0x75]),
    );
    // Of no known length, as there will be more in it.
    bytes[segment + 4..segment + 12].copy_from_slice(&[1, 255, 255, 255, 255, 255, 255, 255]);
    // What libmpv needs to say that the file is loaded: two blocks of different times, which hold no
    // picture that can be decoded, and nothing in such an amount that no buffer waits to be filled.
    let mut first = vec![0x1f, 0x43, 0xb6, 0x75, 0x9d, 0xe7, 0x81, 0];
    for time in [0, 1] {
        first.extend([0xa3, 0x8b, 0x81, 0, time, 0x80, 0, 0, 0, 0, 0, 0, 0]);
    }
    first.extend([0xec, 0x24, 0, 0]);
    first.extend([0; 0x4_0000]);
    let at = cluster + first.len();
    bytes.splice(cluster..cluster, first);
    let (mut pipe, name) = pipe(&format!("late-{}", late.is_some()));
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let writer = std::thread::spawn(move || {
        // Refused until the pipe is opened to be read.
        while pipe.write_all(&bytes[..at]).is_err() {
            std::thread::sleep(Duration::from_millis(5));
        }
        if let Some(late) = late {
            std::thread::sleep(late);
            let _ = pipe.write_all(&bytes[at..]);
        } else {
            let _ = wait.recv();
        }
    });
    let (send, facts) = std::sync::mpsc::channel();
    with_reader(move |reader| {
        let read = reader.load(&name, 0, &AtomicBool::new(false), limit);
        send.send(read.unwrap().video_facts).unwrap();
    });
    drop(done);
    writer.join().unwrap();
    facts.recv().unwrap()
}

#[cfg(windows)]
#[test]
fn a_file_whose_read_blocks_costs_only_its_own_time() {
    let Some(files) = samples(&[SONG]) else {
        return;
    };
    with_reader(move |reader| {
        let (_pipe, name) = pipe("read");
        let start = Instant::now();
        let limit = Duration::from_millis(500);
        let stuck = reader.load(&name, 0, &AtomicBool::new(false), limit);
        assert_eq!(stuck, Err(Failure::Stalled));
        assert!(start.elapsed() < limit + STOP_LIMIT + Duration::from_secs(1));
        let next = Instant::now();
        assert_song(&read(reader, &files[0]).unwrap());
        assert!(next.elapsed() < Duration::from_secs(1));
    });
}

/// The decoder of a busy computer, or of a slow disk, may take seconds for the first picture.
#[cfg(windows)]
#[test]
fn a_picture_that_comes_late_is_waited_for() {
    let facts = of_late_pictures(Some(Duration::from_secs(3)), LOAD_LIMIT);
    assert_eq!(
        (facts.colour.transfer, facts.unseen),
        (Some("bt709"), false)
    );
}

/// What a picture that never came would have said is not taken for something it does not say.
#[cfg(windows)]
#[test]
fn a_picture_that_never_comes_is_told() {
    let facts = of_late_pictures(None, Duration::from_secs(1));
    assert_eq!((facts.colour.transfer, facts.unseen), (None, true));
}

/// Whether a picture is interlaced is known only once it is shown, which is later than its colours
/// are.
#[cfg(windows)]
#[test]
fn an_interlaced_picture_is_always_told() {
    if !on_one_processor("an_interlaced_picture_is_always_told") {
        return;
    }
    let file = paths::repo_root().join("core/tests/fixtures/convert/interlaced.ts");
    with_reader(move |reader| {
        for _ in 0..10 {
            assert!(read(reader, &file).unwrap().video_facts.interlaced);
        }
    });
}

/// A video whose picture cannot be decoded: the codec of its sample entry is renamed.
#[test]
fn a_picture_that_never_decodes_is_not_waited_for() {
    let Some(files) = samples(&["h264-1080p.mp4"]) else {
        return;
    };
    let mut bytes = fs::read(&files[0]).unwrap();
    let find = |bytes: &[u8], from: usize, name: &[u8]| {
        from + bytes[from..].windows(4).position(|w| w == name).unwrap()
    };
    let at = find(&bytes, find(&bytes, 0, b"stsd"), b"avc1");
    bytes[at..at + 4].copy_from_slice(b"zzzz");
    let dir = tempfile::tempdir().unwrap();
    let broken = dir.path().join("broken.mp4");
    fs::write(&broken, bytes).unwrap();
    with_reader(move |reader| {
        let _dir = dir;
        let start = Instant::now();
        let result = read(reader, &broken);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(1), "{took:?} {result:?}");
    });
}

#[test]
fn network_addresses_are_refused_and_windows_paths_are_not() {
    for address in [
        "http://host/a.mp3",
        "HTTPS://host/a.mp3",
        "smb://host/a.mp3",
        "file:///a.mp3",
        "edl://a.mp3",
        "memory://#EXTM3U",
        "lavf://concat:a|b",
        "av://dshow:video=camera",
    ] {
        assert!(is_address(Path::new(address)), "{address}");
    }
    for path in [
        r"C:\a.mp3",
        "C:/a.mp3",
        "C://a.mp3",
        r"\\server\share\a.mp3",
        r"\\?\C:\a.mp3",
        "/music/a://b.mp3",
        "a.mp3",
    ] {
        assert!(!is_address(Path::new(path)), "{path}");
    }
    with_reader(|reader| {
        assert_eq!(
            read(reader, Path::new("http://127.0.0.1:1/a.mp3")),
            Err(Failure::Refused(Refusal::Network))
        );
    });
}

/// Playlists and the like, in the folder of a song they name or naming a server: none is followed.
#[test]
fn a_file_that_points_elsewhere_is_not_followed() {
    let Some(files) = samples(&["audio/flac-folder/track.flac"]) else {
        return;
    };
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let url = format!("http://{}/a.flac", server.local_addr().unwrap());
    let dir = tempfile::tempdir().unwrap();
    fs::copy(&files[0], dir.path().join("track.flac")).unwrap();
    let mut lists = Vec::new();
    for (i, target) in ["track.flac", url.as_str()].into_iter().enumerate() {
        for (name, text) in [
            ("m3u", format!("#EXTM3U\n{target}\n")),
            (
                "pls",
                format!("[playlist]\nFile1={target}\nNumberOfEntries=1\n"),
            ),
            ("edl", format!("# mpv EDL v0\n{target}\n")),
            (
                "cue",
                format!("FILE \"{target}\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n"),
            ),
            ("ffconcat", format!("ffconcat version 1.0\nfile {target}\n")),
            (
                "m3u8",
                format!("#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXTINF:3,\n{target}\n#EXT-X-ENDLIST\n"),
            ),
        ] {
            let path = dir.path().join(format!("{i}.{name}"));
            fs::write(&path, text).unwrap();
            lists.push(path);
        }
    }
    with_reader(move |reader| {
        let _dir = dir;
        for list in &lists {
            assert_eq!(read(reader, list), refused_as_not_media(), "{list:?}");
        }
        assert_eq!(
            server.accept().map(drop).map_err(|e| e.kind()),
            Err(ErrorKind::WouldBlock)
        );
    });
}

#[test]
#[ignore = "timing only: run in release"]
fn twenty_reads_of_a_large_video() {
    let Some(files) = samples(&["hevc10-hdr10-2160p.mp4"]) else {
        return;
    };
    with_reader(move |reader| {
        let best = (0..5)
            .map(|_| {
                let start = Instant::now();
                for _ in 0..20 {
                    read(reader, &files[0]).unwrap();
                }
                start.elapsed()
            })
            .min()
            .unwrap();
        eprintln!("20 x {}: {best:?}", files[0].display());
    });
}

#[test]
#[ignore = "timing only: run in release"]
fn a_hundred_songs() {
    let Some(files) = samples(&[SONG, "audio/no-cover.opus", "audio/flac-folder/track.flac"])
    else {
        return;
    };
    with_reader(move |reader| {
        for file in &files {
            let best = (0..5)
                .map(|_| {
                    let start = Instant::now();
                    for _ in 0..100 {
                        read(reader, file).unwrap();
                    }
                    start.elapsed()
                })
                .min()
                .unwrap();
            eprintln!("100 x {}: {best:?}", file.display());
        }
    });
}

#[test]
fn a_video_says_how_it_is_turned_scanned_and_shown() {
    let Some(files) = samples(&[
        "h264-1080p.mp4",
        "rotated-90.mp4",
        "mpeg2-interlaced.ts",
        "360-equirect-mono.mp4",
        "360-equirect-mono.mkv",
    ]) else {
        return;
    };
    with_reader(move |reader| {
        let facts: Vec<_> = files
            .iter()
            .map(|file| read(reader, file).unwrap().video_facts)
            .collect();
        assert_eq!(facts[0].extension, "mp4");
        assert_eq!(facts[0].other_videos, 0);
        assert_eq!(facts[0].pixel_format.as_deref(), Some("yuv420p"));
        // The header says it.
        assert!((6_000_000..7_000_000).contains(&facts[0].bitrate.unwrap()));
        assert_eq!(
            facts.iter().map(|f| f.rotation).collect::<Vec<_>>(),
            [0, 270, 0, 0, 0]
        );
        assert_eq!(
            facts.iter().map(|f| f.interlaced).collect::<Vec<_>>(),
            [false, false, true, false, false]
        );
        assert_eq!(
            facts.iter().map(|f| f.spherical).collect::<Vec<_>>(),
            [false, false, false, true, true]
        );
    });
}

/// Every name mpv gives for the colours of a picture, or nothing for it, is one `setparams` takes.
#[test]
fn every_colour_name_of_mpv_is_one_ffmpeg_takes() {
    let Some(ffmpeg) = paths::bundled_ffmpeg() else {
        return;
    };
    let levels = ["auto", "limited", "full"];
    let matrices = [
        "auto",
        "bt.601",
        "bt.709",
        "smpte-240m",
        "bt.2020-ncl",
        "bt.2020-cl",
        "bt.2100-pq",
        "bt.2100-hlg",
        "dolbyvision",
        "rgb",
        "xyz",
        "ycgco",
        "ycgco-re",
        "ycgco-ro",
    ];
    let primaries = [
        "auto",
        "bt.601-525",
        "bt.601-625",
        "bt.709",
        "bt.2020",
        "bt.470m",
        "apple",
        "adobe",
        "prophoto",
        "cie1931",
        "dci-p3",
        "display-p3",
        "v-gamut",
        "s-gamut",
        "ebu3213",
        "film-c",
        "aces-ap0",
        "aces-ap1",
    ];
    let gammas = [
        "auto", "bt.1886", "srgb", "linear", "gamma1.8", "gamma2.0", "gamma2.2", "gamma2.4",
        "gamma2.6", "gamma2.8", "prophoto", "pq", "hlg", "v-log", "s-log1", "s-log2", "st428",
    ];
    let mut given = Vec::new();
    for n in 0..primaries.len().max(gammas.len()).max(matrices.len()) {
        let of = |names: &[&'static str]| names[n % names.len()];
        let said = colour(of(&levels), of(&matrices), of(&primaries), of(&gammas));
        given.push(said);
    }
    // What the SD curve of the screen stands for.
    given.push(colour("limited", "bt.601", "bt.601-625", "bt.1886"));
    let dir = tempfile::tempdir().unwrap();
    let raw = dir.path().join("grey.raw");
    std::fs::write(&raw, [128u8; 64 * 64 * 3 / 2]).unwrap();
    for said in given {
        let params: Vec<String> = [
            ("range", said.range),
            ("colorspace", said.matrix),
            ("color_primaries", said.primaries),
            ("color_trc", said.transfer),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some(format!("{key}={}", value?)))
        .collect();
        if params.is_empty() {
            continue;
        }
        let mut filter = format!("setparams={}", params.join(":"));
        if !said.unscaled {
            filter.push_str(",format=nv12");
        }
        let run = std::process::Command::new(&ffmpeg)
            .args([
                "-nostdin", "-v", "error", "-f", "rawvideo", "-pix_fmt", "yuv420p",
            ])
            .args(["-s", "64x64", "-i"])
            .arg(&raw)
            .args([
                "-vf",
                &filter,
                "-c:v",
                "libsvtav1",
                "-f",
                "matroska",
                "pipe:1",
            ])
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{filter}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
    }
}

#[test]
fn a_reader_decodes_a_picture_with_one_thread() {
    libmpv::run_mpv(60, |dll| {
        let mpv = silent(&MpvLib::load(&dll).unwrap()).unwrap();
        let threads = mpv.get_property_string("options/vd-lavc-threads");
        assert_eq!(threads.unwrap(), "1");
    });
}
