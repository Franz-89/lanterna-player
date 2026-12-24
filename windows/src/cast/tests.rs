use super::*;

use super::adapters::AdapterInfo;
use super::adapters::is_virtual;
use super::adapters::local_adapters;
use super::adapters::usable_addresses;
use super::firewall::FirewallStatus;
use super::firewall_step::AllowOutcome;
use super::firewall_step::FirewallStep;
use super::firewall_step::allow_outcome;
use super::firewall_step::allowed_after_prompt;
use super::firewall_step::firewall_step;
use crate::strings::Key;
use lanterna_core::cast::machine::{Notice, Phase};
use lanterna_core::cast::session::Message;
use lanterna_core::controls::notice::Severity;
use std::net::Ipv4Addr;
fn adapter(
    name: &str,
    description: &str,
    if_type: u32,
    up: bool,
    addresses: &[&str],
) -> AdapterInfo {
    AdapterInfo {
        name: name.into(),
        description: description.into(),
        if_type,
        up,
        addresses: addresses.iter().map(|a| (a.parse().unwrap(), 24)).collect(),
    }
}

fn ip(s: &str) -> Ipv4Addr {
    s.parse().unwrap()
}

#[test]
fn adapters_keep_real_lan_interfaces_only() {
    let adapters = vec![
        adapter(
            "Ethernet",
            "Realtek PCIe GbE Family Controller",
            6,
            true,
            &["192.168.50.218"],
        ),
        adapter(
            "Wi-Fi",
            "Intel(R) Wi-Fi 6 AX200 160MHz",
            71,
            true,
            &["10.0.0.7", "169.254.3.4"],
        ),
        adapter(
            "vEthernet (WSL)",
            "Hyper-V Virtual Ethernet Adapter",
            6,
            true,
            &["172.24.80.1"],
        ),
        adapter(
            "Ethernet 3",
            "VirtualBox Host-Only Ethernet Adapter",
            6,
            true,
            &["192.168.56.1"],
        ),
        adapter(
            "VMware Network Adapter VMnet1",
            "VMware Virtual Ethernet Adapter for VMnet1",
            6,
            true,
            &["192.168.80.1"],
        ),
        adapter("NordLynx", "NordLynx Tunnel", 131, true, &["10.5.0.2"]),
        adapter(
            "Tailscale",
            "Tailscale Tunnel",
            53,
            true,
            &["100.101.102.103"],
        ),
        adapter("Ethernet 2", "Disconnected NIC", 6, false, &["192.168.1.5"]),
        adapter(
            "Loopback",
            "Software Loopback Interface 1",
            24,
            true,
            &["127.0.0.1"],
        ),
    ];
    assert_eq!(
        usable_addresses(&adapters),
        vec![ip("192.168.50.218"), ip("10.0.0.7")]
    );
}

#[test]
fn an_external_hyper_v_switch_keeps_the_lan_address() {
    let adapters = vec![
        adapter(
            "vEthernet (External)",
            "Hyper-V Virtual Ethernet Adapter #2",
            6,
            true,
            &["192.168.1.20"],
        ),
        adapter(
            "vEthernet (Default Switch)",
            "Hyper-V Virtual Ethernet Adapter",
            6,
            true,
            &["172.20.0.1"],
        ),
    ];
    assert_eq!(usable_addresses(&adapters), vec![ip("192.168.1.20")]);
}

#[test]
fn only_private_ranges_are_searched() {
    let adapters = vec![adapter(
        "Ethernet",
        "NIC",
        6,
        true,
        &[
            "8.8.8.8",
            "172.16.0.9",
            "172.31.255.1",
            "172.32.0.1",
            "100.64.0.1",
            "10.1.1.1",
            "192.168.0.2",
            "10.1.1.1",
        ],
    )];
    assert_eq!(
        usable_addresses(&adapters),
        vec![
            ip("172.16.0.9"),
            ip("172.31.255.1"),
            ip("10.1.1.1"),
            ip("192.168.0.2")
        ]
    );
    assert!(usable_addresses(&[]).is_empty());
}

