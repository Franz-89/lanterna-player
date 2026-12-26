use std::cell::RefCell;

use lanterna_core::{MediaKind, MediaProfile};

use super::*;
use crate::controls::model::{AbLoop, BarView};
use crate::i18n::{Key, Lang};
use crate::panels::playlist::PlaylistPanel;
use lanterna_core::controls::BarFacts;

/// Draws a frame of the layer (the bar with the A-B repeat, the playlist panel) over a stand-in
/// for a video into PNG files in `dir`, to look at them. Called by `app::tests::render_png`, which has
/// initialised GTK.
pub(crate) fn render_png(dir: &str) {
    crate::i18n::set_language(crate::i18n::Lang::En);
    let (w, h) = (1280.0_f32, 720.0_f32);
    let widget: gtk::Widget = gtk::DrawingArea::new().upcast();
    let view = |ab_loop| BarView {
        facts: BarFacts {
            has_media: true,
            has_previous: true,
            has_next: true,
            has_duration: true,
            ..BarFacts::default()
        },
        position: 150.0,
        duration: 600.0,
        buffered: 330.0,
        volume: 80.0,
        ab_loop,
        ..BarView::default()
    };
    let frame = |name: &str, m: &Model| {
        let snap = gtk::Snapshot::new();
        snap.append_color(
            &gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0),
            &gtk::graphene::Rect::new(0.0, 0.0, w, h),
        );
        let cache = RefCell::new(crate::draw::paint::Cache::new());
        draw(&Painter::new(&snap, &widget, &cache), m, w, h);
        let node = snap.to_node().expect("something was drawn");
        crate::platform::test_support::save_png(
            &node,
            &format!("{dir}/{name}-{}x{}.png", w as i32, h as i32),
        );
    };
    let model = |ab_loop| {
        let mut m = Model {
            wanted: true,
            empty: false,
            controls_t: 1.0,
            panel_top: 47.0,
            ..Model::default()
        };
        m.sync_geometry(w, h);
        m.bar.apply_view(&view(ab_loop));
        m
    };
    // The bar as on Windows: the slider open with a boost volume, the subtitles and the gear on,
    // a TV, the seek preview with a chapter name, a narrow window and the compact audio window.
    let full_view = |tweak: &dyn Fn(&mut BarView)| {
        let mut v = view(AbLoop::Off);
        v.facts.has_subtitles = true;
        v.chapters = vec![0.0, 200.0, 400.0];
        tweak(&mut v);
        v
    };
    let mut m = model(AbLoop::Off);
    m.bar.apply_view(&full_view(&|v| {
        v.volume = 115.0;
        v.facts.subtitles_on = true;
        v.facts.gear_open = true;
        v.facts.cast_available = true;
    }));
    m.bar.set_volume_expand(1.0);
    frame("bar-volume-open", &m);
    m.bar.set_volume_expand(0.0);
    m.bar.apply_view(&full_view(&|v| {
        v.volume = 40.0;
        v.facts.paused = true;
        v.facts.show_remaining = true;
        v.facts.cast_available = true;
        v.facts.casting = true;
        v.facts.has_previous = false;
    }));
    if let Some(w) = m.bar.widget_mut(WidgetId::Seek) {
        w.hover_t = 1.0;
    }
    if let Some(w) = m.bar.widget_mut(WidgetId::Fullscreen) {
        w.hover_t = 1.0;
    }
    frame("bar-casting-hover", &m);
    for (name, chapter, thumb) in [
        ("tooltip-picture-chapter", Some("The long road home"), true),
        ("tooltip-chapter", Some("Chapter 2"), false),
        ("tooltip-time", None, false),
    ] {
        let mut m = model(AbLoop::Off);
        m.bar.apply_view(&full_view(&|_| {}));
        let bar_y = m.bar_rect(w, h).y;
        m.tooltip = Some(Tooltip {
            text: "4:10".into(),
            chapter: chapter.map(str::to_owned),
            anchor_x: 520.0,
            prompt: None,
            with_thumb: thumb,
            thumb: None,
            aspect: 16.0 / 9.0,
        });
        let _ = bar_y;
        frame(name, &m);
    }
    let mut narrow = model(AbLoop::Off);
    narrow.sync_geometry(480.0, 300.0);
    narrow.bar.apply_view(&full_view(&|_| {}));
    let snap = gtk::Snapshot::new();
    snap.append_color(
        &gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0),
        &gtk::graphene::Rect::new(0.0, 0.0, 480.0, 300.0),
    );
    let cache = RefCell::new(crate::draw::paint::Cache::new());
    draw(&Painter::new(&snap, &widget, &cache), &narrow, 480.0, 300.0);
    crate::platform::test_support::save_png(
        &snap.to_node().expect("something was drawn"),
        &format!("{dir}/bar-narrow-480x300.png"),
    );
    for (name, width) in [
        ("audio-default", theme::AUDIO_WINDOW_DEFAULT_W as f32),
        ("audio-min", theme::AUDIO_WINDOW_MIN_W as f32),
    ] {
        let (aw, ah) = (width, theme::AUDIO_CLIENT_H as f32);
        let mut m = Model {
            wanted: true,
            empty: false,
            controls_t: 1.0,
            audio: Some(AudioView {
                compact: true,
                top: 0.0,
                title: "A song title".into(),
                details: "The Artist \u{b7} The Album".into(),
                cover: None,
                panel: false,
            }),
            ..Model::default()
        };
        m.bar
            .set_bar(lanterna_core::media::profile::BarSet::Compact);
        m.sync_geometry(aw, ah);
        let mut view = full_view(&|_| {});
        view.facts.profile = MediaProfile::for_kind(MediaKind::Audio);
        m.bar.apply_view(&view);
        m.bar.set_volume_expand(1.0);
        let snap = gtk::Snapshot::new();
        snap.append_color(
            &gtk::gdk::RGBA::new(0.12, 0.12, 0.14, 1.0),
            &gtk::graphene::Rect::new(0.0, 0.0, aw, ah),
        );
        let cache = RefCell::new(crate::draw::paint::Cache::new());
        draw(&Painter::new(&snap, &widget, &cache), &m, aw, ah);
        crate::platform::test_support::save_png(
            &snap.to_node().expect("something was drawn"),
            &format!("{dir}/{name}-{}x{}.png", aw as i32, ah as i32),
        );
    }
    frame("ab-point", &model(AbLoop::Point(120.0)));
    frame("ab-range", &model(AbLoop::Range(120.0, 300.0)));
    // The indicator of the automatic translation, with and without the controls.
    for (name, t) in [("controls", 1.0), ("no-controls", 0.0)] {
        let mut m = model(AbLoop::Off);
        m.controls_t = t;
        m.set_working(Some(crate::i18n::text(Key::TranslateWorking)));
        // The fade-in is over a moment later.
        std::thread::sleep(theme::WORKING_FADE + std::time::Duration::from_millis(30));
        m.tick_working();
        frame(&format!("working-{name}"), &m);
    }
    // The longest notices, the Insta360 ones, in the languages where they are longest.
    for lang in [Lang::En, Lang::De, Lang::Ru] {
        crate::i18n::set_language(lang);
        for (name, key) in [
            ("preview", Key::OsdInsta360Preview),
            ("missing-twin", Key::OsdInsta360MissingTwin),
        ] {
            let mut m = model(AbLoop::Off);
            m.osd_text =
                crate::i18n::text_with(key, &[("file", "VID_20250901_103740_10_015.insv")]);
            m.osd_alpha = 1.0;
            m.osd_severity = Severity::Warning;
            frame(&format!("osd-insta360-{name}-{}", lang.code()), &m);
        }
    }
    crate::i18n::set_language(Lang::En);
    // One notice of each severity, and the icons four times larger.
    for (name, severity, key) in [
        ("info", Severity::Info, Key::ScreenshotSaved),
        ("warning", Severity::Warning, Key::OsdInsta360MissingLens),
        ("error", Severity::Error, Key::ErrorOpen),
    ] {
        let mut m = model(AbLoop::Off);
        m.osd_text = crate::i18n::text(key).to_owned();
        m.osd_alpha = 1.0;
        m.osd_severity = severity;
        frame(&format!("osd-{name}"), &m);
    }
    let zoomed = |name: &str, size: f32, scale: f32, paint: &dyn Fn(&Painter)| {
        let snap = gtk::Snapshot::new();
        snap.scale(scale, scale);
        snap.append_color(
            &gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0),
            &gtk::graphene::Rect::new(0.0, 0.0, size, size),
        );
        let cache = RefCell::new(crate::draw::paint::Cache::new());
        paint(&Painter::new(&snap, &widget, &cache));
        let node = snap.to_node().expect("something was drawn");
        crate::platform::test_support::save_png(&node, &format!("{dir}/{name}.png"));
    };
    zoomed("notice-icons-x4", 40.0, 4.0, &|p| {
        let icon = theme::OSD_ICON;
        p.fill_rrect(Rect::new(0.0, 0.0, 40.0, 20.0), 0.0, theme::FLOATING_GLASS);
        notice::draw_icon(p, Severity::Warning, Rect::new(3.0, 3.0, icon, icon));
        notice::draw_icon(p, Severity::Error, Rect::new(23.0, 3.0, icon, icon));
    });
    // The orientation sphere at rest, turned (yaw, pitch, roll) and under the pointer.
    let d = theme::ORIENT_SIZE;
    for (name, yaw, pitch, roll, hot) in [
        ("front", 0.0, 0.0, 0.0, false),
        ("turned", 60.0, 25.0, 10.0, false),
        ("back-hot", 180.0, -30.0, 0.0, true),
    ] {
        let view = ViewState {
            yaw,
            pitch,
            roll,
            fov: 100.0,
        };
        zoomed(&format!("orient-{name}-x4"), d, 4.0, &|p| {
            let r = Rect::new(0.0, 0.0, d, d);
            p.glass(r, d / 2.0, theme::GLASS);
            orient_sphere::draw(p, r, view, hot);
        });
    }
    let mut m = model(AbLoop::Off);
    m.orient = Some(ViewState {
        yaw: 60.0,
        pitch: 25.0,
        roll: 10.0,
        fov: 100.0,
    });
    frame("orient", &m);
    let mut m = model(AbLoop::Range(120.0, 300.0));
    let names = [
        "Holiday in Lisbon.mp4",
        "Trailer (final cut).mkv",
        "A very long file name that does not fit the width of the playlist panel.mp4",
        "Concert 2024 - part 1.webm",
        "Concert 2024 - part 2.webm",
        "Interview.mov",
        "Rotated phone clip.mp4",
        "Sunset timelapse.mp4",
        "Tutorial 01.mp4",
        "Tutorial 02.mp4",
        "Tutorial 03.mp4",
        "Tutorial 04.mp4",
    ];
    let at = layout::panel_rect(w, h, m.panel_top, theme::SETTINGS_W);
    let mut panel = PlaylistPanel::new(
        at.w,
        at.h,
        names
            .iter()
            .map(|n| std::path::PathBuf::from(format!("/media/{n}")))
            .collect(),
        2,
    );
    panel.hot = Some(crate::panels::playlist::Part::File(5));
    panel.focus_part(crate::panels::playlist::Part::File(3));
    m.panel = Some(Panel::Playlist(panel));
    m.panel_open = true;
    m.panel_t = 1.0;
    m.sync_geometry(w, h);
    frame("playlist", &m);

    let mut panel =
        crate::panels::convert::tests::test_panel(lanterna_core::convert::Phase::Choosing, at.h);
    panel.focus_part(crate::panels::convert::Part::Convert);
    m.panel = Some(Panel::Convert(Box::new(panel)));
    m.sync_geometry(w, h);
    frame("convert", &m);

    // The gear panel above the bar: the root with the audio and chapter rows, a long page that
    // scrolls, and a page with the keyboard ring.
    use crate::menus::{MenuFacts, MenuState, TrackItem};
    use crate::panels::gear::{GearPage, gear_panel};
    let track = |id: i64, label: &str| TrackItem {
        id,
        label: label.into(),
    };
    let state = MenuState {
        facts: MenuFacts {
            has_media: true,
            ..MenuFacts::default()
        },
        audio: vec![track(1, "English"), track(2, "Italiano (Dolby Digital)")],
        audio_current: Some(2),
        subtitles: (1..=14)
            .map(|i| track(10 + i, &format!("Subtitle {i}")))
            .collect(),
        subtitle_current: Some(12),
        speed: 1.25,
        chapters: vec![
            crate::menus::ChapterItem {
                title: "Chapter 01".into(),
                start: 0.0,
            },
            crate::menus::ChapterItem {
                title: "Opening titles".into(),
                start: 200.0,
            },
            crate::menus::ChapterItem {
                title: "Finale".into(),
                start: 400.0,
            },
        ],
        chapter_current: Some(1),
        ..MenuState::default()
    };
    let mut m = model(AbLoop::Off);
    m.bar.apply_view(&full_view(&|v| v.facts.gear_open = true));
    let mut panel = gear_panel(&state, 0.0, 1, false);
    panel.hot = Some(crate::panels::gear::Part::Item(3));
    m.panel = Some(Panel::Gear(panel));
    m.panel_open = true;
    m.panel_t = 1.0;
    m.sync_geometry(w, h);
    frame("gear-root", &m);
    let mut panel = gear_panel(&state, 0.0, 1, true);
    panel.open_subpanel(GearPage::Subtitles, &state);
    m.panel = Some(Panel::Gear(panel));
    m.sync_geometry(w, h);
    if let Some(Panel::Gear(g)) = m.panel.as_mut() {
        g.scroll_by(120.0);
    }
    frame("gear-subtitles", &m);
}

