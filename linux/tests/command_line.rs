//! The program asked for a command from a terminal that has no desktop session: it must answer
//! without GTK, a display or the session bus.

use std::process::{Command, Output};

fn lanterna(args: &[&str]) -> Output {
    let here = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_lanterna"))
        .args(args)
        .current_dir(here.path())
        .env("HOME", here.path())
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("XDG_RUNTIME_DIR")
        .output()
        .unwrap()
}

#[test]
fn the_version_needs_no_display() {
    let out = lanterna(&["--version"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("lanterna {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn a_command_written_wrongly_is_told_without_a_display() {
    let out = lanterna(&["convert"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert_eq!(out.stdout, b"");
}
