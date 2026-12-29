use super::*;
use crate::panels::gear::gear_panel::GearPage;
use crate::panels::playlist::playlist_panel;
use crate::panels::settings::settings_panel::{self, Part};
use crate::strings::{self, Lang};
use lanterna_core::Settings;
use lanterna_core::controls::BarFacts;
use lanterna_core::media::profile::{BarSet, WindowLayout};
use lanterna_core::panels::transcript::{PanelKey, Part as PanelPart, View};
use lanterna_core::speech::run::{Fail, Phase, TPhase};
use lanterna_core::transcript::controller::{Status, Translation, Unavailable};
use lanterna_core::transcript::lines::Line;
use std::time::Instant;

#[test]
fn language_refresh_keeps_the_open_panel_and_replaces_the_button_label() {
    let mut ui = Ui::new(HWND::default(), 1.0, (800, 350)).unwrap();
    let settings = Settings {
        audio_languages: vec!["fr".into()],
        ..Settings::default()
    };
    ui.open_settings(settings_panel::rows_with(
        &settings,
        &settings_panel::ModelsView::unknown(),
    ))
    .unwrap();
    ui.set_settings_t(1.0).unwrap();
    let model = &mut ui.settings.as_mut().unwrap().model;
    model.focus = settings_panel::Stop::Row(2);
    model.scroll_by(40.0);
    let scroll = model.scroll;
    ui.empty_widgets[0].hover_t = 0.5;

    strings::set_language(Lang::De);
    ui.refresh_language(settings_panel::rows_with(
        &settings,
        &settings_panel::ModelsView::unknown(),
    ))
    .unwrap();

    assert_eq!(ui.settings_t(), 1.0);
    let model = &ui.settings.as_ref().unwrap().model;
    assert_eq!(model.scroll, scroll);
    assert_eq!(model.focus, settings_panel::Stop::Row(2));
    let audio = model
        .rows()
        .iter()
        .find(|row| row.id == settings_panel::RowId::AudioLanguage)
        .unwrap();
    assert_eq!(audio.selected_label(&crate::input::text_of), "Französisch");
    assert_eq!(
        ui.empty_widgets[0].kind,
        Kind::TextButton {
            label: "Datei öffnen"
        }
    );
    assert_eq!(ui.empty_widgets[0].hover_t, 0.5);
}

#[test]
fn layout_is_available_without_a_graphics_device() {
    let mut ui = Ui::new(HWND::default(), 1.0, (1280, 720)).unwrap();
    ui.set_controls(1.0).unwrap();
    ui.set_title("Demo").unwrap();
    ui.draw_bar().unwrap();
    ui.commit().unwrap();
    assert!(ui.scene.borrow().is_none());
    assert_eq!(ui.bar.width(), theme::BAR_MAX_W);
}

#[test]
fn playlist_fits_and_hits_rows_at_two_hundred_percent_scale() {
    let mut ui = Ui::new(HWND::default(), 2.0, (1366, 768)).unwrap();
    let paths = (0..20)
        .map(|i| std::path::PathBuf::from(format!("clip {i}.mp4")))
        .collect();
    ui.open_playlist(paths, 14).unwrap();
    ui.set_settings_t(1.0).unwrap();
    let rect = ui.settings_rect_px();
    assert!(rect.x >= 0.0 && rect.right() <= 1366.0 && rect.bottom() <= 768.0);
    assert_eq!(ui.playlist_hit(25, 30), None);
    let row = ui.playlist_ref().unwrap().visible_row_rect(14).unwrap();
    let (x, y) = ui.overlay_rect_to_px(row).center();
    assert_eq!(
        ui.playlist_hit(x as i32, y as i32),
        Some(Some(playlist_panel::Part::File(14)))
    );
    ui.set_geometry(2.0, (640, 480)).unwrap();
    ui.sync_settings_height();
    let narrow = ui.settings_rect_px();
    assert!(narrow.x >= 0.0 && narrow.right() <= 640.0);
}

