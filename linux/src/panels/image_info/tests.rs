use super::*;
use crate::i18n::{self, Key};
use crate::panels::settings::test_panel;
use lanterna_core::{InfoField, InfoValue, MediaKind};
use std::time::Duration;

#[test]
fn the_panel_is_offered_for_a_picture_and_not_for_a_video_or_nothing() {
    assert!(offered(true, MediaProfile::for_kind(MediaKind::Image)));
    for kind in [MediaKind::Video, MediaKind::Audio] {
        assert!(!offered(true, MediaProfile::for_kind(kind)), "{kind:?}");
    }
    // Nothing is open: the profile of the last file means nothing.
    assert!(!offered(false, MediaProfile::for_kind(MediaKind::Image)));
}

#[test]
fn rows_belong_to_the_load_they_were_read_for_and_a_late_read_is_dropped() {
    let first = Instant::now();
    let second = first + Duration::from_millis(5);
    // The same picture, still the open load.
    assert!(read_is_current(Some(first), Some(first)));
    // Read for the previous picture, finished after the next one loaded.
    assert!(!read_is_current(Some(first), Some(second)));
    // Read while nothing was loaded, or nothing is open now.
    assert!(!read_is_current(None, None));
    assert!(!read_is_current(Some(first), None));
}

#[test]
fn a_long_value_is_whole_in_the_accessibility_description_of_its_row() {
    use crate::a11y::{Key as A11yKey, describe};
    use crate::controls::layer::Model;
    i18n::set_language(i18n::Lang::En);
    let name = format!("{}.jpg", "a_very_long_file_name_".repeat(8));
    let row = InfoRow {
        field: InfoField::FileName,
        value: InfoValue::Text(name.clone()),
    };
    let mut m = Model {
        wanted: true,
        empty: false,
        ..Model::default()
    };
    m.panel = Some(Panel::Settings(test_panel(
        PanelKind::ImageInfo,
        image_info_rows(&[row], &text_of),
        600.0,
    )));
    m.panel_open = true;
    let specs = describe(&m, 1280.0, 720.0);
    let panel = specs.iter().find(|s| s.key == A11yKey::Settings).unwrap();
    assert_eq!(panel.name, i18n::text(Key::ImageInfo));
    let row = specs.iter().find(|s| s.key == A11yKey::Row(0)).unwrap();
    assert_eq!(row.name, i18n::text(Key::ImageInfoName));
    assert_eq!(row.description.as_deref(), Some(name.as_str()));
    assert!(!row.focusable);
}
