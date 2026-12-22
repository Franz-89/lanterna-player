//! Opening, transport controls, lifecycle, thumbnails and the cast description of a loaded file.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::common::http::{loopback_file_server, mpv_has_http};
use crate::common::mpv::run_mpv;
use crate::common::paths::{sample, sample_or_skip};
use crate::common::poll::poll_until;
use crate::support::*;
use lanterna_core::engine::mpv::{Mpv, MpvLib, MpvNode};
use lanterna_core::{
    CoreError, EndReason, MediaInfo, MediaKind, PlaybackState, Player, PlayerConfig,
    PlayerListener, SeekPrecision, ThumbnailGenerator, TrackKind,
};

#[test]
fn lib_loads_and_reports_version() {
    run_mpv(30, |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        assert!(lib.client_api_version() >> 16 >= 2);
        assert!(!lib.error_string(-4).is_empty());
        assert!(matches!(
            MpvLib::load(Path::new("Z:/nope/libmpv.dll")),
            Err(CoreError::LibraryLoad(_))
        ));
    });
}

#[test]
fn bundled_libmpv_has_the_declared_demuxers_and_decoders() {
    run_mpv(30, |dll| {
        let mpv = Mpv::new(MpvLib::load(&dll).unwrap(), &[]).unwrap();
        let demuxers = mpv.get_property_node("demuxer-lavf-list").unwrap();
        let demuxers: std::collections::HashSet<_> = demuxers
            .as_array()
            .unwrap()
            .iter()
            .filter_map(MpvNode::as_str)
            .flat_map(|names| names.split(','))
            .collect();
        let decoders = mpv.get_property_node("decoder-list").unwrap();
        let decoders: std::collections::HashSet<_> = decoders
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|decoder| decoder.get("codec").and_then(MpvNode::as_str))
            .collect();
        // FFmpeg calls the Shorten demuxer `shn` and the MPEG program-stream demuxer `mpeg`.
        let expected_demuxers = [
            "matroska",
            "mov",
            "mp3",
            "aac",
            "flac",
            "wav",
            "w64",
            "aiff",
            "caf",
            "au",
            "ogg",
            "asf",
            "ape",
            "wv",
            "tta",
            "tak",
            "mpc8",
            "shn",
            "ac3",
            "eac3",
            "dts",
            "truehd",
            "mlp",
            "mpeg",
            "mpegts",
            "amr",
            "rm",
            "dsf",
            "iff",
            "wtv",
            "ivf",
            "nut",
            "yuv4mpegpipe",
            "avi",
            "bink",
            "flv",
            "mxf",
            "dv",
            "m4v",
            "mpegvideo",
            "dhav",
            "nsv",
            "nuv",
            "gxf",
            "dtshd",
            "gsm",
            "voc",
            "vqf",
        ];
        let expected_decoders = [
            "mp3",
            "aac",
            "flac",
            "opus",
            "vorbis",
            "wmav2",
            "ape",
            "wavpack",
            "tta",
            "tak",
            "musepack8",
            "shorten",
            "ac3",
            "eac3",
            "dts",
            "truehd",
            "mlp",
            "mp2",
            "amr_nb",
            "amr_wb",
            "cook",
            "dsd_lsbf",
            "dsd_msbf",
            "speex",
            "alac",
            "pcm_s16le",
            "h264",
            "hevc",
            "av1",
            "vp9",
            "mpeg2video",
            "mpeg4",
            "wmv3",
            "vc1",
            "binkvideo",
            "amv",
            "rv40",
            "dvvideo",
            "theora",
            "mp1",
            "jpeg2000",
            "gsm",
            "twinvq",
            "pcm_u8",
            "mjpeg",
            "png",
            "apng",
            "gif",
            "webp",
            "bmp",
            "tiff",
            "qoi",
            "exr",
            "psd",
            "targa",
            "dds",
            "pcx",
            "sgi",
            "sunrast",
            "pbm",
            "pgm",
            "ppm",
            "pam",
            "pfm",
            "hdr",
            "jpegls",
            "dpx",
            "xwd",
            "xbm",
        ];
        let missing_demuxers: Vec<_> = expected_demuxers
            .into_iter()
            .filter(|name| !demuxers.contains(name))
            .collect();
        let missing_decoders: Vec<_> = expected_decoders
            .into_iter()
            .filter(|name| !decoders.contains(name))
            .collect();
        assert!(
            missing_demuxers.is_empty() && missing_decoders.is_empty(),
            "missing demuxers: {missing_demuxers:?}; missing decoders: {missing_decoders:?}"
        );
    });
}