#[test]
fn client_bounds_and_hit_testing_agree_at_fractional_dpi() {
    for s in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let client = ((480.0 * s) as i32, (270.0 * s) as i32);
        let mut ui = Ui::new(HWND::default(), s, client).unwrap();
        let open = ui.empty_widgets[0].rect;
        let x = (client.0 as f32 - theme::EMPTY_W * s) / 2.0 + open.center().0 * s;
        let y = (client.1 as f32 - theme::EMPTY_H * s) / 2.0 + open.center().1 * s;
        assert!(y + open.h * s / 2.0 <= client.1 as f32);
        assert_eq!(
            ui.hit(x as i32, y as i32, false, true),
            Some(WidgetId::OpenFile)
        );

        ui.open_settings(settings_panel::rows_with(
            &Settings::default(),
            &settings_panel::ModelsView::unknown(),
        ))
        .unwrap();
        for part in [Part::Close, Part::Toggle(0), Part::Toggle(1)] {
            let (x, y) = ui.settings_part_rect_px(part).unwrap().center();
            assert_eq!(ui.settings_hit(x as i32, y as i32), Some(Some(part)));
        }
        let model = &mut ui.settings.as_mut().unwrap().model;
        let last_segmented_row = model
            .rows()
            .iter()
            .position(|row| row.id == settings_panel::RowId::CastQuality)
            .unwrap();
        for _ in 0..last_segmented_row {
            model.key(settings_panel::PanelKey::Down);
        }
        let part = Part::Segment(last_segmented_row, 2);
        let (x, y) = ui.settings_part_rect_px(part).unwrap().center();
        assert_eq!(ui.settings_hit(x as i32, y as i32), Some(Some(part)));
        assert_eq!(ui.settings_hit(client.0 - 1, 25), None);

        // A bar without a file has nothing to press.
        ui.bar.apply_view(&BarView {
            facts: BarFacts {
                has_media: true,
                has_duration: true,
                ..BarFacts::default()
            },
            duration: 120.0,
            volume: 100.0,
            ..BarView::default()
        });
        for pip in [false, true] {
            ui.set_pip(pip).unwrap();
            let bar = ui.bar_rect_px();
            if !pip {
                assert_eq!(
                    ui.bar_top_inset_px(),
                    ((theme::BAR_H + theme::BAR_MARGIN + theme::SUBTITLE_BAR_GAP) * s).round()
                        as u32
                );
            }
            assert!(ui.bar.widget(WidgetId::PlayPause).unwrap().is_interactive());
            for widget in ui.bar.widgets.iter().filter(|w| w.is_interactive()) {
                let (x, y) = widget.rect.center();
                assert_eq!(
                    ui.hit((bar.x + x * s) as i32, (bar.y + y * s) as i32, true, false),
                    Some(widget.id)
                );
            }
        }
    }
}

#[test]
fn animation_ticks_do_not_invalidate_widget_pixels() {
    let bar = BottomBar::new();
    for w in bar.widgets.iter().chain(empty::widgets().iter()) {
        let mut changed = w.clone();
        changed.hot = true;
        changed.hover_t = 0.62;
        assert!(w.same_paint(&changed));
        changed.pressed = true;
        assert_eq!(w.same_paint(&changed), !w.visible);
    }
}

#[test]
fn bar_width_cache_reuses_measurements_until_shape_text_format_or_dpi_changes() {
    let mut cache = BarWidthCache::default();
    let calls = Cell::new(0usize);
    let mut widths = |dur: f64, fonts_gen: u64, scale: f32| {
        let widths = cache.widths(dur, fonts_gen, scale, |s| {
            calls.set(calls.get() + 1);
            s.chars().count() as f32 * 7.0
        });
        (widths, calls.replace(0))
    };
    let (minutes, measured) = widths(120.0, 0, 1.0);
    assert_eq!((minutes, measured), ((44.0, 51.0), 2));
    assert_eq!(widths(300.0, 0, 1.0), (minutes, 0), "the same shape");
    assert_eq!(widths(700.0, 0, 1.0), ((51.0, 58.0), 2));
    assert_eq!(widths(700.0, 1, 1.0).1, 2, "another language");
    assert_eq!(widths(700.0, 1, 1.5).1, 2, "another scale");
    assert_eq!(widths(700.0, 1, 1.5).1, 0);
}

