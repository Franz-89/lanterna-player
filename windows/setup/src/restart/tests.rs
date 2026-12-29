use super::*;

#[test]
fn only_the_installed_player_image_is_ours() {
    let player = Path::new(r"C:\Sandbox\Programs\Lanterna\lanterna.exe");
    assert!(is_player_image(
        Path::new(r"c:\sandbox\programs\lanterna\LANTERNA.EXE"),
        player
    ));
    assert!(!is_player_image(
        Path::new(r"C:\Users\me\AppData\Local\Programs\Lanterna\lanterna.exe"),
        player
    ));
    assert!(!is_player_image(
        Path::new(r"C:\Sandbox\Programs\Lanterna\other.exe"),
        player
    ));
    assert!(!is_player_image(
        Path::new(r"C:\Sandbox\Programs\Lanterna\lanterna.exe.bak"),
        player
    ));
    // The install's own command line, which has the player's name, is ours too.
    let command = Path::new(r"c:\sandbox\programs\lanterna\bin\Lanterna.exe");
    assert!(is_player_image(command, player));
    assert!(is_command_image(command, player));
    assert!(!is_command_image(player, player));
    assert!(!is_player_image(
        Path::new(r"C:\Other\bin\lanterna.exe"),
        player
    ));
    // The install's own ffmpeg.exe (casting) is ours; one from another folder is not.
    assert!(is_player_image(
        Path::new(r"c:\sandbox\programs\lanterna\FFmpeg.exe"),
        player
    ));
    assert!(!is_player_image(Path::new(r"C:\Other\ffmpeg.exe"), player));
    assert!(!is_player_image(
        Path::new(r"C:\Sandbox\Programs\Lanterna\sub\ffmpeg.exe"),
        player
    ));
    assert!(!is_player_image(
        Path::new(r"relative\lanterna.exe"),
        player
    ));
}

#[test]
fn a_process_with_another_start_time_is_not_verified() {
    // The current process is not a Lanterna, whatever its start time says.
    let mut info = RM_PROCESS_INFO::default();
    info.Process.dwProcessId = std::process::id();
    assert!(verify(&info, Path::new(r"C:\Sandbox\lanterna.exe")).is_none());
    let exe = std::env::current_exe().unwrap();
    // Right image but a wrong (zero) start time is refused as well.
    assert!(verify(&info, &exe).is_none());
}
