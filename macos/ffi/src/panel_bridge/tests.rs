use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, Weak};

use lanterna_core::engine::player::PlaybackStatistics;

use super::*;
use crate::address::{InfoField, InfoValue};
use crate::speech_ctl::ModelAvailability;
use crate::strings::{Lang, set_language};

/// A host that measures every text one line high, and only while it is allowed to: a panel that asks for a measure
/// anywhere else fails the test.
#[derive(Default)]
struct Measure {
    allowed: AtomicBool,
    calls: AtomicUsize,
    /// Whether the panel was locked at the last call.
    locked: AtomicBool,
    bridge: Mutex<Weak<PanelBridge>>,
}

impl PanelHost for Measure {
    fn note_height(&self, _text: String, _width: f64) -> f64 {
        assert!(
            self.allowed.load(Ordering::SeqCst),
            "measured outside a call that brings texts"
        );
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(bridge) = self.bridge.lock().unwrap().upgrade() {
            self.locked
                .store(bridge.panel.try_lock().is_err(), Ordering::SeqCst);
        }
        16.0
    }
}

impl Measure {
    fn allowing<R>(&self, act: impl FnOnce() -> R) -> R {
        self.allowed.store(true, Ordering::SeqCst);
        let result = act();
        self.allowed.store(false, Ordering::SeqCst);
        result
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

fn mac(chip: &str, light: ModelAvailability, accurate: ModelAvailability) -> HardwareState {
    HardwareState {
        chip: chip.into(),
        memory_gb: 16,
        has_gpu: !chip.is_empty(),
        light,
        accurate,
        accurate_may_slow_down: false,
        speech_accurate_fits: !chip.is_empty(),
    }
}

fn apple() -> HardwareState {
    mac(
        "Apple M2 Pro",
        ModelAvailability::Available,
        ModelAvailability::Available,
    )
}

fn settings() -> Settings {
    lanterna_core::Settings {
        audio_languages: vec!["it".into()],
        ..Default::default()
    }
    .into()
}

/// A settings panel `height` points tall, and the host it measures with.
fn settings_panel(height: f64) -> (Arc<PanelBridge>, Arc<Measure>) {
    set_language(Lang::En);
    let host = Arc::new(Measure::default());
    let bridge =
        host.allowing(|| PanelBridge::settings(settings(), apple(), 0, height, host.clone()));
    *host.bridge.lock().unwrap() = Arc::downgrade(&bridge);
    (bridge, host)
}

fn reading() -> Arc<StatisticsReading> {
    StatisticsReading::new(PlaybackStatistics {
        source: "/v/a.mkv".into(),
        container: Some("matroska".into()),
        video_codec: Some("h264".into()),
        audio_codec: None,
        resolution: Some((1920, 1080)),
        fps: Some(23.976),
        hdr: None,
        transfer: None,
        dolby_vision: None,
        dolby_vision_profile: None,
        video_bitrate: None,
        audio_bitrate: None,
        hardware_decoder: Some("videotoolbox".into()),
        decoder_dropped_frames: None,
        output_dropped_frames: None,
        av_sync_seconds: None,
        audio_output: None,
    })
}

fn facts(rows: &[(InfoField, &str)]) -> Vec<InfoRow> {
    rows.iter()
        .map(|(field, text)| InfoRow {
            field: *field,
            value: InfoValue::Text {
                text: (*text).into(),
            },
        })
        .collect()
}

fn item<'a>(scene: &'a PanelScene, name: &str) -> &'a PanelItem {
    scene
        .items
        .iter()
        .find(|i| i.name == name)
        .unwrap_or_else(|| panic!("no item named {name}"))
}

fn first_number(row: RowId) -> i32 {
    (row as i32 + 1) * 64
}

fn by_number(scene: &PanelScene, id: i32) -> &PanelItem {
    scene.items.iter().find(|i| i.id == id).expect("the item")
}

fn centre(item: &PanelItem) -> (f64, f64) {
    (
        item.rect.x + item.rect.width / 2.0,
        item.rect.y + item.rect.height / 2.0,
    )
}

/// Clicks the middle of the item with this number.
fn click(bridge: &PanelBridge, id: i32) -> PanelOutcome {
    let (x, y) = centre(by_number(&bridge.scene(), id));
    bridge.pointer_down(x, y);
    bridge.pointer_up(x, y)
}

