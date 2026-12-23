use super::*;
use crate::panels::playlist::playlist_panel;
use crate::panels::settings::settings_panel::{self, Part};
use crate::strings::{self, Lang};
use lanterna_core::Settings;
use lanterna_core::controls::BarFacts;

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

    ui.open_gear(&MenuState::default(), None, false).unwrap();
    assert_eq!(ui.prompts.visible().count(), 0);
    ui.close_settings().unwrap();
    assert_eq!(ui.prompts.visible().count(), 2);
}