#[test]
fn any_modal_overlay_hides_series_prompts_until_closed() {
    use crate::menus::menu::MenuState;
    use crate::series::prompts::{CountdownClock, PromptButton};
    use lanterna_core::media::chapters::ChapterKind;

    let mut ui = Ui::new(HWND::default(), 1.0, (800, 450)).unwrap();
    ui.set_skip(Some(PromptButton::skip(
        ChapterKind::Intro,
        "Skip intro",
        None,
    )));
    ui.set_next(Some(PromptButton::next(
        "Next episode",
        "Next: S01E02".into(),
        CountdownClock::new(5_000, std::time::Instant::now(), true),
    )));
    assert_eq!(ui.prompts.visible().count(), 2);

    ui.open_settings(settings_panel::rows_with(
        &Settings::default(),
        &settings_panel::ModelsView::unknown(),
    ))
    .unwrap();
    assert_eq!(ui.prompts.visible().count(), 0);
    ui.close_settings().unwrap();
    assert_eq!(ui.prompts.visible().count(), 2);

    ui.open_playlist(vec![std::path::PathBuf::from("a.mkv")], 0)
        .unwrap();
    assert_eq!(ui.prompts.visible().count(), 0);
    ui.close_settings().unwrap();
    assert_eq!(ui.prompts.visible().count(), 2);

    ui.open_shortcuts(false).unwrap();
    assert_eq!(ui.prompts.visible().count(), 0);
    ui.close_settings().unwrap();
    assert_eq!(ui.prompts.visible().count(), 2);

    ui.open_gear(GearPage::Root, &MenuState::default(), None, false)
        .unwrap();
    assert_eq!(ui.prompts.visible().count(), 0);
    ui.close_settings().unwrap();
    assert_eq!(ui.prompts.visible().count(), 2);
}

/// The compact audio window with the transcript panel open, `client` in pixels.
fn transcript_ui(scale: f32, client: (i32, i32)) -> Ui {
    let mut ui = Ui::new(HWND::default(), scale, client).unwrap();
    ui.set_layout(WindowLayout::Compact, BarSet::Compact, true);
    ui.set_audio_panel(true);
    ui
}

fn phrases(count: usize) -> Vec<Line> {
    (0..count)
        .map(|i| Line {
            start: 7.0 * i as f64,
            end: 7.0 * i as f64 + 6.0,
            text: match i % 3 {
                0 => "So the first thing we did was to walk down to the harbour.".into(),
                1 => format!("Phrase number {i}, a short one."),
                _ => "And here is one that goes on for a good while, past the end of a row, \
                      because nobody stopped to breathe: Donaudampfschifffahrtsgesellschaftskapitänsmützenhalterungen."
                    .into(),
            },
            translation: (i % 2 == 0)
                .then(|| "Quindi la prima cosa che abbiamo fatto è stata scendere al porto.".into()),
        })
        .collect()
}

fn panel_view<'a>(status: Status, lines: &'a [Line], current: Option<usize>) -> View<'a> {
    View {
        status,
        translation: Translation::None,
        lines,
        current,
        translations: true,
        can_save: !lines.is_empty(),
        can_translate: !lines.is_empty(),
        can_recognise: true,
    }
}

fn italian() -> crate::transcript::Words {
    crate::transcript::Words {
        spoken: None,
        casting: false,
    }
}

