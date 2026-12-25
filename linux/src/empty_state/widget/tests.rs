use super::*;

#[test]
fn the_block_is_centred_and_the_lantern_full_size_in_a_tall_window() {
    let l = layout(1280.0, 720.0);
    assert_eq!(l.lantern_scale, 1.0);
    assert_eq!(l.lantern, (528.0, 200.0));
    assert_eq!(l.button.x, 1280.0 / 2.0 - 77.0);
    assert_eq!(l.button.y, 200.0 + 236.0);
}

#[test]
fn the_lantern_shrinks_but_not_below_55_percent_in_a_short_window() {
    let l = layout(480.0, 270.0);
    assert!((l.lantern_scale - 0.55).abs() < 0.01, "{}", l.lantern_scale);
    assert!(layout(480.0, 100.0).lantern_scale >= 0.55);
    assert!(l.button.bottom() <= 270.0);
}

#[test]
fn the_message_sits_above_the_lantern() {
    assert_eq!(osd_top(720.0, false, 0), theme::OSD_TOP);
    assert_eq!(osd_top(720.0, true, 0), layer::OSD_TOP_UNDER_HEADER);
    assert_eq!(osd_top(270.0, true, 0), 6.0);
}

#[test]
fn the_message_sits_above_the_title_when_rows_take_the_lantern_place() {
    // Five rows and the small lantern are 527 dip tall: in 800 dip the block starts at 137.
    assert_eq!(osd_top(800.0, false, 5), theme::OSD_TOP);
    assert_eq!(osd_top(330.0, true, 3), 6.0);
}

#[test]
fn the_plain_screen_returns_when_no_row_fits() {
    assert_eq!(visible_rows((683.0, 120.0), 5), 0);
    assert!(recent_layout(683.0, 120.0, 0).is_none());
}

#[test]
fn the_rows_block_is_centred_in_order_and_inside_the_window() {
    let (w, h) = (683.0, 330.0);
    let rows = visible_rows((w, h), 5);
    let l = recent_layout(w, h, rows).expect("rows");
    assert_eq!(l.rows.len(), 2);
    // The small lantern sits at the top of the block, centred, with its art above the title.
    assert_eq!(l.lantern_scale, theme::LANTERN_COMPACT);
    assert_eq!(l.lantern.0, ((w - theme::LANTERN_SIZE) / 2.0).round());
    let art_top = l.lantern.1
        + theme::LANTERN_SIZE / 2.0
        + (theme::LANTERN_TOP - theme::LANTERN_SIZE / 2.0) * l.lantern_scale;
    assert!((art_top - l.block.y).abs() <= 0.5);
    assert!(l.block.y + lantern_slot() <= l.name.y + 0.5);
    assert_eq!(l.block.x, ((w - l.block.w) / 2.0).round());
    assert!(l.block.bottom() <= h - 16.0 + 1.0);
    // Visual order is Tab order: the button, then the rows from top to bottom, none overlapping.
    assert!(l.name.bottom() <= l.button.y);
    assert!(l.button.bottom() <= l.heading.y);
    assert!(l.heading.bottom() <= l.rows[0].y);
    for pair in l.rows.windows(2) {
        assert!(pair[0].bottom() <= pair[1].y);
    }
    assert!(
        l.rows
            .last()
            .is_some_and(|r| r.bottom() <= l.block.bottom())
    );
    assert!(
        l.rows
            .iter()
            .all(|r| r.x >= l.block.x && r.right() <= l.block.right())
    );
    // A narrow window shrinks the block instead of cutting the rows.
    let narrow = recent_layout(300.0, 330.0, 2).expect("rows");
    assert_eq!(narrow.block.w, 280.0);
    assert!(narrow.button.right() <= narrow.block.right());
}