// The scene.

#[test]
fn every_item_has_a_number_of_its_own_and_the_scene_has_the_title_and_the_close_button_first() {
    let (bridge, _) = settings_panel(900.0);
    let scene = bridge.scene();
    let mut ids: Vec<_> = scene.items.iter().map(|i| i.id).collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count);
    assert_eq!(scene.title, "Settings");
    assert!(matches!(
        scene.items[0].kind,
        PanelItemKind::Text {
            style: PanelTextStyle::Title,
            ..
        }
    ));
    assert_eq!(scene.items[1].kind, PanelItemKind::Close);
    assert_eq!(scene.items[1].name, "Close settings");
    assert_eq!(scene.items[1].role, Some(PanelRole::Button));
    assert!(!scene.items[1].scrolls);
    assert!(
        scene
            .items
            .iter()
            .all(|i| i.name.is_empty() || !i.name.contains('_'))
    );
}

#[test]
fn a_row_keeps_its_numbers_when_the_rows_around_it_change() {
    let (bridge, host) = settings_panel(900.0);
    let before = bridge.scene();
    let toggle = first_number(RowId::RememberRecent) + 5;
    assert!(matches!(
        by_number(&before, toggle).kind,
        PanelItemKind::Toggle { on: true, .. }
    ));
    let changed = Settings {
        remember_recent: false,
        ..settings()
    };
    host.allowing(|| bridge.set_settings(changed, apple(), 0));
    assert!(matches!(
        by_number(&bridge.scene(), toggle).kind,
        PanelItemKind::Toggle { on: false, .. }
    ));
}

#[test]
fn the_groups_have_a_heading_and_the_rows_scroll_under_the_header() {
    let (bridge, _) = settings_panel(900.0);
    let scene = bridge.scene();
    let headings: Vec<_> = scene
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            PanelItemKind::Text {
                text,
                style: PanelTextStyle::Heading,
            } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(headings, ["Playback", "Audio", "Subtitles", "Window"]);
    assert_eq!(scene.viewport.y, 76.0);
    assert!(scene.items.iter().filter(|i| i.scrolls).count() > 40);
    let footnote = scene.items.last().expect("an item");
    assert!(matches!(
        &footnote.kind,
        PanelItemKind::Text {
            style: PanelTextStyle::Note,
            ..
        }
    ));
    assert_eq!(footnote.role, Some(PanelRole::Text));
}

#[test]
fn a_stepper_reads_as_the_previous_arrow_the_value_and_the_next_arrow() {
    let (bridge, _) = settings_panel(900.0);
    let scene = bridge.scene();
    let first = first_number(RowId::AudioLanguage);
    let (previous, value, next) = (
        by_number(&scene, first + 7),
        by_number(&scene, first + 8),
        by_number(&scene, first + 9),
    );
    assert_eq!(previous.name, "Preferred audio language, Previous value");
    assert_eq!(next.name, "Preferred audio language, Next value");
    assert_eq!((previous.rect.width, next.rect.width), (40.0, 40.0));
    assert_eq!(previous.role, Some(PanelRole::Button));
    assert_eq!(value.role, Some(PanelRole::Text));
    assert_eq!(value.name, "Preferred audio language");
    assert_eq!(value.value, "Italian");
    assert_eq!(value.rect.x, previous.rect.x + 40.0);
    assert_eq!(next.rect.x, value.rect.x + value.rect.width);
    let at = |id| scene.items.iter().position(|i| i.id == id).expect("there");
    assert!(at(previous.id) < at(value.id) && at(value.id) < at(next.id));
}

#[test]
fn a_segment_that_cannot_be_chosen_is_listed_dimmed_and_takes_no_pointer() {
    set_language(Lang::En);
    let host = Arc::new(Measure::default());
    let intel = mac(
        "",
        ModelAvailability::NoAppleChip,
        ModelAvailability::NoAppleChip,
    );
    let bridge =
        host.allowing(|| PanelBridge::settings(settings(), intel, 0, 2000.0, host.clone()));
    let first = first_number(RowId::TranslationModel);
    let scene = bridge.scene();
    let light = by_number(&scene, first + 16 + 1);
    assert!(!light.enabled && light.role == Some(PanelRole::Radio));
    assert_eq!(light.name, "Translation model, Light");
    let automatic = by_number(&scene, first + 16);
    assert!(automatic.enabled);
    let (x, y) = centre(light);
    bridge.pointer_down(x, y);
    assert_eq!(bridge.pointer_up(x, y), PanelOutcome::None);
    assert!(
        !bridge.pointer_move(x, y, true),
        "nothing lights under the pointer"
    );
    assert!(bridge.scene().items.iter().all(|i| !i.hovered));
    assert_eq!(bridge.press(light.id), PanelOutcome::None);
}

