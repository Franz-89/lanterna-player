use super::*;
use std::path::PathBuf;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lanterna-about-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn nothing_installed_gives_an_empty_list_and_no_buttons() {
    let empty = temp("none");
    assert_eq!(
        discover_licences(&[empty.clone(), PathBuf::from("/nonexistent/lanterna")]),
        Licences::default()
    );
    let _ = std::fs::remove_dir_all(empty);
}

#[test]
fn the_first_folder_with_licences_wins() {
    let (a, b) = (temp("a"), temp("b"));
    std::fs::create_dir_all(b.join("licenses")).unwrap();
    std::fs::write(
        b.join("licenses/README.txt"),
        "libass 0.17.5 (ISC)  https://example.org/x.tar.xz\n",
    )
    .unwrap();
    std::fs::write(b.join(NOTICES_FILE), "notices").unwrap();
    let found = discover_licences(&[a.clone(), b.clone()]);
    assert_eq!(found.components.len(), 1);
    assert_eq!(found.components[0].name, "libass");
    assert_eq!(found.folder, Some(b.join("licenses")));
    assert_eq!(found.notices, Some(b.join(NOTICES_FILE)));
    let _ = std::fs::remove_dir_all(a);
    let _ = std::fs::remove_dir_all(b);
}
