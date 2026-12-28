use super::*;

#[test]
fn the_words_of_the_app() {
    assert_eq!(text("convert_disk_full"), "The disk is full");
}

#[test]
fn a_count_in_its_place() {
    assert_eq!(count("convert_left", 3), "Not started: 3");
}

#[test]
fn the_words_of_one_file_have_no_count() {
    assert_eq!(of_one_file("convert_lost_cover"), "Without the cover");
    assert_eq!(of_one_file("convert_disk_full"), "The disk is full");
}

#[test]
fn a_name_that_is_no_text_is_given_back() {
    assert_eq!(text("nothing_of_the_kind"), "nothing_of_the_kind");
}

#[test]
fn every_reason_and_loss_has_words() {
    let ids = lanterna_core::panels::text_ids();
    for id in ids.iter().filter(|id| id.starts_with("convert_")) {
        assert_ne!(text(id), *id);
    }
}
