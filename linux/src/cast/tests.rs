use super::*;
use crate::i18n::Key;

fn iface(name: &str, up: bool, address: &str) -> Interface {
    Interface {
        name: name.into(),
        up,
        loopback: false,
        point_to_point: false,
        address: address.parse().unwrap(),
        prefix: 24,
    }
}

fn ip(s: &str) -> Ipv4Addr {
    s.parse().unwrap()
}

#[test]
fn interfaces_keep_real_lan_ones_only() {
    let mut lo = iface("lo", true, "127.0.0.1");
    lo.loopback = true;
    let mut vpn = iface("ppp0", true, "10.8.0.2");
    vpn.point_to_point = true;
    let all = [
        iface("enp3s0", true, "192.168.1.20"),
        iface("wlp2s0", true, "10.0.0.7"),
        iface("enp4s0", false, "192.168.5.5"),
        lo,
        vpn,
        iface("docker0", true, "172.17.0.1"),
        iface("br-1a2b3c", true, "172.18.0.1"),
        iface("virbr0", true, "192.168.122.1"),
        iface("veth12", true, "172.19.0.1"),
        iface("tailscale0", true, "100.64.0.1"),
        iface("wg0", true, "10.9.0.1"),
        iface("tun0", true, "10.10.0.1"),
        iface("enp3s0", true, "192.168.1.20"),
    ];
    assert_eq!(
        usable_addresses(&all),
        vec![ip("192.168.1.20"), ip("10.0.0.7")]
    );
}

#[test]
fn only_private_ranges_are_searched() {
    let all = [
        iface("eth0", true, "8.8.8.8"),
        iface("eth1", true, "169.254.3.4"),
        iface("eth2", true, "172.16.5.1"),
        iface("eth3", true, "172.32.0.1"),
        iface("eth4", true, "192.168.0.9"),
        iface("eth5", true, "10.255.0.1"),
    ];
    assert_eq!(
        usable_addresses(&all),
        vec![ip("172.16.5.1"), ip("192.168.0.9"), ip("10.255.0.1")]
    );
}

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
fn this_computer_lists_its_interfaces_without_failing() {
    let all = local_interfaces();
    println!("{all:#?}");
    println!("usable: {:?}", usable_addresses(&all));
    assert!(
        all.iter().any(|i| i.loopback),
        "the loopback interface is there"
    );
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
fn no_encoder_without_ffmpeg_says_so() {
    assert_eq!(failure_of(&CastError::NoEncoder, true), Failure::NoFfmpeg);
    assert_eq!(failure_of(&CastError::NoEncoder, false), Failure::NoEncoder);
}

#[test]
fn phases_and_notices_have_their_texts() {
    assert_eq!(phase_key(Phase::Connecting), Key::CastStateConnecting);
    assert_eq!(phase_key(Phase::Waiting), Key::CastStateWaiting);
    assert_eq!(phase_key(Phase::Playing), Key::CastStatePlaying);
    assert_eq!(phase_key(Phase::Paused), Key::CastStatePaused);
    assert_eq!(phase_key(Phase::Error), Key::CastStateError);
    assert_eq!(notice_key(Notice::AcceptHint), Key::CastHintAccept);
    assert_eq!(notice_key(Notice::NoConnection), Key::CastHintNoConnection);
    assert_eq!(
        notice_key(Notice::SubtitleUnavailable),
        Key::CastSubtitleUnavailable
    );
    assert_eq!(notice_key(Notice::ColorsDiffer), Key::CastColorsDiffer);
}

#[test]
fn subnets_are_the_private_addresses_of_usable_interfaces() {
    let mut office = iface("enp3s0", true, "192.168.1.5");
    office.prefix = 24;
    let mut wifi = iface("wlp2s0", true, "10.0.0.7");
    wifi.prefix = 16;
    let mut docker = iface("docker0", true, "172.17.0.1");
    docker.prefix = 16;
    let down = iface("enp4s0", false, "192.168.9.9");
    let mut public = iface("eth1", true, "8.8.4.4");
    public.prefix = 24;
    let again = office.clone();
    assert_eq!(
        usable_subnets(&[office, wifi, docker, down, public, again]),
        [(ip("192.168.1.5"), 24), (ip("10.0.0.7"), 16)]
    );
}
