use super::*;
use crate::cast::dlna::ServiceInfo;

fn ip(s: &str) -> Ipv4Addr {
    s.parse().unwrap()
}

fn device(key: &str, name: &str) -> CastDevice {
    let info = RendererInfo {
        location: format!("http://192.168.1.9/{key}"),
        server: String::new(),
        friendly_name: name.into(),
        manufacturer: String::new(),
        model_name: "OLED55C31LA".into(),
        model_number: String::new(),
        model_description: String::new(),
        udn: key.into(),
        url_base: None,
        av_transport: ServiceInfo {
            service_type: String::new(),
            control_url: String::new(),
        },
        rendering_control: None,
        connection_manager: None,
    };
    describe_device(info, "192.168.1.9".parse().unwrap())
}

#[test]
fn device_names_and_models() {
    let d = device("uuid:1", "[LG] webOS TV");
    assert_eq!(
        (d.name.as_str(), d.model.as_str(), d.key.as_str()),
        ("[LG] webOS TV", "OLED55C31LA", "uuid:1")
    );
    let d = device("uuid:2", "OLED55C31LA");
    assert_eq!(d.model, "", "the model is not repeated");
    let d = device("uuid:3", "  ");
    assert_eq!(d.name, "OLED55C31LA");
}

#[test]
fn devices_merge_by_identity_and_expire() {
    let t0 = Instant::now();
    let mut known = Vec::new();
    let mut next = 1;
    merge_devices(
        &mut known,
        vec![device("a", "TV A"), device("b", "TV B")],
        t0,
        &mut next,
    );
    assert_eq!(known.iter().map(|k| k.id).collect::<Vec<_>>(), vec![1, 2]);
    // A is seen again (renamed), B is missed once: both stay, ids are stable.
    merge_devices(
        &mut known,
        vec![device("a", "TV A2")],
        t0 + Duration::from_secs(300),
        &mut next,
    );
    assert_eq!(known.len(), 2);
    assert_eq!((known[0].id, known[0].device.name.as_str()), (1, "TV A2"));
    // B is not seen for longer than the TTL: gone. A new TV gets a new id.
    merge_devices(
        &mut known,
        vec![device("c", "TV C"), device("a", "TV A2")],
        t0 + Duration::from_secs(800),
        &mut next,
    );
    let ids: Vec<_> = known
        .iter()
        .map(|k| (k.id, k.device.key.as_str()))
        .collect();
    assert_eq!(ids, vec![(1, "a"), (3, "c")]);
    merge_devices(
        &mut known,
        Vec::new(),
        t0 + Duration::from_secs(800 + 700),
        &mut next,
    );
    assert!(known.is_empty());
}

fn found(udn: &str, name: &str, location: &str) -> CastDevice {
    let mut d = device(udn, name);
    d.info.udn = udn.into();
    d.info.location = location.into();
    d
}

fn tv(udn: &str, location: &str) -> KnownTv {
    KnownTv {
        location: location.into(),
        udn: udn.into(),
        name: udn.into(),
    }
}

#[test]
fn a_tv_missing_from_the_search_is_listed_when_its_probe_answers() {
    let known = vec![tv("u1", "http://10.0.0.9:1819/")];
    let (devices, list) = merge_found(
        Vec::new(),
        vec![found("u1", "LG", "http://10.0.0.9:1819/")],
        &known,
    );
    assert_eq!(devices.len(), 1);
    assert_eq!(
        list,
        vec![KnownTv {
            location: "http://10.0.0.9:1819/".into(),
            udn: "u1".into(),
            name: "LG".into()
        }]
    );
    let (devices, list) = merge_found(Vec::new(), Vec::new(), &known);
    assert!(
        devices.is_empty(),
        "a TV that does not answer is not listed"
    );
    assert_eq!(list, known, "but it stays remembered");
}

#[test]
fn the_search_wins_updates_location_and_moves_to_the_front() {
    let known = vec![tv("u2", "http://10.0.0.2/"), tv("u1", "http://10.0.0.9/")];
    let (devices, list) = merge_found(
        vec![found("u1", "New", "http://10.0.0.10/")],
        vec![found("u1", "Old", "http://10.0.0.9/")],
        &known,
    );
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "New");
    assert_eq!(
        list.iter()
            .map(|t| (t.udn.as_str(), t.location.as_str()))
            .collect::<Vec<_>>(),
        vec![("u1", "http://10.0.0.10/"), ("u2", "http://10.0.0.2/")]
    );
}

#[test]
fn the_remembered_list_is_capped() {
    let known: Vec<_> = (0..MAX_KNOWN_TVS)
        .map(|i| tv(&format!("k{i}"), "http://x/"))
        .collect();
    let (_, list) = merge_found(vec![found("new", "N", "http://n/")], Vec::new(), &known);
    assert_eq!(list.len(), MAX_KNOWN_TVS);
    assert_eq!(list[0].udn, "new");
    assert_eq!(
        list[MAX_KNOWN_TVS - 1].udn,
        format!("k{}", MAX_KNOWN_TVS - 2)
    );
}

#[test]
fn host_of_a_location() {
    assert_eq!(
        host_ip("http://192.168.50.9:1819/"),
        Some(ip("192.168.50.9"))
    );
    assert_eq!(host_ip("http://tv.local/x"), None);
    assert_eq!(host_ip("http://[fe80::1]:80/x"), None);
}

#[test]
fn private_addresses_are_kept_once_in_discovery_order() {
    let addrs = [
        "192.168.1.5",
        "8.8.8.8",
        "10.0.0.2",
        "192.168.1.5",
        "172.16.3.4",
        "172.32.0.1",
        "169.254.1.1",
        "127.0.0.1",
        "10.0.0.2",
    ];
    let out = unique_private_ipv4(addrs.iter().map(|a| ip(a)));
    assert_eq!(
        out,
        vec![ip("192.168.1.5"), ip("10.0.0.2"), ip("172.16.3.4")]
    );
    assert!(unique_private_ipv4([]).is_empty());
    // The edges of the private ranges (macOS adapters carried these cases).
    let edges = [
        "8.8.8.8",
        "172.16.0.9",
        "172.31.255.1",
        "172.32.0.1",
        "172.15.255.255",
        "100.64.0.1",
        "10.1.1.1",
        "192.168.0.2",
        "10.1.1.1",
    ];
    assert_eq!(
        unique_private_ipv4(edges.iter().map(|a| ip(a))),
        vec![
            ip("172.16.0.9"),
            ip("172.31.255.1"),
            ip("10.1.1.1"),
            ip("192.168.0.2")
        ]
    );
}

#[test]
fn without_adapters_the_search_ends_at_once_unless_probing_is_asked() {
    // Remembered TVs whose location is not an IPv4 literal are never probed (no network is touched).
    let known = vec![
        tv("u1", "http://tv.local/x"),
        tv("u2", "http://[fe80::1]:80/x"),
    ];
    assert_eq!(discover(&[], &known, false), (Vec::new(), known.clone()));
    assert_eq!(discover(&[], &known, true), (Vec::new(), known.clone()));
    assert_eq!(discover(&[], &[], true), (Vec::new(), Vec::new()));
}
