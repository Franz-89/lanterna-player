//! What the program answers before any command does work: help, version, wrong usage.

use std::process::{Command, Output};

fn lanterna(args: &[&str]) -> Output {
    let here = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_lanterna-cli"))
        .args(args)
        .current_dir(here.path())
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[track_caller]
fn wrong_usage(args: &[&str]) -> String {
    let out = lanterna(args);
    assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    assert_eq!(text(&out.stdout), "", "{args:?}");
    text(&out.stderr).to_owned()
}

#[test]
fn version() {
    for option in ["--version", "-V"] {
        let out = lanterna(&[option]);
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(
            text(&out.stdout),
            format!("lanterna {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn help_names_the_commands() {
    for args in [&["--help"][..], &["-h"], &["help"]] {
        let out = lanterna(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        let shown = text(&out.stdout);
        for word in [
            "lanterna [file...]",
            "convert",
            "info",
            "subtitles",
            "transcribe",
        ] {
            assert!(shown.contains(word), "{args:?} {word}: {shown}");
        }
    }
}

#[test]
fn each_command_shows_its_options() {
    let commands: [(&str, &[&str]); 4] = [
        ("convert", &["--to", "--quality", "--size", "--out"]),
        ("info", &[]),
        (
            "subtitles",
            &["--language", "--translate", "--track", "--out"],
        ),
        (
            "transcribe",
            &["--language", "--translate", "--track", "--format", "--out"],
        ),
    ];
    for (command, options) in commands {
        let out = lanterna(&[command, "--help"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let shown = text(&out.stdout);
        for option in options.iter().chain(&["--json", "--quiet", "--yes"]) {
            assert!(shown.contains(option), "{command} {option}: {shown}");
        }
        assert!(!shown.contains("--profile-dir"), "{command}: {shown}");
    }
}

#[test]
fn convert_needs_a_format() {
    assert!(wrong_usage(&["convert", "a.png"]).contains("--to"));
    wrong_usage(&["convert", "--to", "jpg"]);
}

#[test]
fn an_unknown_format_lists_the_formats() {
    let said = wrong_usage(&["convert", "a.png", "--to", "xyz"]);
    for format in ["mp3", "jpg", "avif", "webm"] {
        assert!(said.contains(format), "{said}");
    }
}

#[test]
fn wrong_values() {
    wrong_usage(&["convert", "a.png", "--to", "jpg", "--quality", "best"]);
    wrong_usage(&["convert", "a.png", "--to", "jpg", "--size", "big"]);
    let said = wrong_usage(&["convert", "a.png", "--to", "jpg", "--size", "1000"]);
    assert!(said.contains("800") && said.contains("1024"), "{said}");
    wrong_usage(&["subtitles", "a.mkv", "--language", "xx"]);
    wrong_usage(&["subtitles", "a.mkv", "--translate", "nl"]);
    wrong_usage(&["subtitles", "a.mkv", "--track", "0"]);
    wrong_usage(&["transcribe", "a.mkv", "--format", "vtt"]);
    wrong_usage(&["info"]);
}

#[test]
fn with_json_a_usage_error_is_still_text() {
    wrong_usage(&["convert", "a.png", "--to", "xyz", "--json"]);
}

#[test]
fn a_command_that_is_not_ready() {
    for args in [
        &["subtitles", "a.mkv", "--translate", "pt", "--track", "2"],
        &[
            "transcribe",
            "a.mkv",
            "--language",
            "eng",
            "--format",
            "srt",
        ],
    ] {
        let out = lanterna(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert_eq!(text(&out.stdout), "");
        assert_eq!(
            text(&out.stderr),
            "lanterna: this command is not ready yet\n"
        );
    }
    let out = lanterna(&["subtitles", "a.mkv", "--json"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        text(&out.stdout).contains(r#""reason":"not_ready""#),
        "{out:?}"
    );
}

#[test]
fn a_word_that_is_nothing_names_the_commands() {
    for word in ["covnert", "--nothing"] {
        let said = wrong_usage(&[word]);
        for command in ["convert", "info", "subtitles", "transcribe"] {
            assert!(said.contains(command), "{said}");
        }
    }
}

#[test]
fn a_file_that_is_not_there() {
    let out = lanterna(&["missing film.mkv"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(text(&out.stderr).contains("missing film.mkv"));
}
