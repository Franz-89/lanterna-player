use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Instant;

use super::*;
use crate::cast::media::{AudioCodec, Container, Hdr, VideoCodec};

#[path = "../../../tests/common/mpv.rs"]
mod libmpv;
#[path = "../../../tests/common/paths.rs"]
mod paths;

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
                sample_rate: 44_100,
                depth: 16,
                language: None,
                title: None,
            }]
        );
        assert_eq!(
            facts.cover,
            Some(Cover {
                ff_index: 1,
                codec: "mjpeg".into()
            })
        );
        assert_eq!(facts.chapters, 0);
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

/// The demuxer does not know the sample format of ALAC: only a decoder does, one track at a time.
#[test]
fn every_alac_track_gets_its_depth() {
    let file = paths::repo_root().join("core/tests/fixtures/convert/two-alac.m4a");
    with_reader(move |reader| {
        for _ in 0..2 {
            let facts = read(reader, &file).unwrap();
            let tracks: Vec<_> = facts
                .audio
                .iter()
                .map(|a| (a.ff_index, a.depth, a.language.as_deref()))
                .collect();
            assert_eq!(tracks, [(0, 16, Some("eng")), (1, 24, Some("ita"))]);
        }
    });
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