#[test]
fn wsl_and_virtual_names_are_recognised_in_either_field() {
    assert!(is_virtual(&adapter(
        "vEthernet (Default Switch)",
        "x",
        6,
        true,
        &[]
    )));
    assert!(is_virtual(&adapter(
        "Ethernet 5",
        "Microsoft Wi-Fi Direct Virtual Adapter",
        71,
        true,
        &[]
    )));
    assert!(is_virtual(&adapter("WSL", "x", 6, true, &[])));
    assert!(!is_virtual(&adapter(
        "Ethernet",
        "Intel(R) Ethernet Connection (7) I219-V",
        6,
        true,
        &[]
    )));
}

#[test]
fn this_pc_lists_its_adapters_without_failing() {
    let adapters = local_adapters();
    println!("{adapters:#?}");
    println!("usable: {:?}", usable_addresses(&adapters));
}

#[test]
fn firewall_status_decides_the_step() {
    assert_eq!(
        firewall_step(&FirewallStatus::Allowed),
        FirewallStep::Proceed
    );
    assert_eq!(
        firewall_step(&FirewallStatus::Unknown("x".into())),
        FirewallStep::Proceed
    );
    assert_eq!(
        firewall_step(&FirewallStatus::NotAllowed),
        FirewallStep::AskThenAllow
    );
    assert_eq!(
        firewall_step(&FirewallStatus::PublicNetwork),
        FirewallStep::WarnPublic
    );
}

#[test]
fn the_windows_prompt_outcome_decides_whether_to_go_on() {
    assert_eq!(allow_outcome::<()>(&Ok(true)), AllowOutcome::Proceed);
    assert_eq!(allow_outcome::<()>(&Ok(false)), AllowOutcome::Declined);
    assert_eq!(allow_outcome(&Err("netsh failed")), AllowOutcome::Failed);
}

#[test]
fn a_rule_that_does_not_let_the_tv_in_after_the_prompt_is_a_failure() {
    assert_eq!(
        allowed_after_prompt(&FirewallStatus::Allowed),
        AllowOutcome::Proceed
    );
    assert_eq!(
        allowed_after_prompt(&FirewallStatus::Unknown("x".into())),
        AllowOutcome::Proceed
    );
    assert_eq!(
        allowed_after_prompt(&FirewallStatus::NotAllowed),
        AllowOutcome::Failed
    );
    assert_eq!(
        allowed_after_prompt(&FirewallStatus::PublicNetwork),
        AllowOutcome::Failed
    );
}

#[test]
fn phases_and_notices_have_their_texts() {
    assert_eq!(phase_key(Phase::Connecting), Key::CastStateConnecting);
    assert_eq!(phase_key(Phase::Waiting), Key::CastStateWaiting);
    assert_eq!(phase_key(Phase::Playing), Key::CastStatePlaying);
    assert_eq!(phase_key(Phase::Paused), Key::CastStatePaused);
    assert_eq!(phase_key(Phase::Error), Key::CastStateError);
    let says = |message, severity, key| {
        let osd = message_osd(message);
        assert_eq!(
            (osd.severity(), osd.text().as_str()),
            (severity, crate::strings::text(key)),
            "{message:?}"
        );
    };
    use Severity::{Error, Info, Warning};
    let notice = Message::Notice;
    says(notice(Notice::AcceptHint), Info, Key::CastHintAccept);
    says(
        notice(Notice::NoConnection),
        Warning,
        Key::CastHintNoConnection,
    );
    says(
        notice(Notice::SubtitleUnavailable),
        Warning,
        Key::CastSubtitleUnavailable,
    );
    says(notice(Notice::ColorsDiffer), Warning, Key::CastColorsDiffer);
    let failed = Message::Failed;
    says(
        failed(Failure::FirewallDeclined),
        Error,
        Key::CastFirewallDeclined,
    );
    says(
        failed(Failure::FirewallError),
        Error,
        Key::CastFirewallFailed,
    );
    says(failed(Failure::NoFfmpeg), Error, Key::CastNoEncoder);
}
