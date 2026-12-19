use super::*;

const LG: &[u8] = b"HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nDATE: Thu, 17 Dec 2026 14:00:00 GMT\r\nEXT:\r\nLOCATION: http://192.168.50.9:1819/\r\nSERVER: Linux/4.4 UPnP/1.0 webOS/4.0\r\nST: urn:schemas-upnp-org:device:MediaRenderer:1\r\nUSN: uuid:00000000-0000-4000-8000-000000000001::urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";

#[test]
fn parses_a_response() {
    let from: IpAddr = "192.168.50.9".parse().unwrap();
    let d = parse_response(LG, from).unwrap();
    assert_eq!(d.location, "http://192.168.50.9:1819/");
    assert_eq!(d.server, "Linux/4.4 UPnP/1.0 webOS/4.0");
    assert!(d.usn.starts_with("uuid:00000000"));
    assert_eq!(d.from, from);
    assert_eq!(
        usn_device(&d.usn),
        "uuid:00000000-0000-4000-8000-000000000001"
    );
}

#[test]
fn header_names_are_case_insensitive_and_junk_is_rejected() {
    let from: IpAddr = "10.0.0.2".parse().unwrap();
    let d = parse_response(
        b"HTTP/1.1 200 OK\r\nlocation: http://10.0.0.2:80/d.xml\r\nServer: x\r\nst: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n",
        from,
    )
    .unwrap();
    assert_eq!(
        (d.location.as_str(), d.server.as_str(), d.usn.as_str()),
        ("http://10.0.0.2:80/d.xml", "x", "")
    );
    // A root device answering a MediaRenderer search (a Philips Hue bridge does) is not a renderer.
    let hue = b"HTTP/1.1 200 OK\r\nLOCATION: http://10.0.0.3:80/description.xml\r\nST: upnp:rootdevice\r\nUSN: uuid:2f402f80::upnp:rootdevice\r\n\r\n";
    assert!(parse_response(hue, from).is_none());
    assert!(parse_response(b"NOTIFY * HTTP/1.1\r\nLOCATION: http://x/\r\n\r\n", from).is_none());
    assert!(parse_response(b"HTTP/1.1 200 OK\r\nSERVER: x\r\n\r\n", from).is_none());
    assert!(
        parse_response(
            b"HTTP/1.1 404 Not Found\r\nLOCATION: http://x/\r\n\r\n",
            from
        )
        .is_none()
    );
    assert!(parse_response(b"\xff\xfe", from).is_none());
}

#[test]
fn request_format() {
    let r = msearch_request(MEDIA_RENDERER, 2);
    assert!(r.starts_with("M-SEARCH * HTTP/1.1\r\n"));
    assert!(
        r.contains("MAN: \"ssdp:discover\"\r\n")
            && r.contains("MX: 2\r\n")
            && r.contains(&format!("ST: {MEDIA_RENDERER}\r\n"))
    );
    assert!(r.ends_with("\r\n\r\n"));
}

#[test]
fn an_answer_pointing_at_another_host_is_dropped() {
    let answer = |location: &str| {
        format!(
            "HTTP/1.1 200 OK\r\nLOCATION: {location}\r\nST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n"
        )
    };
    let from: IpAddr = "192.168.50.9".parse().unwrap();
    assert!(parse_response(answer("http://192.168.50.9:1819/d.xml").as_bytes(), from).is_some());
    for hostile in [
        "http://127.0.0.1:8080/",
        "http://192.168.50.10:1819/",
        "http://tv.local:1819/",
        "/d.xml",
    ] {
        assert!(
            parse_response(answer(hostile).as_bytes(), from).is_none(),
            "{hostile}"
        );
    }
}