#[test]
fn open_reports_file_loaded_and_duration() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "h264-1080p.mp4");
        assert!(
            (info.duration - 30.0).abs() < 1.0,
            "duration {}",
            info.duration
        );
        assert_eq!((info.video_width, info.video_height), (1920, 1080));
        assert_eq!(info.kind, MediaKind::Video);
        assert!(info.tracks.iter().any(|t| t.kind == TrackKind::Video));
        wait_for(10, "state duration", || f.player.state().duration > 29.0);
        wait_for(10, "playback advances", || f.player.state().position > 0.3);
        assert!(f.rec.states.load(Ordering::SeqCst) > 0);
        assert!(f.player.state().path.is_some());
        f.player.shutdown();
    });
}

#[test]
fn the_sleep_fade_never_changes_the_users_volume_and_a_volume_set_during_it_is_taken_at_once() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        f.player.set_volume(80.0).unwrap();
        assert_eq!(f.player.state().volume, 80.0);
        f.player.set_fade_gain(0.5).unwrap();
        // The state keeps showing the user's volume while the output is faded.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(f.player.state().volume, 80.0);
        // A user change during the fade is the user's volume at once, with no beat in between.
        f.player.set_volume(60.0).unwrap();
        assert_eq!(f.player.state().volume, 60.0);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(f.player.state().volume, 60.0);
        f.player.set_fade_gain(1.0).unwrap();
        assert_eq!(f.player.state().volume, 60.0);
        // The limit holds.
        f.player.set_volume(500.0).unwrap();
        assert_eq!(f.player.state().volume, lanterna_core::VOLUME_MAX);
        f.player.shutdown();
    });
}

#[test]
fn hevc_hdr_sample_opens() {
    run_mpv(60, |dll| {
        let f = start(&dll, |cfg| cfg.settings.hardware_decoding = false);
        assert!(f.player.statistics().unwrap().is_none());
        let info = open_and_wait(&f, "hevc10-hdr10-2160p.mp4");
        assert!((info.duration - 15.0).abs() < 1.0);
        assert_eq!(info.video_width, 3840);
        wait_for(15, "decoded HDR statistics", || {
            f.player
                .statistics()
                .unwrap()
                .is_some_and(|s| s.hdr == Some(true))
        });
        let stats = f.player.statistics().unwrap().unwrap();
        assert_eq!(stats.source, info.path);
        assert_eq!(stats.resolution, Some((3840, 2160)));
        assert_eq!(stats.video_codec.as_deref(), Some("hevc"));
        assert_eq!(stats.hardware_decoder.as_deref(), Some("no"));
        assert_eq!(stats.dolby_vision, Some(false));
        f.player.shutdown();
    });
}

