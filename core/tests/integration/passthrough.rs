//! Audio passthrough against the real libmpv: a load whose bitstream no device takes falls back to
//! decoded audio, and the user's retries (another device, the option off and on) neither hang
//! nor loop. The null output of a headless player accepts every format, which is the case of a
//! receiver that went away.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use crate::common::mpv::run_mpv;
use crate::support::*;
use lanterna_core::{Player, Settings};

/// A 12 s AC-3 file in `dir`, or `None` (printing why) without an ffmpeg that can write it.
fn ac3_sample(dir: &Path) -> Option<std::path::PathBuf> {
    let path = dir.join("tone.ac3");
    let made = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "sine=d=12"])
        .args(["-c:a", "ac3"])
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !made {
        eprintln!("SKIPPED: ffmpeg cannot write an AC-3 sample");
    }
    made.then_some(path)
}

/// Runs `change` on another thread and fails, instead of hanging, when it does not return.
fn within(secs: u64, what: &str, change: impl FnOnce() + Send + 'static) {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        change();
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(secs))
        .unwrap_or_else(|_| panic!("{what} did not return: the player is stuck"));
}

fn decoded(player: &Player) -> bool {
    player
        .mpv_property("audio-params/format")
        .is_ok_and(|f| !f.starts_with("spdif-") && !f.is_empty())
}

fn moves(player: &Arc<Player>, what: &str) {
    let before = player.state().position;
    wait_for(8, what, || player.state().position > before + 0.5);
}

#[test]
fn a_refused_bitstream_plays_decoded_and_a_retry_never_hangs() {
    run_mpv(120, |dll| {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = ac3_sample(dir.path()) else {
            return;
        };
        let base = Settings {
            audio_passthrough: true,
            ..Settings::default()
        };
        let f = start(&dll, |c| c.settings = base.clone());
        f.player.open(&file).unwrap();
        // The null output "takes" the bitstream; the watch sees it is no receiver and decodes.
        wait_for(15, "decoded audio after the fallback", || {
            decoded(&f.player)
        });
        assert!(!f.player.state().audio_passthrough);
        moves(&f.player, "position moves after the fallback");

        // Another output device: one new attempt, and the player answers.
        let player = f.player.clone();
        let mut s = base.clone();
        within(10, "changing the output device", move || {
            s.audio_device = Some("null".into());
            player.update_settings(s).unwrap();
        });
        wait_for(15, "decoded audio again after the device retry", || {
            decoded(&f.player)
        });
        moves(&f.player, "position moves after the device retry");

        // The option off and on again is another attempt.
        for on in [false, true] {
            let player = f.player.clone();
            let mut s = Settings {
                audio_device: Some("null".into()),
                ..base.clone()
            };
            within(10, "switching the option", move || {
                s.audio_passthrough = on;
                player.update_settings(s).unwrap();
            });
        }
        wait_for(15, "decoded audio again after the option retry", || {
            decoded(&f.player)
        });
        moves(&f.player, "position moves after the option retry");
        f.player.shutdown();
    });
}
