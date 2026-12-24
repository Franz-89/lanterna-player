use super::*;
use crate::i18n::Key;
use lanterna_core::cast::machine::{Notice, Phase};
use lanterna_core::cast::session::{Failure, Message};

#[test]
fn virtual_names_are_recognised_whatever_the_case() {
    for name in [
        "docker0",
        "br-ab12",
        "virbr1",
        "vethabc",
        "vnet3",
        "tun0",
        "tap1",
        "wg0",
        "tailscale0",
        "zt5u4abc",
        "vmnet8",
        "vboxnet0",
        "lxcbr0",
        "lxdbr0",
        "podman1",
        "cni0",
        "flannel.1",
        "DOCKER0",
    ] {
        assert!(is_virtual(name), "{name}");
    }
    for name in [
        "eth0", "enp3s0", "wlan0", "wlp2s0", "br0", "bond0", "eno1", "enx0123",
    ] {
        assert!(!is_virtual(name), "{name}");
    }
}

#[test]
fn this_computer_lists_its_networks_without_failing() {
    for (address, prefix) in local_networks() {
        assert!(address.is_private());
        assert!((1..=32).contains(&prefix), "{address}/{prefix}");
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lanterna-ffmpeg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make(dir: &Path, name: &str, mode: u32) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, b"#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn ffmpeg_beside_the_program_wins_over_the_path() {
    let root = scratch("order");
    let (beside, bin, other) = (root.join("app"), root.join("bin"), root.join("other"));
    for d in [&beside, &bin, &other] {
        std::fs::create_dir_all(d).unwrap();
    }
    let near = make(&beside, "ffmpeg", 0o755);
    let on_path = make(&bin, "ffmpeg", 0o755);
    let path_var = std::env::join_paths([&other, &bin]).unwrap();
    assert_eq!(pick_ffmpeg(Some(&beside), Some(&path_var)), Some(near));
    assert_eq!(pick_ffmpeg(Some(&other), Some(&path_var)), Some(on_path));
    assert_eq!(pick_ffmpeg(None, Some(&path_var)), Some(bin.join("ffmpeg")));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_missing_or_not_runnable_ffmpeg_is_none() {
    let root = scratch("none");
    make(&root, "ffmpeg", 0o644);
    let path_var = std::env::join_paths([&root]).unwrap();
    assert_eq!(
        pick_ffmpeg(Some(&root), Some(&path_var)),
        None,
        "not executable"
    );
    assert_eq!(pick_ffmpeg(Some(&root.join("nowhere")), None), None);
    assert_eq!(pick_ffmpeg(None, None), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn phases_and_notices_have_their_texts() {
    assert_eq!(phase_key(Phase::Connecting), Key::CastStateConnecting);
    assert_eq!(phase_key(Phase::Waiting), Key::CastStateWaiting);
    assert_eq!(phase_key(Phase::Playing), Key::CastStatePlaying);
    assert_eq!(phase_key(Phase::Paused), Key::CastStatePaused);
    assert_eq!(phase_key(Phase::Error), Key::CastStateError);
    let of = |notice| message_text(Message::Notice(notice)).0;
    assert_eq!(of(Notice::AcceptHint), Key::CastHintAccept);
    assert_eq!(of(Notice::NoConnection), Key::CastHintNoConnection);
    assert_eq!(
        of(Notice::SubtitleUnavailable),
        Key::CastSubtitleUnavailable
    );
    assert_eq!(of(Notice::ColorsDiffer), Key::CastColorsDiffer);
    let failed = |failure| message_text(Message::Failed(failure)).0;
    assert_eq!(failed(Failure::NoFfmpeg), Key::CastNoFfmpeg);
    assert_eq!(failed(Failure::NoEncoder), Key::CastNoEncoder);
    assert_eq!(failed(Failure::Other), Key::CastFailed);
}