#[test]
fn http_hls_blocks_file_segments() {
    run_mpv(90, |dll| {
        let segment_name = "mpeg2-interlaced.ts";
        if !mpv_has_http(&dll) || !sample_or_skip(segment_name, true) {
            return;
        }
        let segment = sample(segment_name, true);
        let segments = loopback_file_server();
        let segment_url = segments.set_file(&segment, "video/mp2t", None);
        let manifests = loopback_file_server();
        let data = tempfile::tempdir().unwrap();
        let playback_log = data.path().join("mpv.log");
        let manifest_url = |segment_url: &str| {
            let path = data.path().join("media.m3u8");
            std::fs::write(
                &path,
                format!(
                    "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\n{segment_url}\n#EXT-X-ENDLIST\n"
                ),
            )
            .unwrap();
            manifests.set_file(path, "application/vnd.apple.mpegurl", None)
        };
        let f = start(&dll, |cfg| {
            cfg.mpv_options
                .push(("log-file".into(), playback_log.to_str().unwrap().into()));
        });
        f.player.open_address(&manifest_url(&segment_url)).unwrap();
        wait_for(15, "HTTP HLS playback", || {
            f.rec.restarts.load(Ordering::SeqCst) != 0
        });
        assert!(segments.requests_served() > 0);

        let path = segment.to_str().unwrap().replace('\\', "/");
        let url = manifest_url(&format!("file:///{}", path.trim_start_matches('/')));
        f.player.open_address(&url).unwrap();
        wait_for(15, "local segment refused", || {
            !f.rec.errors.lock().unwrap().is_empty()
        });
        assert_eq!(f.rec.loaded.lock().unwrap().len(), 1);
        let log = std::fs::read_to_string(&playback_log).unwrap();
        assert!(log.contains("Protocol 'file' not on whitelist 'http,https,tcp,tls,crypto'"));

        let thumbs =
            ThumbnailGenerator::new(MpvLib::load(&dll).unwrap(), &data.path().join("thumbs"))
                .unwrap();
        assert!(thumbs.thumbnail_at(Path::new(&url), 0.0).is_err());
        if sample_or_skip("h264-1080p.mp4", true) {
            let mp4 = segments.set_file(sample("h264-1080p.mp4", true), "video/mp4", None);
            assert!(thumbs.thumbnail_at(Path::new(&mp4), 5.0).unwrap().is_file());
        }
        assert!(thumbs.thumbnail_at(&segment, 0.0).unwrap().is_file());
        open_and_wait(&f, segment_name);
        f.player.shutdown();
    });
}

#[test]
fn a_guarded_seek_runs_asynchronously_and_accepts_only_the_current_load() {
    run_mpv(60, |dll| {
        let f = start(&dll, |cfg| cfg.settings.remember_position = false);
        let first = open_and_wait(&f, "h264-1080p.mp4");
        let p = &f.player;
        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);
        p.seek_loaded_file(first.loaded_at, 12.0).unwrap();
        wait_for(10, "guarded seek", || {
            (p.state().position - 12.0).abs() < 1.5
        });

        let second = open_and_wait(&f, "h264-1080p.mp4");
        wait_for(10, "reopened at the start", || p.state().position < 1.5);
        p.seek_loaded_file(first.loaded_at, 20.0).unwrap();
        assert!(!poll_until(
            Duration::from_millis(300),
            Duration::from_millis(20),
            || { p.state().position > 1.5 }
        ));
        p.seek_loaded_file(second.loaded_at, 20.0).unwrap();
        wait_for(10, "guarded seek after reopen", || {
            (p.state().position - 20.0).abs() < 1.5
        });
        p.shutdown();
    });
}

#[test]
fn a_player_that_waits_for_a_tv_never_starts() {
    run_mpv(60, |dll| {
        let f = start(&dll, |cfg| cfg.settings.remember_position = false);
        let info = open_and_wait(&f, "h264-1080p.mp4");
        let p = &f.player;
        let is_silent = |what: &str| {
            wait_for(10, what, || p.state().paused);
            let at = p.state().position;
            std::thread::sleep(Duration::from_millis(700));
            let st = p.state();
            assert!(
                st.paused && (st.position - at).abs() < 0.05,
                "{what}: {st:?}"
            );
        };
        // A cast begins in the middle of a file, and another file is opened during it.
        p.set_waiting(true);
        p.set_paused(true).unwrap();
        is_silent("the file being cast");
        open_and_wait(&f, "h264-1080p.mp4");
        is_silent("a file opened during the cast");
        // Neither do the ways that start a file here.
        p.set_paused(false).unwrap();
        is_silent("told to play");
        p.toggle_pause().unwrap();
        is_silent("toggled");
        p.set_waiting(false);
        p.set_paused(false).unwrap();
        wait_for(10, "playing", || {
            !p.state().paused && p.state().position > 0.3
        });

        // The same for a cast of a file that had ended: the player is paused by the end, not by the user.
        p.seek_absolute_with(info.duration - 0.5, SeekPrecision::Exact)
            .unwrap();
        wait_for(20, "end of the file", || {
            p.state().eof_reached && p.state().paused
        });
        p.set_waiting(true);
        p.set_paused(true).unwrap();
        open_and_wait(&f, "h264-1080p.mp4");
        is_silent("a file opened after the end of the one being cast");

        // Such a file goes on where the TV was, not from the beginning.
        p.seek_absolute_with(info.duration - 0.5, SeekPrecision::Exact)
            .unwrap();
        p.set_waiting(false);
        p.set_paused(false).unwrap();
        wait_for(20, "end of the file", || {
            p.state().eof_reached && p.state().paused
        });
        let load = p.loaded_at().unwrap();
        p.set_position_elsewhere(load, 12.0);
        p.move_from_elsewhere(load, 12.0);
        p.set_paused(false).unwrap();
        wait_for(10, "playing on from the position of the TV", || {
            let st = p.state();
            !st.paused && st.position > 12.2
        });
        assert!(p.state().position < 14.0, "{:?}", p.state());
        p.shutdown();
    });
}