#[test]
fn the_transcript_fits_and_hits_lines_at_two_hundred_percent_scale() {
    strings::set_language(Lang::En);
    let mut ui = transcript_ui(2.0, (1320, 960));
    let lines = phrases(30);
    let view = ui.transcript.as_mut().unwrap();
    view.update(
        panel_view(Status::Ready, &lines, Some(1)),
        italian(),
        Instant::now(),
    );
    let area = ui.transcript_area().unwrap();
    assert_eq!((area.x, area.y, area.w, area.h), (0.0, 160.0, 660.0, 320.0));
    let view = ui.transcript.as_ref().unwrap();
    assert_eq!((view.model.width, view.model.height), (660.0, 320.0));
    for part in view.model.buttons().collect::<Vec<_>>() {
        let r = ui.transcript_part_px(part).unwrap();
        assert!(r.x >= 0.0 && r.right() <= 1320.0, "{part:?}");
        assert!(r.y >= 320.0 && r.bottom() <= 960.0, "{part:?}");
    }
    let (x, y) = ui.transcript_part_px(PanelPart::Line(1)).unwrap().center();
    let (px, py) = ui.transcript_point(x as i32, y as i32).unwrap();
    assert_eq!(view.model.hit(px, py), Some(PanelPart::Line(1)));
    assert_eq!(ui.transcript_point(20, 100), None, "over the player");

    // The heights the model has are those of the text as it is drawn, a long word included.
    for i in view.model.visible_lines() {
        let r = view.model.text_rect(i);
        let drawn = view
            .fonts
            .wrapped_height(&lines[i].text, &view.text, r.w)
            .unwrap();
        assert!(r.h >= drawn, "line {i}: {} < {drawn}", r.h);
    }

    ui.set_audio_panel(false);
    assert!(ui.transcript.is_none());
}

#[test]
fn the_playlist_opens_over_the_transcript() {
    let mut ui = transcript_ui(1.0, (660, 480));
    let lines = phrases(12);
    ui.transcript.as_mut().unwrap().update(
        panel_view(Status::Ready, &lines, None),
        italian(),
        Instant::now(),
    );
    ui.open_playlist(vec![std::path::PathBuf::from("a.mp3")], 0)
        .unwrap();
    ui.set_settings_t(1.0).unwrap();
    let list = ui.settings_rect_px();
    let panel = ui.transcript_area().unwrap();
    assert!(
        list.bottom() > panel.y,
        "the playlist reaches over the panel"
    );
    assert_eq!(
        (panel.w, panel.h),
        (660.0, 320.0),
        "and takes no room from it"
    );
}

/// Prints how long a new width takes, every phrase measured again.
/// `cargo test --release -p lanterna resizing_the_transcript -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn resizing_the_transcript_measures_every_phrase() {
    for count in [700, 10_000] {
        let mut ui = transcript_ui(1.0, (660, 480));
        let lines: Vec<Line> = phrases(count)
            .into_iter()
            .enumerate()
            .map(|(i, mut line)| {
                // Each text its own: heights are kept by text.
                line.text = format!("{i} {}", line.text);
                line.translation = line.translation.map(|t| format!("{i} {t}"));
                line
            })
            .collect();
        let opened = Instant::now();
        ui.transcript.as_mut().unwrap().update(
            panel_view(Status::Ready, &lines, Some(0)),
            italian(),
            Instant::now(),
        );
        let first = opened.elapsed();
        let resized = Instant::now();
        ui.set_geometry(1.0, (600, 480)).unwrap();
        let again = resized.elapsed();
        println!("{count} lines: first measure {first:?}, new width {again:?}");
    }
}

