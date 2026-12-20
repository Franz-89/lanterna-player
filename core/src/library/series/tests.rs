use super::*;
use std::path::PathBuf;

fn ep(name: &str) -> Option<(Option<u32>, u32, u32)> {
    parse_name(name).map(|p| (p.episode.season, p.episode.first, p.episode.last))
}

#[test]
fn season_and_episode_markers() {
    assert_eq!(
        ep("Show.S01E02.1080p.WEB-DL.x264.mkv"),
        Some((Some(1), 2, 2))
    );
    assert_eq!(ep("show s1e2.mkv"), Some((Some(1), 2, 2)));
    assert_eq!(ep("Show - S10E123 - Title.mp4"), Some((Some(10), 123, 123)));
    assert_eq!(ep("Show S01 E04.mkv"), Some((Some(1), 4, 4)));
    assert_eq!(ep("Show 1x02.avi"), Some((Some(1), 2, 2)));
    assert_eq!(ep("Show.12x05.720p.mkv"), Some((Some(12), 5, 5)));
}

#[test]
fn multi_episode_files() {
    assert_eq!(ep("Show.S01E01-E02.mkv"), Some((Some(1), 1, 2)));
    assert_eq!(ep("Show.S01E01E02E03.mkv"), Some((Some(1), 1, 3)));
    assert_eq!(ep("Show.S01E01-02.mkv"), Some((Some(1), 1, 2)));
    // A resolution after the dash is not a second episode.
    assert_eq!(ep("Show.S01E01-1080p.mkv"), Some((Some(1), 1, 1)));
    assert_eq!(
        parse_name("Show.S01E01-E02.mkv").unwrap().episode.label(),
        "S01E01-E02"
    );
}

#[test]
fn episode_words_in_several_languages() {
    assert_eq!(ep("Episode 2.mkv"), Some((None, 2, 2)));
    assert_eq!(ep("Episodio 12 - Il ritorno.mkv"), Some((None, 12, 12)));
    assert_eq!(ep("Ep. 7.mp4"), Some((None, 7, 7)));
    assert_eq!(ep("Show Ep07.mp4"), Some((None, 7, 7)));
    assert_eq!(ep("Série Épisode 03.mkv"), Some((None, 3, 3)));
    assert_eq!(ep("Folge 4.mkv"), Some((None, 4, 4)));
    assert_eq!(ep("アニメ 第05話.mkv"), Some((None, 5, 5)));
    assert_eq!(ep("剧集 第12集.mkv"), Some((None, 12, 12)));
    assert_eq!(ep("드라마 8화.mkv"), Some((None, 8, 8)));
    assert_eq!(ep("Show.E05.mkv"), Some((None, 5, 5)));
}

#[test]
fn season_in_words_next_to_an_episode_word() {
    assert_eq!(ep("Show Season 2 Episode 5.mkv"), Some((Some(2), 5, 5)));
    assert_eq!(ep("Show Stagione 3 Episodio 01.mkv"), Some((Some(3), 1, 1)));
}

#[test]
fn anime_style_numbers() {
    assert_eq!(
        ep("[Group] Show - 02 [1080p][ABCD1234].mkv"),
        Some((None, 2, 2))
    );
    assert_eq!(ep("Show - 12v2.mkv"), Some((None, 12, 12)));
    assert_eq!(ep("Show - 15 (BD 720p).mkv"), Some((None, 15, 15)));
}

#[test]
fn years_resolutions_and_codecs_are_not_episodes() {
    for name in [
        "Movie.2024.1080p.x264.mkv",
        "Movie (2024).mkv",
        "Movie.1920x1080.mkv",
        "Movie 16x9.mkv",
        "Movie.2160p.HDR.x265.10bit.mkv",
        "Movie - 720p.mkv",
        "Movie - 2024.mkv",
        "Movie - 1080p.mkv",
        "Se7en.mkv",
        "Show.S01.COMPLETE.1080p.mkv",
        "holiday.mp4",
        "Movie.DDP5.1.Atmos.mkv",
    ] {
        assert_eq!(ep(name), None, "{name}");
    }
}

#[test]
fn series_and_titles() {
    let p = parse_name("Breaking.Bad.S01E04.Cancer.Man.1080p.BluRay.x264.mkv").unwrap();
    assert_eq!(p.series, "breaking bad");
    assert_eq!(p.series_title, "Breaking Bad");
    assert_eq!(p.title, "Cancer Man");
    let p = parse_name("[Grp] Some Show - 03 [1080p].mkv").unwrap();
    assert_eq!(p.series, "some show");
    assert_eq!(p.title, "");
    let p = parse_name("Episode 4 - The Plan.mkv").unwrap();
    assert_eq!(p.series, "");
    assert_eq!(p.title, "The Plan");
}