#[test]
fn a_file_opened_after_the_end_of_another_plays_at_once() {
    run_mpv(60, |dll| {
        let f = start(&dll, |cfg| cfg.settings.remember_position = false);
        let info = open_and_wait(&f, "h264-1080p.mp4");
        let p = &f.player;
        p.seek_absolute_with(info.duration - 0.5, SeekPrecision::Exact)
            .unwrap();
        wait_for(20, "end of the file", || {
            p.state().eof_reached && p.state().paused
        });

        open_and_wait(&f, "h264-1080p.mp4");
        wait_for(10, "the next file plays", || {
            let st = p.state();
            !st.paused && !st.eof_reached && st.position > 0.3
        });

        // A pause of the user is not the end of a file: it stays.
        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);
        open_and_wait(&f, "h264-1080p.mp4");
        assert!(!poll_until(
            Duration::from_millis(500),
            Duration::from_millis(20),
            || !p.state().paused
        ));
        p.shutdown();
    });
}

#[test]
fn pause_seek_volume_speed_mute_reflected_in_state() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        let p = &f.player;

        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);
        p.toggle_pause().unwrap();
        wait_for(10, "unpaused", || !p.state().paused);
        p.set_paused(true).unwrap();
        wait_for(10, "paused again", || p.state().paused);

        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek absolute", || {
            (p.state().position - 20.0).abs() < 1.5
        });
        p.seek_relative(-10.0).unwrap();
        wait_for(10, "seek relative", || {
            (p.state().position - 10.0).abs() < 1.5
        });

        p.set_volume(55.0).unwrap();
        wait_for(10, "volume", || (p.state().volume - 55.0).abs() < 0.01);
        p.set_volume(500.0).unwrap();
        wait_for(10, "volume clamped", || {
            (p.state().volume - 130.0).abs() < 0.01
        });
        p.set_muted(true).unwrap();
        wait_for(10, "muted", || p.state().muted);

        p.set_speed(2.0).unwrap();
        wait_for(10, "speed", || (p.state().speed - 2.0).abs() < 0.01);
        p.set_speed(100.0).unwrap();
        wait_for(10, "speed clamped", || (p.state().speed - 4.0).abs() < 0.01);

        assert!(matches!(
            p.set_volume(f64::NAN),
            Err(CoreError::InvalidArgument(_))
        ));
        p.shutdown();
    });
}

#[test]
fn mkv_media_info_lists_tracks() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let audio: Vec<_> = info
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .collect();
        let subs: Vec<_> = info
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .collect();
        assert_eq!(audio.len(), 2, "{:?}", info.tracks);
        assert_eq!(subs.len(), 1);
        let langs: Vec<_> = audio.iter().filter_map(|t| t.lang.as_deref()).collect();
        assert!(
            langs.contains(&"ita") && langs.contains(&"eng"),
            "{langs:?}"
        );
        assert_eq!(subs[0].lang.as_deref(), Some("ita"));
        assert!(!subs[0].external);
        assert!((info.duration - 20.0).abs() < 1.0);
        f.player.shutdown();
    });
}

