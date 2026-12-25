use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lanterna_core::convert::{Format, Kind, Phase, Saved, Tools};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::{EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener};

use super::*;

const RATE: u32 = 48_000;

/// Two seconds of one channel at `hz`, as a WAV.
fn tone(path: &Path, hz: u32) {
    let samples = 2 * RATE;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + samples * 2).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((samples * 2).to_le_bytes());
    for n in 0..samples {
        let turn = std::f64::consts::TAU * f64::from(n) * f64::from(hz) / f64::from(RATE);
        wav.extend(((turn.sin() * 16_000.0) as i16).to_le_bytes());
    }
    std::fs::write(path, wav).unwrap();
}

/// The frequency of the one tone in a 16-bit mono WAV that `ffmpeg` wrote.
fn pitch(path: &Path) -> u32 {
    let wav = std::fs::read(path).unwrap();
    let data = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
    let (pairs, _) = wav[data..].as_chunks::<2>();
    let samples: Vec<i16> = pairs.iter().map(|&pair| i16::from_le_bytes(pair)).collect();
    let rises = samples.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
    (rises as f64 * f64::from(RATE) / samples.len() as f64).round() as u32
}

fn run(ffmpeg: &Path, args: &[&str], output: &Path) {
    let done = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error"])
        .args(args)
        .arg(output)
        .status()
        .unwrap();
    assert!(done.success(), "{args:?}");
}

/// A film of two sound tracks, the first at 440 Hz and the second at 1320 Hz.
fn film(ffmpeg: &Path, dir: &Path) -> PathBuf {
    let [first, second, frames] = ["first.wav", "second.wav", "frames"].map(|n| dir.join(n));
    tone(&first, 440);
    tone(&second, 1320);
    std::fs::write(&frames, vec![0x80u8; 64 * 48 * 3 * 20]).unwrap();
    let film = dir.join("film.mkv");
    let [frames, first, second] = [&frames, &first, &second].map(|p| p.to_str().unwrap());
    #[rustfmt::skip]
    let args = [
        "-f", "rawvideo", "-pixel_format", "rgb24", "-video_size", "64x48", "-framerate", "10",
        "-i", frames, "-i", first, "-i", second, "-map", "0:v", "-map", "1:a", "-map", "2:a",
        "-c:v", "png", "-c:a", "aac", "-disposition:a:0", "default", "-disposition:a:1", "0",
    ];
    run(ffmpeg, &args, &film);
    film
}

struct Quiet;

impl PlayerListener for Quiet {
    fn on_state_changed(&self, _state: PlaybackState) {}
    fn on_file_loaded(&self, _info: MediaInfo) {}
    fn on_end_of_file(&self, _reason: EndReason) {}
    fn on_error(&self, _message: String) {}
}

/// A player paused on `film`, hearing its second sound track; it shows and sounds nothing.
fn player_on_the_second_track(libmpv: &Path, dir: &Path, film: &Path) -> Arc<Player> {
    let mut config = PlayerConfig::new(libmpv.to_path_buf(), dir.join("data"));
    config.mpv_options = [("vo", "null"), ("ao", "null"), ("pause", "yes")]
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .to_vec();
    let player = Player::new(config, Arc::new(Quiet)).unwrap();
    player.open(film).unwrap();
    // The second track is the third stream: the picture is the first.
    let heard = |stream| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while player.heard_audio().and_then(|heard| heard.1) != Some(stream) {
            assert!(Instant::now() < deadline, "stream {stream} is not heard");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    heard(1);
    player.select_audio(2).unwrap();
    heard(2);
    player
}

fn until(session: &mut Session, wanted: impl Fn(&Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        session.poll();
        if wanted(session) {
            return;
        }
        assert!(Instant::now() < deadline, "{:?}", session.view());
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn convert_takes_the_sound_track_being_heard() {
    let vendor = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/libmpv");
    let (libmpv, ffmpeg) = (vendor.join("libmpv-2.dll"), vendor.join("ffmpeg.exe"));
    if !libmpv.is_file() || !ffmpeg.is_file() {
        eprintln!("SKIP: no libmpv and ffmpeg in vendor/libmpv");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let film = film(&ffmpeg, dir.path());
    let tools = Tools {
        ffmpeg: Some(ffmpeg.clone()),
        mpv: Some(MpvLib::load(&libmpv).unwrap()),
        cache_dir: dir.path().to_path_buf(),
    };
    let mut session = Session::new(tools, Saved::default());
    until(&mut session, |s| s.view().ready);
    session.panel_opened(Some(&film));
    // Its formats wait to hear about the graphics card.
    until(&mut session, |s| {
        s.view().groups.iter().any(|group| !group.waiting)
    });
    session.choose(Kind::Video, Format::M4a);
    until(&mut session, |s| s.view().can_start);
    let player = player_on_the_second_track(&libmpv, dir.path(), &film);
    start(&mut session, player.heard_audio());
    player.shutdown();
    until(&mut session, |s| matches!(s.view().phase, Phase::Done(_)));
    let Phase::Done(summary) = session.view().phase else {
        unreachable!();
    };
    assert_eq!(summary.failed, []);
    let decoded = dir.path().join("decoded.wav");
    let made = summary.made[0].to_str().unwrap();
    run(&ffmpeg, &["-i", made, "-f", "wav"], &decoded);
    let heard = pitch(&decoded);
    assert!(heard.abs_diff(1320) < 30, "{heard} Hz");
}
