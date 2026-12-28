//! A stand-in for `whisper-server` and `llama-server` in the tests of the command line, told what
//! to do by the environment:
//!
//! - `FAKE_DIR`: where it writes each start (`started`), its pid (`pids`) and each recognition
//!   it is asked for (`asked`);
//! - `FAKE_LINES`: the sentences it hears, separated by `|`; none when empty;
//! - `FAKE_LANGUAGE`: the language it hears them in;
//! - `FAKE_HANG`: it never answers a recognition.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};

fn note(file: &str, line: &str) {
    if let Some(dir) = std::env::var_os("FAKE_DIR") {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(PathBuf::from(dir).join(file));
        if let Ok(mut file) = file {
            let _ = writeln!(file, "{line}");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port: u16 = args
        .iter()
        .position(|a| a == "--port")
        .and_then(|i| args.get(i + 1)?.parse().ok())
        .expect("--port");
    note("pids", &std::process::id().to_string());
    note("started", &args.join(" "));
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("the port is free");
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || serve(stream));
    }
}

fn serve(mut stream: TcpStream) {
    let mut request = Vec::new();
    let mut block = [0; 4096];
    let body = loop {
        let Ok(read @ 1..) = stream.read(&mut block) else {
            return;
        };
        request.extend_from_slice(&block[..read]);
        let text = String::from_utf8_lossy(&request);
        let Some((head, _)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let length: usize = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse().ok())
            .unwrap_or(0);
        let start = head.len() + 4;
        if request.len() >= start + length {
            break request[start..].to_vec();
        }
    };
    let line = String::from_utf8_lossy(&request);
    let answer = if line.starts_with("POST /inference") {
        note("asked", "recognition");
        if std::env::var_os("FAKE_HANG").is_some() {
            std::thread::sleep(Duration::from_secs(600));
        }
        heard(&body)
    } else if line.starts_with("POST ") {
        translated(&body)
    } else {
        json!({ "status": "ok" })
    };
    let answer = answer.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{answer}",
        answer.len()
    );
}

/// The answer to a recognition: the sentences in the language asked for, each short and close
/// to the one before, as pieces that a transcript would join.
fn heard(body: &[u8]) -> Value {
    let body = String::from_utf8_lossy(body);
    let asked = body
        .split_once("name=\"language\"")
        .and_then(|(_, rest)| rest.split_once("\r\n\r\n"))
        .and_then(|(_, rest)| rest.lines().next())
        .filter(|language| *language != "auto");
    let language = asked.map_or_else(
        || std::env::var("FAKE_LANGUAGE").unwrap_or_else(|_| "english".into()),
        str::to_owned,
    );
    let lines = std::env::var("FAKE_LINES").unwrap_or_default();
    let segments: Vec<Value> = lines
        .split('|')
        .filter(|line| !line.is_empty())
        .enumerate()
        .map(|(i, text)| {
            let start = i as f64 * 1.3;
            json!({ "start": start, "end": start + 1.2, "text": text })
        })
        .collect();
    json!({
        "language": language,
        "detected_language_probability": 0.99,
        "segments": segments,
    })
}

/// The answer to a translation: each numbered line of the question with `IT: ` before it.
fn translated(body: &[u8]) -> Value {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let prompt = body["messages"][0]["content"].as_str().unwrap_or_default();
    let lines = prompt
        .rsplit_once("Lines to translate:\n")
        .map_or(prompt, |(_, lines)| lines);
    let answer: Vec<String> = lines
        .lines()
        .filter_map(|line| line.split_once(". "))
        .map(|(number, text)| format!("{number}. IT: {text}"))
        .collect();
    json!({
        "choices": [{ "message": { "content": answer.join("\n") }, "finish_reason": "stop" }]
    })
}