#[test]
fn truncated_file_does_not_panic() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        f.player.open(&sample("truncated.mp4", true)).unwrap();
        wait_for(30, "error or end of playback", || {
            !f.rec.errors.lock().unwrap().is_empty() || !f.rec.eof.lock().unwrap().is_empty()
        });
        let errors = f.rec.errors.lock().unwrap().clone();
        assert!(!errors.is_empty(), "no error reported for a damaged file");
        assert!(f.rec.eof.lock().unwrap().contains(&EndReason::Error));
        // The player stays usable.
        open_and_wait(&f, "multi-audio-subs.mkv");
        f.player.shutdown();
    });
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        assert!(f.player.open(Path::new("Z:/missing/none.mkv")).is_err());
        assert!(f.player.seek_absolute(f64::INFINITY).is_err());
        // No file loaded: commands that need one must fail or no-op, never panic.
        let _ = f.player.next_chapter();
        let _ = f.player.previous_chapter();
        let _ = f.player.select_audio(99);
        let _ = f.player.seek_absolute(5.0);
        assert!(!f.player.next_in_folder().unwrap());
        assert!(!f.player.previous_in_folder().unwrap());
        f.player.shutdown();
    });
}

#[test]
fn ab_loop_is_active_only_for_its_file() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "h264-1080p.mp4");
        wait_for(10, "first frame", || {
            f.rec.restarts.load(Ordering::SeqCst) != 0
        });
        let prop = |name| f.player.mpv_property(name).unwrap();
        f.player.set_ab_loop(&info.path, Some((1.0, 2.0))).unwrap();
        assert_eq!(prop("ab-loop-a").parse::<f64>().unwrap(), 1.0);
        assert_eq!(prop("ab-loop-b").parse::<f64>().unwrap(), 2.0);
        f.player.set_ab_loop("stale path", None).unwrap();
        assert_eq!(prop("ab-loop-a").parse::<f64>().unwrap(), 1.0);
        f.player.set_ab_loop(&info.path, None).unwrap();
        assert_eq!(
            (prop("ab-loop-a"), prop("ab-loop-b")),
            ("no".into(), "no".into())
        );
        f.player.set_ab_loop(&info.path, Some((1.0, 2.0))).unwrap();
        open_and_wait(&f, "multi-audio-subs.mkv");
        assert_eq!(
            (prop("ab-loop-a"), prop("ab-loop-b")),
            ("no".into(), "no".into())
        );
    });
}

#[test]
fn automatic_deinterlacing_only_activates_for_interlaced_video() {
    let interlaced = "mpeg2-interlaced.ts";
    let progressive = "h264-1080p.mp4";
    if ![interlaced, progressive]
        .into_iter()
        .all(|n| sample_or_skip(n, true))
    {
        return;
    }
    run_mpv(60, move |dll| {
        let f = start(&dll, |_| {});
        assert_eq!(f.player.mpv_property("deinterlace").unwrap(), "auto");
        for (sample, expected) in [
            (progressive, "no"),
            (interlaced, "yes"),
            (progressive, "no"),
        ] {
            let restarts = f.rec.restarts.load(Ordering::SeqCst);
            open_and_wait(&f, sample);
            wait_for(10, "automatic deinterlacing", || {
                f.rec.restarts.load(Ordering::SeqCst) > restarts
                    && f.player
                        .mpv_property("deinterlace-active")
                        .is_ok_and(|value| value == expected)
            });
            eprintln!("{sample}: deinterlace-active={expected}");
        }
    });
}

#[test]
fn chapter_commands_are_safe_without_chapters() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        f.player.next_chapter().unwrap();
        f.player.previous_chapter().unwrap();
        f.player.shutdown();
    });
}

#[test]
fn screenshot_works_or_fails_cleanly_headless() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        let out = f.data.path().join("shot.png");
        match f.player.screenshot(&out) {
            Ok(()) => assert!(out.is_file()),
            Err(e) => eprintln!("screenshot unavailable with vo=null (expected): {e}"),
        }
        f.player.shutdown();
    });
}

