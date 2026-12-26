use super::*;

#[test]
fn the_save_dialog_opens_beside_the_audio_file() {
    assert_eq!(
        save::folder_of(std::path::Path::new(r"C:\music\a.mp3")),
        Some(std::path::Path::new(r"C:\music"))
    );
    assert_eq!(save::folder_of(std::path::Path::new("a.mp3")), None);
}