#[test]
fn the_working_indicator_sits_above_the_subtitles_and_only_in_a_full_window() {
    let mut m = Model {
        wanted: true,
        empty: false,
        ..Model::default()
    };
    let (w, h) = (1280.0, 720.0);
    let area = m.working_area(w, h).expect("room in a normal window");
    assert_eq!(area.h, theme::WORKING_H);
    assert!(area.bottom() < h - theme::WORKING_SUBTITLE_CLEARANCE);
    // Raising the controls moves it up above the bar.
    m.controls_t = 1.0;
    assert!(m.working_area(w, h).unwrap().y < area.y);
    // Not in the small window, nor in a window too low or too narrow.
    assert!(m.working_area(w, 200.0).is_none());
    assert!(m.working_area(150.0, h).is_none());
    m.pip = true;
    assert!(m.working_area(w, h).is_none());
    m.pip = false;
    m.wanted = false;
    assert!(m.working_area(w, h).is_none());
}

#[test]
fn a_tooltip_of_a_button_above_the_bar_sits_above_that_button() {
    let (w, h) = (1280.0_f32, 720.0_f32);
    let mut m = Model {
        wanted: true,
        controls_t: 1.0,
        ..Model::default()
    };
    m.sync_geometry(w, h);
    let prompt = crate::series::prompts::Prompt::skip(
        lanterna_core::media::chapters::ChapterKind::Intro,
        "Skip intro",
        None,
    );
    m.bar.set_prompt(WidgetId::Skip, Some(prompt));
    let bar = m.bar_rect(w, h).y;
    assert_eq!(m.tooltip_above_y(w, h, None), bar);
    let button = m.bar.widget(WidgetId::Skip).expect("skip").rect.y;
    assert!(button < 0.0, "the button is above the bar");
    assert_eq!(m.tooltip_above_y(w, h, Some(WidgetId::Skip)), bar + button);
    // With the bar hidden the button has slid with it, and so does its tooltip.
    m.controls_t = 0.0;
    assert_eq!(
        m.tooltip_above_y(w, h, Some(WidgetId::Skip)),
        bar + theme::BAR_SLIDE + button
    );
}