#[test]
fn shutdown_is_clean_idempotent_and_blocks_further_use() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        let t = Instant::now();
        f.player.shutdown();
        f.player.shutdown();
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "shutdown took {:?}",
            t.elapsed()
        );
        assert!(matches!(f.player.toggle_pause(), Err(CoreError::Shutdown)));
        assert!(matches!(
            f.player.open(&sample("h264-1080p.mp4", true)),
            Err(CoreError::Shutdown)
        ));

        // Dropping without an explicit shutdown must not hang either.
        let g = start(&dll, |_| {});
        open_and_wait(&g, "multi-audio-subs.mkv");
        drop(g);
    });
}

#[test]
fn listener_panic_does_not_kill_the_player() {
    struct Bad(AtomicUsize);
    impl PlayerListener for Bad {
        fn on_state_changed(&self, _: PlaybackState) {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("boom");
        }
        fn on_file_loaded(&self, _: MediaInfo) {
            panic!("boom");
        }
        fn on_end_of_file(&self, _: EndReason) {}
        fn on_error(&self, _: String) {}
    }
    run_mpv(60, |dll| {
        let data = tempfile::tempdir().unwrap();
        let bad = Arc::new(Bad(AtomicUsize::new(0)));
        let p = Player::new(
            PlayerConfig::new(dll, data.path().to_path_buf()),
            bad.clone(),
        )
        .unwrap();
        p.open(&sample("multi-audio-subs.mkv", true)).unwrap();
        wait_for(20, "events keep flowing", || {
            bad.0.load(Ordering::SeqCst) > 5
        });
        p.shutdown();
    });
}

