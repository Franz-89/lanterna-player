//! Loopback HTTP helpers for casting and address playback tests.

use std::io::{BufRead, BufReader, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};

use lanterna_core::engine::mpv::{Mpv, MpvLib};
use lanterna_core::{CastServer, ServerConfig};

/// Reports whether the test libmpv can open HTTP streams.
pub fn mpv_has_http(dll: &Path) -> bool {
    let mpv = Mpv::new(MpvLib::load(dll).unwrap(), &[]).unwrap();
    let protocols = mpv.get_property_node("protocol-list").unwrap();
    let supported = protocols
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry.as_str() == Some("http"));
    if !supported {
        eprintln!("SKIPPED: this libmpv has no HTTP support");
    }
    supported
}

/// Starts a file server accessible only from the test machine.
pub fn loopback_file_server() -> CastServer {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    CastServer::start(ServerConfig {
        bind_ip: loopback,
        allowed_peers: vec![loopback],
    })
    .unwrap()
}

/// Splits `http://host:port/path` into `host:port` and `/path`.
pub fn host_port(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (hp, path) = rest.split_once('/').unwrap();
    (hp.to_string(), format!("/{path}"))
}

/// Serves the files of `folder` on 127.0.0.1 until the test process ends, and returns the base
/// address. Without `ranges` it answers as a server that knows no byte ranges: always the whole file.
pub fn serve_folder(folder: &Path, ranges: bool) -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let folder = folder.to_path_buf();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let folder = folder.clone();
            // An error is the player closing the connection.
            std::thread::spawn(move || answer(stream, &folder, ranges));
        }
    });
    base
}

fn answer(mut stream: TcpStream, folder: &PathBuf, ranges: bool) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().unwrap_or_else(|| Ok(String::new()))?;
    let mut range = None;
    for line in lines {
        let line = line?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(r) = line.strip_prefix("range: bytes=") {
            range = r.split_once('-').map(|(a, b)| (a.to_owned(), b.to_owned()));
        }
    }
    let name = request.split(' ').nth(1).unwrap_or_default();
    let Ok(body) = std::fs::read(folder.join(name.trim_start_matches('/'))) else {
        return stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    let total = body.len();
    let (status, extra, part) = match range.filter(|_| ranges) {
        Some((from, to)) => {
            let from = from.parse().unwrap_or(0).min(total);
            let end = to
                .parse()
                .map_or(total, |to: usize| to + 1)
                .clamp(from, total);
            (
                "206 Partial Content",
                format!(
                    "Accept-Ranges: bytes\r\nContent-Range: bytes {from}-{}/{total}\r\n",
                    end.saturating_sub(1)
                ),
                &body[from..end],
            )
        }
        None => ("200 OK", String::new(), &body[..]),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        part.len()
    )?;
    stream.write_all(part)
}