#[test]
fn a_hinted_switch_holds_its_pill_beside_the_label() {
    let (bridge, _) = settings_panel(2000.0);
    let scene = bridge.scene();
    let first = first_number(RowId::TranslateAuto);
    let toggle = by_number(&scene, first + 5);
    let PanelItemKind::Toggle { pill, .. } = &toggle.kind else {
        panic!("{toggle:?}")
    };
    let label = by_number(&scene, first + 1);
    let (_, label_middle) = centre(label);
    assert_eq!(pill.y + pill.height / 2.0, label_middle);
    assert_eq!(pill.x + pill.width, toggle.rect.x + toggle.rect.width);
    let hint = by_number(&scene, first + 2);
    assert_eq!(hint.rect.y, label.rect.y + label.rect.height + 4.0);
    assert_eq!(toggle.role, Some(PanelRole::CheckBox));
}

#[test]
fn a_row_that_only_informs_is_wrapped_text_without_a_box_and_is_read_last_with_its_whole_value() {
    set_language(Lang::En);
    let host = Arc::new(Measure::default());
    let name = "a-very-long-file-name-".repeat(8) + ".jpg";
    let bridge = host.allowing(|| {
        PanelBridge::image_info(
            facts(&[(InfoField::FileName, &name), (InfoField::Format, "JPEG")]),
            800.0,
            host.clone(),
        )
    });
    let scene = bridge.scene();
    assert_eq!(scene.title, "Information");
    assert!(scene.items.iter().all(|i| i.kind != PanelItemKind::Field));
    let row = item(&scene, "Name");
    assert_eq!(
        (row.value.as_str(), row.role),
        (name.as_str(), Some(PanelRole::Text))
    );
    assert!(
        matches!(&row.kind, PanelItemKind::Text { style: PanelTextStyle::Note, text } if *text == name)
    );
    let order: Vec<_> = scene
        .items
        .iter()
        .filter(|i| i.role.is_some())
        .map(|i| i.name.as_str())
        .collect();
    assert_eq!(order, ["Close settings", "Name", "Format"]);
    // The keyboard has only the close button to go to.
    assert_eq!(bridge.key(PanelKeyInput::Activate), PanelOutcome::Close);
    assert_eq!(
        bridge.key(PanelKeyInput::Tab { backwards: false }),
        PanelOutcome::None
    );
    assert!(bridge.scene().items[1].focused);
}

// The pointer.

#[test]
fn a_click_ends_on_the_part_it_began_on_and_nowhere_else() {
    let (bridge, _) = settings_panel(2000.0);
    let first = first_number(RowId::SeekStep);
    let scene = bridge.scene();
    let ten = by_number(&scene, first + 16 + 1);
    let (x, y) = centre(ten);
    bridge.pointer_down(x, y);
    assert!(
        bridge
            .scene()
            .items
            .iter()
            .any(|i| i.id == ten.id && i.pressed)
    );
    let elsewhere = centre(by_number(&scene, first + 16));
    assert_eq!(
        bridge.pointer_up(elsewhere.0, elsewhere.1),
        PanelOutcome::None
    );
    assert!(bridge.scene().items.iter().all(|i| !i.pressed));
    bridge.pointer_down(x, y);
    assert_eq!(
        bridge.pointer_up(x, y),
        PanelOutcome::Changed {
            row: RowId::SeekStep,
            index: 1
        }
    );
    assert_eq!(
        bridge.pointer_up(x, y),
        PanelOutcome::None,
        "there is nothing held any more"
    );
}