#[test]
fn thumbnails_are_produced_cached_and_cancelled() {
    run_mpv(120, |dll| {
        let lib = MpvLib::load(&dll).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let gen_ = Arc::new(ThumbnailGenerator::new(lib, cache.path()).unwrap());
        let video = sample("h264-1080p.mp4", true);

        let p1 = gen_.thumbnail_at(&video, 12.3).unwrap();
        let bytes = std::fs::read(&p1).unwrap();
        assert_eq!(&bytes[..3], &[0xFF, 0xD8, 0xFF], "not a JPEG");
        assert!(bytes.len() > 500);
        // Same 5 s bucket -> same cached file, no new work.
        let t = Instant::now();
        assert_eq!(gen_.thumbnail_at(&video, 14.9).unwrap(), p1);
        assert!(t.elapsed() < Duration::from_millis(200));
        // Different bucket -> different file.
        let p2 = gen_.thumbnail_at(&video, 25.0).unwrap();
        assert_ne!(p1, p2);
        assert!(p2.is_file());

        // A burst of requests for one file: the last one succeeds, superseded ones are cancelled or done.
        let handles: Vec<_> = [1.0, 6.0, 11.0, 16.0, 21.0]
            .into_iter()
            .map(|s| {
                let (g, v) = (gen_.clone(), video.clone());
                std::thread::spawn(move || {
                    let r = g.thumbnail_at(&v, s);
                    (s, r)
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for (s, r) in &results {
            match r {
                Ok(p) => assert!(p.is_file(), "{s}"),
                Err(CoreError::Cancelled) => {}
                Err(e) => panic!("unexpected error for {s}: {e}"),
            }
        }
        assert!(results.iter().any(|(_, r)| r.is_ok()));

        assert!(matches!(
            gen_.thumbnail_at(&video, -1.0),
            Err(CoreError::InvalidArgument(_))
        ));
        assert!(gen_.thumbnail_at(Path::new("Z:/missing.mp4"), 1.0).is_err());
        // A time past the end is clamped by mpv to the last frame; either outcome is acceptable, no panic.
        if let Ok(p) = gen_.thumbnail_at(&video, 5000.0) {
            assert!(p.is_file());
        }
        gen_.shutdown();
        assert!(matches!(
            gen_.thumbnail_at(&video, 40.0),
            Err(CoreError::Shutdown)
        ));
    });
}

#[test]
fn seek_precision_frame_step_and_restart_notification() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        let p = &f.player;
        wait_for(10, "first restart", || {
            f.rec.restarts.load(Ordering::SeqCst) > 0
        });
        p.set_paused(true).unwrap();
        wait_for(10, "paused", || p.state().paused);

        p.seek_absolute_with(10.0, SeekPrecision::Keyframes)
            .unwrap();
        wait_for(10, "keyframe seek", || {
            (p.state().position - 10.0).abs() < 3.0
        });
        p.seek_absolute_with(12.0, SeekPrecision::Exact).unwrap();
        wait_for(10, "exact seek", || (p.state().position - 12.0).abs() < 0.1);

        // Headless (vo=null) mpv does not reliably report the new time-pos after a frame step, so only
        // the commands and the paused state are checked here; the real position change is verified
        // by the Windows app tests with a real video output.
        p.frame_step().unwrap();
        p.frame_back_step().unwrap();
        // The back step can unpause for a moment while mpv seeks, so wait for the paused state to settle.
        wait_for(5, "paused after the frame steps", || p.state().paused);
        p.shutdown();
    });
}

#[test]
fn folder_position_and_resume_position_are_reported() {
    run_mpv(90, |dll| {
        let data = tempfile::tempdir().unwrap();
        let config = |dll: &Path| {
            let mut cfg = resume_config(dll, data.path(), TEST_RESUME_RULES);
            cfg.settings.audio_languages = vec!["en".into()];
            cfg
        };
        let rec = Arc::new(Recorder::default());
        let p = Player::new(config(&dll), rec.clone()).unwrap();
        assert_eq!(p.folder_position(), None);
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        let (idx, count) = p.folder_position().expect("playlist after open");
        assert!(count >= 1 && idx < count);
        assert_eq!(
            rec.loaded.lock().unwrap().last().unwrap().resume_position,
            None
        );
        p.seek_absolute(20.0).unwrap();
        wait_for(10, "seek", || (p.state().position - 20.0).abs() < 1.5);
        p.shutdown();
        drop(p);

        // A second player sharing the data dir resumes and says so.
        let rec = Arc::new(Recorder::default());
        let p = Player::new(config(&dll), rec.clone()).unwrap();
        p.open(&sample("h264-1080p.mp4", true)).unwrap();
        wait_for(20, "loaded", || !rec.loaded.lock().unwrap().is_empty());
        let r = rec
            .loaded
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .resume_position
            .expect("resume position");
        assert!((r - 20.0).abs() < 2.5, "{r}");
        p.shutdown();
    });
}

#[test]
fn buffered_position_is_reported_while_playing() {
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        open_and_wait(&f, "h264-1080p.mp4");
        wait_for(15, "buffered > 0", || f.player.state().buffered > 0.5);
        f.player.shutdown();
    });
}

#[test]
fn load_notification_is_prompt_and_ordered() {
    run_mpv(90, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "hevc10-hdr10-2160p.mp4");
        wait_for(20, "first restart", || {
            f.rec.restarts.load(Ordering::SeqCst) > 0
        });
        let log = f.rec.log.lock().unwrap().clone();
        let loaded_at = log.iter().find(|(_, e)| *e == Ev::Loaded).unwrap().0;
        let restart_at = log.iter().find(|(_, e)| *e == Ev::Restarted).unwrap().0;
        assert!(
            loaded_at <= restart_at,
            "loaded must come before the first restart: {log:?}"
        );
        // The listener is called right after the core received FILE_LOADED: mpv's playback thread is
        // then opening the decoders and the audio output, and any call to it waits for them. The
        // time shows it only when that thread is slower than the core, the calls always do.
        let lag = loaded_at.saturating_duration_since(info.loaded_at);
        assert!(
            lag < Duration::from_millis(50),
            "listener called {lag:?} after FILE_LOADED"
        );
        assert!(info.duration > 14.0 && info.video_width == 3840 && !info.tracks.is_empty());
        // Track changes are never reported before the file is loaded.
        assert!(
            log.first().map(|(_, e)| *e) != Some(Ev::TracksChanged),
            "{log:?}"
        );
        // A file with a subtitle selected in the hook, opened after another.
        open_and_wait(&f, "multi-audio-subs.mkv");
        assert_eq!(
            *f.rec.loaded_after_calls.lock().unwrap(),
            [0, 0],
            "calls to mpv between FILE_LOADED and the listener"
        );
        f.player.shutdown();
    });
}