/// Draws the start screen with five rows of Continue watching, and the settings panel with its
/// group titles, into PNG files (1280x720) in `dir`, to look at them. Called by
/// `app::tests::render_png`, which has initialised GTK.
pub(crate) fn render_png(dir: &str) {
    use crate::draw::paint::{Cache, Painter};
    use crate::input::text_of;
    use crate::panels::settings::{ModelsView, PanelKind, rows_panel, test_rows};
    use gtk::prelude::*;
    use std::cell::RefCell;

    i18n::set_language(i18n::Lang::En);
    let render = |node: gtk::gsk::RenderNode, name: &str| {
        crate::platform::test_support::save_png(&node, &format!("{dir}/{name}-1280x720.png"));
    };

    // The start screen, inside a real window so that it is laid out.
    let window = gtk::Window::new();
    window.set_default_size(1280, 720);
    let empty = Empty::new();
    window.set_child(Some(&empty));
    let names = [
        ("holiday-in-rome.mkv", 0.42),
        ("lecture 03 - graphs.mp4", 0.08),
        ("concert.webm", 0.77),
        (
            "a-very-long-name-that-has-to-be-cut-somewhere-because-it-does-not-fit.mkv",
            0.5,
        ),
        ("trailer.mov", 0.95),
    ];
    empty.set_recent(
        names
            .iter()
            .enumerate()
            .map(|(i, (name, at))| RecentEntry {
                path: PathBuf::from(format!("/media/{name}")),
                position: at * 3600.0,
                duration: 3600.0,
                opened_at: 100 - i as u64,
            })
            .collect(),
    );
    // Stand-in thumbnails: a gradient per row, 16:9.
    let images = names
        .iter()
        .enumerate()
        .map(|(i, (name, at))| {
            let (w, h) = (160usize, 90usize);
            let mut bytes = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                for x in 0..w {
                    bytes.extend([
                        (40 + x as u32 * 80 / w as u32 + i as u32 * 20) as u8,
                        (60 + y as u32 * 90 / h as u32) as u8,
                        (110 + i as u32 * 25) as u8,
                        255,
                    ]);
                }
            }
            let texture = gtk::gdk::MemoryTexture::new(
                w as i32,
                h as i32,
                gtk::gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_owned(bytes),
                w * 4,
            );
            (
                PathBuf::from(format!("/media/{name}")),
                at * 3600.0,
                texture.upcast::<gdk::Texture>(),
            )
        })
        .collect();
    empty.set_recent_images(images);
    window.present();
    let context = glib::MainContext::default();
    for _ in 0..200 {
        while context.iteration(false) {}
        if empty.width() == 1280 && empty.height() > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let snap = gtk::Snapshot::new();
    snap.append_color(
        &gtk::gdk::RGBA::new(0.08, 0.09, 0.11, 1.0),
        &gtk::graphene::Rect::new(0.0, 0.0, 1280.0, 720.0),
    );
    gtk::WidgetPaintable::new(Some(&empty)).snapshot(
        snap.upcast_ref::<gdk::Snapshot>(),
        empty.width() as f64,
        empty.height() as f64,
    );
    render(snap.to_node().expect("something was drawn"), "empty-recent");

    // The panels of rows over a stand-in for a video: the settings, further down on a computer without a graphics
    // card, and the statistics.
    use lanterna_core::panels::statistics::statistics_rows;
    use lanterna_core::speech::model_policy::{CpuInfo, GpuInfo, Hardware};
    let hardware = Hardware {
        gpu: GpuInfo::none(),
        cpu: CpuInfo {
            name: "Ryzen".into(),
            logical: 12,
            avx2: true,
            ram_total: 16 << 30,
        },
    };
    let models = ModelsView::from_hardware(Some(hardware.into()), 8 << 30, None);
    let settings = lanterna_core::Settings::default();
    let widget: gtk::Widget = gtk::DrawingArea::new().upcast();
    let at = crate::controls::layout::panel_rect(1280.0, 720.0, 47.0, theme::SETTINGS_W);
    for (name, kind, rows, scroll) in [
        (
            "settings-groups",
            PanelKind::Settings,
            test_rows(&settings, &ModelsView::unknown()),
            0.0,
        ),
        (
            "settings-models",
            PanelKind::Settings,
            test_rows(&settings, &models),
            1500.0,
        ),
        (
            "statistics",
            PanelKind::Statistics,
            statistics_rows(None, &text_of),
            0.0,
        ),
    ] {
        let mut panel = rows_panel(kind, rows, at.h, &widget);
        panel.scroll_by(scroll);
        let snap = gtk::Snapshot::new();
        snap.append_color(
            &gtk::gdk::RGBA::new(0.35, 0.45, 0.55, 1.0),
            &gtk::graphene::Rect::new(0.0, 0.0, 1280.0, 720.0),
        );
        let cache = RefCell::new(Cache::new());
        let p = Painter::new(&snap, &widget, &cache);
        p.glass(at, theme::SETTINGS_RADIUS, theme::SETTINGS_BG);
        p.translate(at.x, at.y);
        crate::panels::settings::draw::draw_settings(&p, &panel);
        render(snap.to_node().expect("something was drawn"), name);
    }
}