#[test]
fn folders_give_the_season() {
    assert_eq!(season_of_folder("Season 2"), Some(2));
    assert_eq!(season_of_folder("Stagione 03"), Some(3));
    assert_eq!(season_of_folder("S02"), Some(2));
    assert_eq!(season_of_folder("第2季"), Some(2));
    assert_eq!(season_of_folder("Specials"), Some(0));
    assert_eq!(season_of_folder("Holidays"), None);
    assert_eq!(season_of_folder("Sample"), None);
    let p = parse_path(&PathBuf::from("Show/Season 2/Episode 05.mkv")).unwrap();
    assert_eq!(p.episode.season, Some(2));
    assert_eq!(p.episode.label(), "S02E05");
}

#[test]
fn playlist_labels() {
    let label = |n: &str| playlist_label(&PathBuf::from(n));
    assert_eq!(
        label("Breaking Bad S01E04 Cancer Man 1080p.mkv").as_deref(),
        Some("S01E04 · Cancer Man")
    );
    assert_eq!(
        label("Show.S02E10.1080p.mkv").as_deref(),
        Some("S02E10 · Show")
    );
    assert_eq!(label("S01E01.mkv").as_deref(), Some("S01E01"));
    assert_eq!(label("Episode 3.mkv").as_deref(), Some("E03"));
    assert_eq!(label("holiday.mp4"), None);
}

#[test]
fn the_next_episode_follows_in_the_same_series() {
    let p = |n: &str| parse_name(n).unwrap();
    assert!(is_next_episode(
        &p("Show S01E01.mkv"),
        &p("Show S01E02.mkv")
    ));
    assert!(is_next_episode(
        &p("Show S01E01-E02.mkv"),
        &p("Show S01E03.mkv")
    ));
    assert!(is_next_episode(
        &p("Show S01E10.mkv"),
        &p("Show S02E01.mkv")
    ));
    assert!(!is_next_episode(
        &p("Show S01E01.mkv"),
        &p("Show S01E03.mkv")
    ));
    assert!(!is_next_episode(
        &p("Show S01E01.mkv"),
        &p("Other S01E02.mkv")
    ));
    assert!(!is_next_episode(
        &p("Show S01E01.mkv"),
        &p("Show S01E01.mkv")
    ));
    assert!(!is_next_episode(
        &p("Show S01E10.mkv"),
        &p("Show S03E01.mkv")
    ));
    assert!(is_next_episode(&p("Episode 1.mkv"), &p("Episode 2.mkv")));
}

#[test]
fn mixed_notations_are_ordered_by_episode() {
    let dir = tempfile::tempdir().unwrap();
    for n in [
        "Show 1x03.mkv",
        "Show S01E01.mkv",
        "Show 1x02.mkv",
        "Show S02E01.mkv",
    ] {
        std::fs::write(dir.path().join(n), b"x").unwrap();
    }
    let list =
        crate::library::playlist::FolderPlaylist::for_file(&dir.path().join("Show 1x02.mkv"));
    let names: Vec<_> = list
        .items()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "Show S01E01.mkv",
            "Show 1x02.mkv",
            "Show 1x03.mkv",
            "Show S02E01.mkv"
        ]
    );
}

#[test]
fn a_folder_with_a_non_episode_keeps_natural_order() {
    let dir = tempfile::tempdir().unwrap();
    for n in ["b.mkv", "a S01E02.mkv", "a S01E01.mkv"] {
        std::fs::write(dir.path().join(n), b"x").unwrap();
    }
    let list = crate::library::playlist::FolderPlaylist::for_file(&dir.path().join("b.mkv"));
    let names: Vec<_> = list
        .items()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["a S01E01.mkv", "a S01E02.mkv", "b.mkv"]);
}

#[test]
fn files_follow_by_path() {
    let a = PathBuf::from("Show/Season 1/Show S01E09.mkv");
    let b = PathBuf::from("Show/Season 1/Show S01E10.mkv");
    assert!(follows(&a, &b));
    assert!(!follows(&b, &a));
    assert!(!follows(&a, &PathBuf::from("holiday.mp4")));
}

#[test]
fn a_resolution_or_a_number_after_the_episode_is_not_a_range() {
    assert_eq!(ep("Show.S01E01-720.mkv"), Some((Some(1), 1, 1)));
    assert_eq!(ep("Show S01E01-10 Title.mkv"), Some((Some(1), 1, 1)));
    assert_eq!(ep("Show S01E01-02.mkv"), Some((Some(1), 1, 2)));
    assert_eq!(ep("Show S01E01-E02.mkv"), Some((Some(1), 1, 2)));
}

#[test]
fn bare_numbers_in_movie_names_are_not_episodes() {
    for name in [
        "Movie - 300.mkv",
        "1917 (2019).mkv",
        "Movie.2019.1080p.x264.mkv",
        "Movie x264.mkv",
        "Movie - 1080p.mkv",
    ] {
        assert!(ep(name).is_none(), "{name}");
    }
    assert_eq!(ep("Show - 02.mkv"), Some((None, 2, 2)));
}