#[test]
fn cast_media_describes_the_loaded_file() {
    use lanterna_core::cast::{AudioCodec, Container, Hdr, SubCodec, VideoCodec};
    if !sample_or_skip("multi-audio-subs.mkv", true)
        || !sample_or_skip("hevc10-hdr10-2160p.mp4", true)
    {
        return;
    }
    run_mpv(60, |dll| {
        let f = start(&dll, |_| {});
        let info = open_and_wait(&f, "multi-audio-subs.mkv");
        let m = f.player.cast_media().unwrap();
        assert_eq!(m.container, Container::Matroska);
        assert!(m.duration.is_some_and(|d| d > 0.0));
        let v = m.video.as_ref().expect("video");
        assert_eq!(v.codec, VideoCodec::H264);
        assert_eq!(v.bit_depth, 8);
        assert_eq!(v.hdr, Hdr::Sdr);
        let audio_tracks = info
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Audio)
            .count();
        let sub_tracks = info
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Subtitle)
            .count();
        assert_eq!(
            (m.audio.len(), m.subtitles.len()),
            (audio_tracks, sub_tracks)
        );
        assert!(m.audio.len() >= 2 && m.audio.iter().all(|a| a.channels >= 1));
        assert!(m.audio.iter().any(|a| matches!(
            a.codec,
            AudioCodec::Aac | AudioCodec::Ac3 | AudioCodec::Mp3 | AudioCodec::Opus
        )));
        assert!(m.subtitles.iter().any(|s| s.is_text()));
        eprintln!("multi-audio-subs.mkv: {m:?}");

        open_and_wait(&f, "hevc10-hdr10-2160p.mp4");
        // The decoder reports the pixel format and the transfer function a little after the file is loaded.
        wait_for(10, "10-bit HDR10 video parameters", || {
            f.player
                .cast_media()
                .ok()
                .and_then(|m| m.video)
                .is_some_and(|v| v.bit_depth == 10 && v.hdr == Hdr::Hdr10)
        });
        let m = f.player.cast_media().unwrap();
        eprintln!("hevc10-hdr10-2160p.mp4: {m:?}");
        assert_eq!(m.container, Container::Mp4);
        let v = m.video.as_ref().expect("video");
        assert_eq!(
            (v.codec.clone(), v.width, v.height, v.bit_depth, v.hdr),
            (VideoCodec::Hevc, 3840, 2160, 10, Hdr::Hdr10)
        );
        let _ = SubCodec::Srt;
        f.player.shutdown();
    });
}

#[test]
fn cast_media_container_of_audio_samples() {
    use lanterna_core::cast::{AudioCodec, Container};
    let names = [
        "audio/cover-embedded.mp3",
        "audio/flac-folder/track.flac",
        "audio/audiobook.m4b",
        "audio/no-cover.opus",
    ];
    if !names.iter().all(|n| sample_or_skip(n, true)) {
        return;
    }
    run_mpv(90, move |dll| {
        let f = start(&dll, |_| {});
        let mut got = Vec::new();
        for n in names {
            open_and_wait(&f, n);
            let format = f.player.mpv_property("file-format").unwrap();
            let m = f.player.cast_media().unwrap();
            eprintln!(
                "{n}: file-format={format:?} -> {:?} audio={:?} video={:?}",
                m.container,
                m.audio.iter().map(|a| a.codec.clone()).collect::<Vec<_>>(),
                m.video.is_some()
            );
            assert!(m.video.is_none(), "cover art is not video: {n}");
            got.push((m.container, m.audio[0].codec.clone()));
        }
        assert_eq!(got[0], (Container::Mp3, AudioCodec::Mp3));
        assert_eq!(got[1], (Container::Flac, AudioCodec::Flac));
        assert_eq!(got[2], (Container::Mp4, AudioCodec::Aac));
        assert_eq!(got[3], (Container::Ogg, AudioCodec::Opus));
        f.player.shutdown();
    });
}