#[test]
fn the_pointer_lights_what_it_is_over_and_says_so_only_when_that_changed() {
    let (bridge, _) = settings_panel(2000.0);
    let scene = bridge.scene();
    let close = by_number(&scene, 2);
    let (x, y) = centre(close);
    assert!(bridge.pointer_move(x, y, true));
    assert!(!bridge.pointer_move(x + 1.0, y, true));
    assert!(
        bridge
            .scene()
            .items
            .iter()
            .any(|i| i.id == close.id && i.hovered)
    );
    // A button held down on another part lights only that part.
    let seek = centre(by_number(&scene, first_number(RowId::SeekStep) + 16));
    bridge.pointer_down(seek.0, seek.1);
    bridge.pointer_move(x, y, true);
    assert!(bridge.scene().items.iter().all(|i| !i.hovered));
    assert!(bridge.pointer_move(seek.0, seek.1, true));
    assert!(bridge.pointer_move(seek.0, seek.1, false));
}

#[test]
fn the_wheel_scrolls_when_the_rows_do_not_fit_and_keeps_the_part_under_the_pointer_lit() {
    let (tall, _) = settings_panel(2400.0);
    tall.wheel(10.0, 100.0, 50.0);
    assert_eq!(tall.scene().scroll, 0.0, "everything fits");
    let (bridge, _) = settings_panel(400.0);
    let before = bridge.scene();
    assert!(before.max_scroll > 0.0);
    bridge.wheel(20.0, 20.0, 60.0);
    let after = bridge.scene();
    assert_eq!(after.scroll, 60.0);
    let seek = first_number(RowId::SeekStep) + 16;
    assert_eq!(
        by_number(&after, seek).rect.y,
        by_number(&before, seek).rect.y - 60.0
    );
    // Rows under the header take no pointer.
    assert!(
        after
            .items
            .iter()
            .filter(|i| i.scrolls)
            .all(|i| i.visible.is_none_or(|v| v.y >= after.viewport.y))
    );
    bridge.wheel(0.0, 0.0, 100_000.0);
    assert_eq!(bridge.scene().scroll, before.max_scroll);
}

// The keyboard.

#[test]
fn the_keyboard_walks_through_the_rows_and_shows_its_ring_only_after_a_key() {
    let (bridge, _) = settings_panel(2000.0);
    assert!(!bridge.scene().focus_visible);
    let ring = |bridge: &PanelBridge| -> Option<i32> {
        bridge
            .scene()
            .items
            .iter()
            .find(|i| i.focused)
            .map(|i| i.id)
    };
    assert_eq!(
        ring(&bridge),
        Some(first_number(RowId::RememberPosition) + 5)
    );
    assert_eq!(bridge.key(PanelKeyInput::Down), PanelOutcome::None);
    assert!(bridge.scene().focus_visible);
    assert_eq!(ring(&bridge), Some(first_number(RowId::RememberRecent) + 5));
    bridge.key(PanelKeyInput::Tab { backwards: true });
    bridge.key(PanelKeyInput::Tab { backwards: true });
    assert_eq!(ring(&bridge), Some(2), "the close button");
    assert_eq!(bridge.key(PanelKeyInput::Activate), PanelOutcome::Close);
    // The mouse hides the ring again.
    click(&bridge, first_number(RowId::SeekStep) + 16 + 1);
    assert!(!bridge.scene().focus_visible);
}

#[test]
fn the_arrows_change_the_value_of_the_row_with_the_keyboard() {
    let (bridge, _) = settings_panel(2000.0);
    click(&bridge, first_number(RowId::VolumeStep) + 16 + 1);
    assert_eq!(
        bridge.key(PanelKeyInput::Left),
        PanelOutcome::Changed {
            row: RowId::VolumeStep,
            index: 0
        }
    );
    assert_eq!(bridge.key(PanelKeyInput::Left), PanelOutcome::None);
    assert_eq!(
        bridge.key(PanelKeyInput::Right),
        PanelOutcome::Changed {
            row: RowId::VolumeStep,
            index: 1
        }
    );
}

