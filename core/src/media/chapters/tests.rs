use super::ChapterKind::*;
use super::*;

fn chapter(title: &str, start: f64) -> Chapter {
    Chapter {
        title: title.into(),
        start,
    }
}

#[test]
fn intro_titles_in_the_ten_languages() {
    for title in [
        "Intro",
        "Opening",
        "OP",
        "OP1",
        "Opening 2",
        "NCOP",
        "Opening Credits",
        "Sigla",
        "Sigla iniziale",
        "Titoli di testa",
        "Générique",
        "Apertura",
        "Vorspann",
        "Abertura",
        "Заставка",
        "オープニング",
        "片头",
        "오프닝",
        "Opening (Creditless)",
        "  intro  ",
        "Main Titles",
        "Title Sequence",
        "Opening Theme",
    ] {
        assert_eq!(classify_title(title), Some(Intro), "{title}");
    }
}

#[test]
fn recap_titles() {
    for title in [
        "Recap",
        "Previously",
        "Previously on Breaking Bad",
        "Riassunto",
        "Riepilogo",
        "Nelle puntate precedenti",
        "Résumé",
        "Précédemment",
        "Précédemment dans Show",
        "Resumen",
        "Anteriormente",
        "Resumo",
        "Zusammenfassung",
        "Was bisher geschah",
        "Ранее",
        "Предыдущие серии",
        "前情提要",
        "あらすじ",
        "이전 줄거리",
    ] {
        assert_eq!(classify_title(title), Some(Recap), "{title}");
    }
}

#[test]
fn credits_titles() {
    for title in [
        "Credits",
        "End Credits",
        "Ending",
        "ED",
        "ED2",
        "NCED",
        "Outro",
        "Titoli di coda",
        "Sigla finale",
        "Générique de fin",
        "Créditos",
        "Créditos finais",
        "Abspann",
        "Титры",
        "片尾",
        "エンディング",
        "엔딩",
        "Ending Part 2",
        "Closing Credits",
    ] {
        assert_eq!(classify_title(title), Some(Credits), "{title}");
    }
}

#[test]
fn preview_titles() {
    for title in [
        "Preview",
        "Next Time",
        "Next Episode Preview",
        "Anteprima",
        "Prossimamente",
        "Prochainement",
        "Avance",
        "Vorschau",
        "Превью",
        "次回予告",
        "다음 회 예고",
        "下集预告",
    ] {
        assert_eq!(classify_title(title), Some(Preview), "{title}");
    }
}

#[test]
fn unrelated_titles_are_never_skippable() {
    for title in [
        "",
        "Chapter 01",
        "Capitolo 01",
        "Chapitre 3",
        "Kapitel 2",
        "Capítulo 4",
        "第1章",
        "Introduction to Thermodynamics",
        "Opening the Door",
        "The End",
        "Episode 1",
        "Show.S01E01.1080p.WEB-DL.x264-GRP",
        "Cold Open",
        "Prologue",
        "Epilogue",
        "Scene 12",
        "Ed Sheeran",
        "Credit Card",
        "Final Credits Scene Argument",
    ] {
        assert_eq!(classify_title(title), None, "{title}");
    }
}

#[test]
fn segments_run_to_the_next_chapter_or_the_end() {
    let chapters = [
        chapter("Recap", 0.0),
        chapter("Opening", 60.0),
        chapter("Part 1", 150.0),
        chapter("Ending", 1300.0),
    ];
    let segments = skip_segments(&chapters, 1420.0);
    assert_eq!(
        segments,
        [
            SkipSegment {
                kind: Recap,
                start: 0.0,
                end: 60.0
            },
            SkipSegment {
                kind: Intro,
                start: 60.0,
                end: 150.0
            },
            SkipSegment {
                kind: Credits,
                start: 1300.0,
                end: 1420.0
            },
        ]
    );
}

#[test]
fn implausible_ranges_are_left_out() {
    // An "intro" chapter covering most of a film, and a last chapter with an unknown end.
    let chapters = [chapter("Intro", 0.0), chapter("Main", 3000.0)];
    assert!(skip_segments(&chapters, 7000.0).is_empty());
    assert!(skip_segments(&[chapter("Credits", 100.0)], 0.0).is_empty());
    assert!(skip_segments(&[chapter("Intro", 10.0), chapter("Main", 10.2)], 100.0).is_empty());
}

#[test]
fn detects_empty_timestamps_and_generic_numbered_chapter_titles() {
    for generic in [
        "",
        "   ",
        "00:00:00.000",
        "1:23:45",
        "01",
        "Chapter 01",
        "Capitolo 3",
        "Chapitre 2",
        "Kapitel 4",
        "Capítulo 5",
        "Глава 6",
        "章节 1",
        "第1章",
        "第１章",
        "第１２章",
        "チャプター 1",
        "チャプター３",
        "챕터 1",
        "제1장",
        "Part 1",
    ] {
        assert!(is_generic_title(generic), "{generic:?} should be generic");
    }
    for meaningful in [
        "Opening",
        "Cold Open",
        "1. Arrival",
        "Chapter 1: Departure",
        "Capitolo 3 - La fuga",
        "Introduction to Thermodynamics",
    ] {
        assert!(
            !is_generic_title(meaningful),
            "{meaningful:?} should be meaningful"
        );
    }
}