/// Writes pictures of the panel to the folder in `LANTERNA_TRANSCRIPT_SHOTS`.
#[test]
#[ignore = "writes pictures"]
fn the_transcript_looks_right() {
    use crate::draw::gfx::Gfx;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
    };
    use windows::core::w;

    let Some(dir) = std::env::var_os("LANTERNA_TRANSCRIPT_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    // SAFETY: a window that is never shown, for the graphics device to have one.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            8,
            8,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap();
    let gfx = Gfx::new(hwnd).unwrap();
    let lines = phrases(12);
    let plain: Vec<Line> = phrases(12)
        .into_iter()
        .map(|mut line| {
            line.translation = None;
            line
        })
        .collect();
    let notice = lanterna_core::panels::transcript::Notice::Saved;
    let working = Status::Working {
        phase: Phase::Generating,
        percent: 34,
    };
    let names = [
        "empty",
        "working",
        "translating",
        "stopped",
        "ready",
        "ready_plain",
        "failed",
        "failed_empty",
        "notice",
        "no_speech",
        "casting",
        "ring_first",
        "ring_last",
    ];
    for (lang, folder) in [(Lang::En, ""), (Lang::It, "it"), (Lang::De, "de")] {
        strings::set_language(lang);
        let dir = dir.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        for name in names {
            for scale in [1.0_f32, 1.5, 2.0] {
                // The narrowest window and the usual one.
                for width in [432.0_f32, 660.0] {
                    let px = |dip: f32| (dip * scale) as i32;
                    let mut ui = transcript_ui(scale, (px(width), px(480.0)));
                    let casting = name == "casting";
                    let mut shown = match name {
                        "empty" => panel_view(Status::Empty, &[], None),
                        "working" | "translating" => panel_view(working, &lines, Some(1)),
                        "stopped" => panel_view(Status::Stopped { percent: 40 }, &plain, Some(1)),
                        "ready_plain" => panel_view(Status::Ready, &plain, Some(1)),
                        "failed" => panel_view(Status::Failed(Fail::Network), &lines[..2], None),
                        "failed_empty" => panel_view(Status::Failed(Fail::Network), &[], None),
                        "no_speech" => panel_view(Status::NoSpeech, &[], None),
                        "casting" => {
                            panel_view(Status::Unavailable(Unavailable::Casting), &lines, Some(0))
                        }
                        "ring_first" => panel_view(Status::Ready, &lines, Some(0)),
                        _ => panel_view(Status::Ready, &lines, Some(3)),
                    };
                    if name == "translating" {
                        shown.translation = Translation::Working {
                            phase: TPhase::Translating,
                            percent: 12,
                        };
                        shown.can_save = false;
                    }
                    shown.can_translate &= !casting;
                    shown.can_recognise &= !casting;
                    let words = crate::transcript::Words {
                        casting,
                        ..italian()
                    };
                    let view = ui.transcript.as_mut().unwrap();
                    view.update(shown, words, Instant::now());
                    match name {
                        "notice" => {
                            view.measured(|model, measure| {
                                model.show_notice(notice, Instant::now(), measure)
                            });
                            view.model.hot = Some(PanelPart::Line(2));
                        }
                        "working" => {
                            view.measured(|model, measure| {
                                model.focus_part(PanelPart::Line(2), measure)
                            });
                        }
                        "translating" => {
                            view.measured(|model, measure| {
                                model.focus_part(PanelPart::StopTranslation, measure)
                            });
                        }
                        "ring_first" => {
                            view.measured(|model, measure| model.key(PanelKey::Home, measure));
                        }
                        "ring_last" => {
                            view.measured(|model, measure| model.key(PanelKey::End, measure));
                        }
                        _ => {}
                    }
                    // The rows of the footer: at most two.
                    if scale == 1.0 {
                        let model = &view.model;
                        let message = model.message().filter(|_| !model.is_empty());
                        let mut rows: Vec<i32> = model
                            .buttons()
                            .filter_map(|part| model.part_rect(part))
                            .chain(message.map(|(_, r)| r))
                            .map(|r| r.y as i32)
                            .collect();
                        rows.sort_unstable();
                        rows.dedup();
                        println!("{folder} {name} {width}: {} footer rows", rows.len());
                    }
                    let size = (view.model.width, view.model.height);
                    let picture = gfx
                        .snapshot(size, scale, theme::Color::rgba(0.0, 0.0, 0.0, 1.0), |c| {
                            crate::transcript::draw(view, c)
                        })
                        .unwrap();
                    let file = dir.join(format!(
                        "{name}_{}_{}.png",
                        width as u32,
                        (scale * 100.0) as u32
                    ));
                    let file = std::fs::File::create(file).unwrap();
                    let mut encoder = png::Encoder::new(file, picture.width, picture.height);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    encoder
                        .write_header()
                        .unwrap()
                        .write_image_data(&picture.rgba)
                        .unwrap();
                }
            }
        }
    }
    // SAFETY: the window made above.
    unsafe { DestroyWindow(hwnd) }.unwrap();
}