#[test]
fn page_keys_scroll_the_rows_and_leave_the_focus_where_it_is() {
    let (bridge, _) = settings_panel(400.0);
    let focused = |bridge: &PanelBridge| {
        bridge
            .scene()
            .items
            .iter()
            .find(|i| i.focused)
            .map(|i| i.id)
    };
    let at = focused(&bridge);
    assert_eq!(bridge.key(PanelKeyInput::PageDown), PanelOutcome::None);
    let page = bridge.scene().scroll;
    assert!(page > 0.0);
    bridge.key(PanelKeyInput::End);
    let end = bridge.scene();
    assert_eq!(end.scroll, end.max_scroll);
    bridge.key(PanelKeyInput::PageUp);
    assert!(bridge.scene().scroll < end.max_scroll);
    bridge.key(PanelKeyInput::Home);
    assert_eq!(bridge.scene().scroll, 0.0);
    assert_eq!(focused(&bridge), at);
}

#[test]
fn focusing_a_row_below_the_window_scrolls_it_into_view() {
    let (bridge, _) = settings_panel(300.0);
    for _ in 0..6 {
        bridge.key(PanelKeyInput::Down);
    }
    let scene = bridge.scene();
    let field = scene
        .items
        .iter()
        .rfind(|i| i.focused)
        .expect("a row has the focus");
    assert!(
        field.rect.y >= 76.0 && field.rect.y + field.rect.height <= 300.0,
        "{field:?}"
    );
}

// VoiceOver.

#[test]
fn voiceover_presses_what_a_click_would_and_nothing_else() {
    let (bridge, _) = settings_panel(2000.0);
    let toggle = first_number(RowId::HardwareDecoding) + 5;
    assert_eq!(
        bridge.press(toggle),
        PanelOutcome::Changed {
            row: RowId::HardwareDecoding,
            index: 0
        }
    );
    assert_eq!(bridge.press(2), PanelOutcome::Close);
    let next = first_number(RowId::AudioLanguage) + 9;
    assert_eq!(
        bridge.press(next),
        PanelOutcome::Changed {
            row: RowId::AudioLanguage,
            index: 1
        }
    );
    assert_eq!(
        bridge.press(first_number(RowId::AudioLanguage) + 8),
        PanelOutcome::None,
        "text"
    );
    assert_eq!(bridge.press(-5), PanelOutcome::None);
}

// New rows.

#[test]
fn new_rows_keep_the_scroll_and_the_row_the_keyboard_is_on_and_show_the_new_value() {
    let (bridge, host) = settings_panel(400.0);
    bridge.wheel(0.0, 0.0, 200.0);
    for _ in 0..2 {
        bridge.key(PanelKeyInput::Down);
    }
    let was = bridge.scene();
    let focused = was.items.iter().find(|i| i.focused).expect("focus").id;
    let changed = Settings {
        seek_step_secs: 10,
        ..settings()
    };
    host.allowing(|| bridge.set_settings(changed, apple(), 0));
    let now = bridge.scene();
    assert_eq!(now.scroll, was.scroll);
    assert_eq!(
        now.items.iter().find(|i| i.focused).map(|i| i.id),
        Some(focused)
    );
    let seek = by_number(&now, first_number(RowId::SeekStep) + 16 + 1);
    assert!(matches!(
        seek.kind,
        PanelItemKind::Segment { selected: true, .. }
    ));
}

#[test]
fn rows_that_are_the_same_are_not_measured_again() {
    let (bridge, host) = settings_panel(900.0);
    let before = host.calls();
    host.allowing(|| bridge.set_settings(settings(), apple(), 0));
    assert_eq!(host.calls(), before);
    assert_eq!(bridge.scene(), bridge.scene());
}

#[test]
fn a_call_for_another_kind_of_panel_changes_nothing() {
    let (bridge, host) = settings_panel(900.0);
    let before = bridge.scene();
    host.allowing(|| {
        bridge.set_statistics(Some(reading()));
        bridge.set_image_info(facts(&[(InfoField::Format, "PNG")]));
        bridge.set_remote("http://x/".into(), "abc".into(), None, vec![]);
    });
    assert_eq!(bridge.scene(), before);
    assert_eq!(bridge.statistics_report(), bridge.statistics_report());
}

// The statistics.

