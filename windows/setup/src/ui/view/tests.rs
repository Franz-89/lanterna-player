use super::super::model::{Activity, Mode};
use super::*;
use lanterna_kit::strings::Lang;

#[test]
fn long_paths_keep_the_full_accessible_label_without_covering_the_button() {
    let fonts = Fonts::new().unwrap();
    let setup = Setup::new(
        Mode::Install {
            data: &[],
            fixture: false,
        },
        Lang::De,
        Page::welcome("0.3.0".into(), None, false, None),
    );
    let dir = format!(r"C:\{}\Lanterna", "long-folder\\".repeat(50));
    let scene = Scene::new(
        &setup,
        &fonts,
        (WIDTH, HEIGHT),
        Path::new(&dir),
        Path::new(""),
    )
    .unwrap();
    let folder = scene
        .texts
        .iter()
        .find(|text| scene.items[text.item].id == Id::Folder)
        .unwrap();
    assert!(scene.items[folder.item].name.ends_with(&dir));
    let label = folder.shortened.as_deref().unwrap();
    assert!(label.contains('…') && label.ends_with("Lanterna"));
    let button = scene
        .items
        .iter()
        .find(|item| item.id == Id::Primary)
        .unwrap();
    assert!(scene.glass.unwrap().bottom() + 8.0 <= button.rect.y);
}

#[test]
fn translated_pages_fit_at_the_designed_window_size() {
    let fonts = Fonts::new().unwrap();
    let dir = Path::new(r"C:\Users\Lanterna Setup Test\AppData\Local\Programs\Lanterna");
    let log = Path::new(r"C:\Users\Lanterna Setup Test\AppData\Local\Temp\Lanterna-Setup.log");
    for &lang in Lang::ALL {
        for page in [
            Page::welcome(
                "0.3.0".into(),
                Some(Some("0.2.0".into())),
                true,
                Some(false),
            ),
            Page::Confirm { remove_data: false },
            Page::Progress(Activity::default()),
            Page::Finish {
                version: "0.3.0".into(),
                launch: true,
                default_player: true,
            },
            Page::Done,
            Page::error(
                io::Error::other(
                    "Could not replace the installed files because a file was in use.",
                ),
                true,
            ),
        ] {
            let mut setup = Setup::new(Mode::Uninstall, lang, page);
            setup.updating = true;
            let scene = Scene::new(&setup, &fonts, (WIDTH, HEIGHT), dir, log).unwrap();
            let button_top = scene
                .items
                .iter()
                .find(|item| item.id == Id::Primary)
                .map_or(HEIGHT, |item| item.rect.y);
            assert!(
                scene
                    .glass
                    .is_none_or(|glass| glass.bottom() <= button_top - 8.0),
                "{lang:?}: {:?}; glass {:?}, button at {button_top}",
                setup.page,
                scene.glass
            );
            for item in scene.items {
                assert!(
                    item.rect.right() <= WIDTH && item.rect.bottom() <= HEIGHT,
                    "{lang:?}: {}",
                    item.name
                );
                if matches!(item.kind, Kind::Value) {
                    assert!(
                        fonts.measure(&item.name, &fonts.body) < item.rect.w,
                        "{lang:?}: {}",
                        item.name
                    );
                }
            }
        }
    }
}