/// The window is still as tall as it was with the panel when the panel closes: the compact bar must
/// keep the button that closed it, which has the keyboard.
#[test]
fn a_tall_window_leaves_the_compact_player_as_it_is() {
    let (w, h) = (
        theme::AUDIO_WINDOW_DEFAULT_W as f32,
        theme::AUDIO_CLIENT_H as f32,
    );
    let mut m = Model {
        wanted: true,
        empty: false,
        controls_t: 1.0,
        audio: Some(AudioView {
            compact: true,
            top: 47.0,
            title: "A song title".into(),
            details: String::new(),
            cover: None,
            panel: false,
        }),
        ..Model::default()
    };
    m.bar
        .set_bar(lanterna_core::media::profile::BarSet::Compact);
    m.bar.apply_view(&BarView {
        facts: BarFacts {
            has_media: true,
            has_duration: true,
            profile: MediaProfile::for_kind(MediaKind::Audio),
            ..BarFacts::default()
        },
        duration: 600.0,
        ..BarView::default()
    });
    m.sync_geometry(w, 47.0 + h);
    let bar = m.bar_rect(w, 47.0 + h);
    assert!(m.bar.focus_order().contains(&WidgetId::Transcript));
    m.sync_geometry(w, 47.0 + h + 320.0);
    assert_eq!(m.bar_rect(w, 47.0 + h + 320.0), bar);
    assert!(m.bar.focus_order().contains(&WidgetId::Transcript));
}