#[test]
fn the_statistics_start_as_dashes_and_the_copy_button_waits_for_a_reading() {
    set_language(Lang::En);
    let host = Arc::new(Measure::default());
    let bridge = host.allowing(|| PanelBridge::statistics(900.0, host.clone()));
    let scene = bridge.scene();
    assert_eq!(scene.title, "Statistics");
    let copy = by_number(&scene, first_number(RowId::StatisticsCopy) + 6);
    assert!(!copy.enabled);
    assert!(
        scene
            .items
            .iter()
            .all(|i| i.kind != PanelItemKind::Field || i.focused)
    );
    let dashes = scene
        .items
        .iter()
        .filter(|i| matches!(&i.kind, PanelItemKind::Text { text, style: PanelTextStyle::Note } if text == "\u{2014}"))
        .count();
    assert_eq!(dashes, 14);
    assert_eq!(
        bridge.key(PanelKeyInput::Activate),
        PanelOutcome::None,
        "nothing to copy yet"
    );
    assert_eq!(bridge.press(copy.id), PanelOutcome::None);
    host.allowing(|| bridge.set_statistics(Some(reading())));
    let copy = by_number(&bridge.scene(), copy.id).clone();
    assert!(copy.enabled);
    assert_eq!(
        bridge.key(PanelKeyInput::Activate),
        PanelOutcome::Changed {
            row: RowId::StatisticsCopy,
            index: 1
        }
    );
    assert_eq!(copy.name, "Playback report, Copy");
}

#[test]
fn the_report_is_the_title_and_a_line_for_each_reading_but_not_the_button() {
    set_language(Lang::En);
    let host = Arc::new(Measure::default());
    let bridge = host.allowing(|| PanelBridge::statistics(900.0, host.clone()));
    host.allowing(|| bridge.set_statistics(Some(reading())));
    let report = bridge.statistics_report();
    let lines: Vec<_> = report.lines().collect();
    assert_eq!(lines[0], "Statistics");
    assert_eq!(lines.len(), 15);
    assert!(
        lines.contains(&"Decoder: videotoolbox")
            || lines.iter().any(|l| l.ends_with("videotoolbox")),
        "{report}"
    );
    assert!(!report.contains("Copy:"));
    assert!(report.ends_with('\n'));
    assert_eq!(reading().source(), "/v/a.mkv");
}

#[test]
fn a_reading_that_goes_keeps_the_scroll() {
    set_language(Lang::En);
    let host = Arc::new(Measure::default());
    let bridge = host.allowing(|| PanelBridge::statistics(300.0, host.clone()));
    bridge.wheel(0.0, 0.0, 10_000.0);
    let scrolled = bridge.scene();
    assert!(scrolled.scroll > 0.0 && scrolled.scroll == scrolled.max_scroll);
    host.allowing(|| bridge.set_statistics(Some(reading())));
    host.allowing(|| bridge.set_statistics(None));
    assert_eq!(bridge.scene().scroll, scrolled.scroll);
    assert!(
        scrolled.items.iter().all(|i| !matches!(
            &i.kind,
            PanelItemKind::Text { text, .. } if text.contains("footnote")
        )),
        "the statistics have no footnote"
    );
}

// The phone remote.

fn remote_panel(qr: Option<PhoneQr>, clients: &[&str]) -> (Arc<PanelBridge>, Arc<Measure>) {
    set_language(Lang::En);
    let host = Arc::new(Measure::default());
    let clients = clients.iter().map(|c| (*c).to_owned()).collect();
    let bridge = host.allowing(|| {
        PanelBridge::remote(
            "http://192.168.1.5:4000/r/abc/".into(),
            "abc".into(),
            qr,
            clients,
            800.0,
            host.clone(),
        )
    });
    *host.bridge.lock().unwrap() = Arc::downgrade(&bridge);
    (bridge, host)
}

fn picture() -> Option<PhoneQr> {
    Some(PhoneQr {
        size: 33,
        modules: (0..33 * 33).map(|i| i % 3 == 0).collect(),
    })
}

#[test]
fn the_remote_opens_on_the_link_and_its_buttons_are_named_by_what_they_do() {
    let (bridge, _) = remote_panel(picture(), &["10.0.0.2"]);
    let scene = bridge.scene();
    assert_eq!(scene.title, "Phone remote control");
    let copy = by_number(&scene, first_number(RowId::RemoteAddress) + 6);
    assert_eq!(
        (copy.name.as_str(), copy.value.as_str()),
        ("Copy link", "http://192.168.1.5:4000/r/abc/")
    );
    let stop = by_number(&scene, first_number(RowId::RemoteStop) + 6);
    assert_eq!(stop.value, "10.0.0.2");
    let field = by_number(&scene, first_number(RowId::RemoteAddress) + 4);
    assert!(field.focused);
    assert_eq!(item(&scene, "Session code").value, "abc");
    assert_eq!(
        bridge.key(PanelKeyInput::Activate),
        PanelOutcome::Changed {
            row: RowId::RemoteAddress,
            index: 1
        }
    );
}

