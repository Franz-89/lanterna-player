use std::path::PathBuf;

use super::{open_command, run_command};

#[test]
fn files_are_opened_in_the_bundle_with_whole_paths() {
    let files = [
        PathBuf::from("-film.mkv"),
        PathBuf::from("/videos/a b.mkv"),
        PathBuf::from("https://example.com/a.m3u8"),
    ];
    let command = open_command("/Apps/My Lanterna.app", &files).unwrap();
    assert_eq!(command.get_program(), "/usr/bin/open");
    let film = std::env::current_dir().unwrap().join("-film.mkv");
    let args: Vec<_> = command.get_args().collect();
    assert_eq!(
        args,
        [
            "-a".as_ref(),
            "/Apps/My Lanterna.app".as_ref(),
            film.as_os_str(),
            "/videos/a b.mkv".as_ref(),
            "https://example.com/a.m3u8".as_ref(),
        ]
    );
}

#[test]
fn the_exit_code_of_the_command_comes_back() {
    let run = |arg: &str| {
        run_command(
            vec![arg.into()],
            "libmpv.2.dylib".into(),
            None,
            "/no.app".into(),
        )
    };
    assert_eq!(run("--version"), 0);
    assert_eq!(run("nothing"), 2);
}