#[test]
fn focus_stays_on_a_row_that_is_still_shown() {
    assert_eq!(clamp_focus(0, 3), 0);
    assert_eq!(clamp_focus(2, 3), 2);
    // Row 3 had the focus, then the window shrank to two rows.
    assert_eq!(clamp_focus(3, 2), 2);
    assert_eq!(clamp_focus(3, 0), 0);
}

#[test]
fn rows_shrink_with_the_window_and_none_fitting_shows_only_the_big_lantern() {
    let mut last = 0;
    for h in (100..900).step_by(20) {
        let fit = visible_rows((683.0, h as f32), 5);
        assert!(fit >= last);
        last = fit;
        match recent_layout(683.0, h as f32, fit) {
            Some(l) => {
                assert_eq!(l.rows.len(), fit);
                // `visible_rows` keeps 16 px of the height free and the block is centred, so
                // at least 8 px stay above and below it (1 px for rounding).
                assert!(l.block.y >= 8.0 - 1.0);
                assert!(l.block.bottom() <= h as f32 - 8.0 + 1.0);
            }
            None => assert_eq!(fit, 0),
        }
    }
    assert_eq!(last, 5);
}

#[test]
fn a_thumbnail_covers_its_frame_centred_without_distortion() {
    let frame = Rect::new(10.0, 20.0, 160.0, 90.0);
    let near = |r: Rect, x: f32, y: f32, w: f32, h: f32| {
        [(r.x, x), (r.y, y), (r.w, w), (r.h, h)]
            .iter()
            .all(|(a, b)| (a - b).abs() < 0.01)
    };
    // Square: as wide as the frame, cropped top and bottom.
    assert!(near(fill(frame, 100.0, 100.0), 10.0, -15.0, 160.0, 160.0));
    // Wider than the frame: as tall as the frame, cropped left and right.
    assert!(near(fill(frame, 200.0, 50.0), -90.0, 20.0, 360.0, 90.0));
    // The same proportions: the frame itself.
    assert!(near(fill(frame, 1920.0, 1080.0), 10.0, 20.0, 160.0, 90.0));
}

#[test]
fn convert_stands_beside_the_button_only_when_offered() {
    let l = layout(1280.0, 720.0);
    assert_eq!(
        split_buttons(l.button, 416.0, theme::EMPTY_W, false),
        (l.button, None)
    );
    let (open, convert) = split_buttons(l.button, 416.0, theme::EMPTY_W, true);
    let convert = convert.expect("offered");
    assert_eq!((open.w, convert.w), (l.button.w, l.button.w));
    assert!(open.right() < convert.x);
    assert_eq!((open.y, convert.y), (l.button.y, l.button.y));
    // A narrow block shrinks both.
    let (open, convert) = split_buttons(l.button, 0.0, 200.0, true);
    assert!(open.x >= 0.0 && convert.expect("offered").right() <= 200.0);
}

#[test]
fn the_focus_goes_from_the_buttons_to_the_rows() {
    assert_eq!(parts(2, true), 4);
    assert_eq!(part_of(0, true), Part::Button);
    assert_eq!(part_of(1, true), Part::Convert);
    assert_eq!(part_of(2, true), Part::Row(0));
    assert_eq!(part_of(1, false), Part::Row(0));
}