#[test]
fn the_qr_code_is_an_item_with_its_modules_and_a_size_that_is_not_the_cores_is_left_out() {
    let scene = remote_panel(picture(), &[]).0.scene();
    let qr = by_number(&scene, first_number(RowId::RemoteQr) + 11);
    let PanelItemKind::Qr { size, modules } = &qr.kind else {
        panic!("{qr:?}")
    };
    assert_eq!((*size, modules.len()), (33, 33 * 33));
    assert!(modules[0] && !modules[1] && modules[3]);
    assert_eq!(qr.rect.height, 164.0);
    assert_eq!(qr.role, Some(PanelRole::Text));
    let bad = remote_panel(
        Some(PhoneQr {
            size: 5,
            modules: vec![true; 25],
        }),
        &[],
    )
    .0
    .scene();
    assert!(matches!(
        by_number(&bad, qr.id).kind,
        PanelItemKind::Text { .. }
    ));
    let none = remote_panel(None, &[]).0.scene();
    assert!(matches!(
        by_number(&none, qr.id).kind,
        PanelItemKind::Text { .. }
    ));
}

#[test]
fn the_phones_that_connect_change_the_rows_and_the_picture_without_moving_the_focus() {
    let (bridge, host) = remote_panel(None, &[]);
    assert_eq!(
        by_number(&bridge.scene(), first_number(RowId::RemoteStop) + 6).value,
        "No phones connected"
    );
    host.allowing(|| {
        bridge.set_remote(
            "http://192.168.1.5:4000/r/abc/".into(),
            "abc".into(),
            picture(),
            vec!["10.0.0.2".into(), "10.0.0.3".into()],
        )
    });
    let scene = bridge.scene();
    assert_eq!(
        by_number(&scene, first_number(RowId::RemoteStop) + 6).value,
        "10.0.0.2\n10.0.0.3"
    );
    assert!(matches!(
        by_number(&scene, first_number(RowId::RemoteQr) + 11).kind,
        PanelItemKind::Qr { .. }
    ));
    assert!(by_number(&scene, first_number(RowId::RemoteAddress) + 4).focused);
}

// The host.

#[test]
fn the_host_is_asked_only_while_texts_come_and_never_by_what_the_user_does() {
    let (bridge, host) = settings_panel(400.0);
    let asked = host.calls();
    assert!(asked > 0);
    // Any measure outside a call that brings texts fails the host, so none of these may ask.
    let _ = bridge.scene();
    bridge.set_height(500.0);
    let _ = bridge.pointer_move(30.0, 100.0, true);
    bridge.pointer_down(30.0, 100.0);
    let _ = bridge.pointer_up(30.0, 100.0);
    bridge.wheel(30.0, 100.0, 40.0);
    for key in [
        PanelKeyInput::Down,
        PanelKeyInput::Right,
        PanelKeyInput::Tab { backwards: false },
        PanelKeyInput::Activate,
        PanelKeyInput::PageDown,
        PanelKeyInput::End,
    ] {
        let _ = bridge.key(key);
    }
    let _ = bridge.press(2);
    assert_eq!(host.calls(), asked);
}

#[test]
fn the_panel_is_locked_while_the_host_measures_so_a_host_that_called_back_would_wait_for_itself() {
    let (bridge, host) = remote_panel(None, &[]);
    host.locked.store(false, Ordering::SeqCst);
    host.allowing(|| {
        bridge.set_remote(
            "http://192.168.1.5:4000/r/abc/".into(),
            "abc".into(),
            None,
            vec!["10.0.0.2".into()],
        )
    });
    assert!(host.calls() > 0);
    assert!(host.locked.load(Ordering::SeqCst));
}

#[test]
fn a_panel_moves_to_another_thread_with_its_texts() {
    let (bridge, _) = settings_panel(900.0);
    let there = std::thread::spawn(move || bridge.scene().items.len())
        .join()
        .expect("the thread");
    assert!(there > 40);
}
