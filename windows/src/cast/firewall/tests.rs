use super::*;

fn rule(profiles: i32, protocol: i32) -> RuleInfo {
    RuleInfo {
        app_path: r"C:\Apps\Lanterna.exe".into(),
        inbound: true,
        allow: true,
        enabled: true,
        profiles,
        protocol,
    }
}
const EXE: &str = r"c:\apps\lanterna.EXE";

#[test]
fn any_protocol_private_rule_allows() {
    assert!(rules_allow(
        &[rule(PROFILE_PRIVATE | PROFILE_DOMAIN, PROTO_ANY)],
        EXE,
        PROFILE_PRIVATE
    ));
}

#[test]
fn tcp_and_udp_rules_together_allow_but_one_alone_does_not() {
    let tcp = rule(PROFILE_PRIVATE, PROTO_TCP);
    let udp = rule(PROFILE_PRIVATE, PROTO_UDP);
    assert!(!rules_allow(
        std::slice::from_ref(&tcp),
        EXE,
        PROFILE_PRIVATE
    ));
    assert!(rules_allow(&[tcp, udp], EXE, PROFILE_PRIVATE));
}

#[test]
fn private_rule_does_not_cover_public() {
    assert!(!rules_allow(
        &[rule(PROFILE_PRIVATE | PROFILE_DOMAIN, PROTO_ANY)],
        EXE,
        PROFILE_PUBLIC
    ));
}

#[test]
fn disabled_outbound_other_app_and_block_rules() {
    let mut r = rule(0x7FFF_FFFF, PROTO_ANY);
    r.enabled = false;
    assert!(!rules_allow(&[r], EXE, PROFILE_PRIVATE));
    let mut r = rule(0x7FFF_FFFF, PROTO_ANY);
    r.inbound = false;
    assert!(!rules_allow(&[r], EXE, PROFILE_PRIVATE));
    let mut r = rule(0x7FFF_FFFF, PROTO_ANY);
    r.app_path = r"C:\Other.exe".into();
    assert!(!rules_allow(&[r], EXE, PROFILE_PRIVATE));
    let mut block = rule(PROFILE_PRIVATE, PROTO_ANY);
    block.allow = false;
    assert!(!rules_allow(
        &[rule(0x7FFF_FFFF, PROTO_ANY), block],
        EXE,
        PROFILE_PRIVATE
    ));
}

#[test]
fn command_line_quotes_the_path() {
    let args =
        add_rule_arguments(r"C:\Users\A B\AppData\Local\Programs\Lanterna\lanterna.exe").unwrap();
    assert!(args.starts_with("/d /s /c \"") && args.ends_with("remoteip=localsubnet\""));
    assert!(
        args.contains(r#"program="C:\Users\A B\AppData\Local\Programs\Lanterna\lanterna.exe""#)
    );
    // Older rules (ours and cancelled-prompt block rules) go by program, never by the shared name.
    assert!(args.contains(
        r#"delete rule name=all dir=in program="C:\Users\A B\AppData\Local\Programs\Lanterna\lanterna.exe""#
    ));
    assert!(!args.contains(&format!("delete rule name=\"{RULE_NAME}\"")));
    assert!(args.contains("remoteip=localsubnet"));
    assert!(args.contains("profile=private,domain"));
    assert_eq!(args.matches("netsh").count(), 2);
}

#[test]
fn unsafe_paths_are_rejected() {
    assert!(add_rule_arguments(r#"C:\a"b\x.exe"#).is_err());
    assert!(add_rule_arguments(r"C:\%TEMP%\x.exe").is_err());
    assert!(add_rule_arguments("").is_err());
}

#[test]
fn rule_name_matches_the_one_setup_removes() {
    // Setup's uninstall deletes the rule by this exact name.
    assert_eq!(RULE_NAME, "Lanterna (trasmissione alla TV)");
}

#[test]
fn status_of_the_current_exe_does_not_panic() {
    let exe = std::env::current_exe().unwrap();
    let ip = std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.0.2.1:9").map(|_| s))
        .and_then(|s| s.local_addr())
        .ok()
        .map(|a| a.ip());
    println!("local ip {ip:?}: {:?}", status(&exe, ip));
    println!("no ip: {:?}", status(&exe, None));
    println!(
        "category: {:?}",
        ip.and_then(|i| unsafe {
            let c = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let r = network_category(i);
            if c {
                CoUninitialize();
            }
            r
        })
    );
}
