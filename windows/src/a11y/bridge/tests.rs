use std::sync::Arc;

use super::settings::settings_elem_children;
use super::settings::settings_elem_info;
use super::settings::settings_elem_parent;
use crate::panels::settings::settings_panel::RowId;
use lanterna_core::Settings;

use super::*;
use crate::panels::settings::settings_panel::{ModelsView, PanelKind, rows_panel, rows_with};
use lanterna_core::speech::model_policy::{CpuInfo, GIB, Gpu, GpuInfo, Hardware};

fn make_hw(gpu: Gpu, vram: u64) -> Arc<Hardware> {
    Arc::new(Hardware {
        gpu: GpuInfo {
            kind: gpu,
            name: if gpu == Gpu::None {
                String::new()
            } else {
                "Card".into()
            },
            vram,
            index: 0,
        },
        cpu: CpuInfo {
            name: "Ryzen".into(),
            logical: 12,
            avx2: true,
            ram_total: 16 * GIB,
        },
    })
}

#[test]
fn uia_providers_survive_a_row_rebuild() {
    let s = Settings::default();
    let gpu_view = ModelsView::from_hardware(Some(make_hw(Gpu::Discrete, 12 * GIB)), 8 * GIB, None);
    let cpu_view = ModelsView::from_hardware(Some(make_hw(Gpu::None, 0)), 8 * GIB, None);

    let mut panel = rows_panel(PanelKind::Settings, rows_with(&s, &gpu_view), 700.0);
    let translate_auto = ElemId::SettingRow(RowId::TranslateAuto);
    let tr_light = ElemId::SettingSegment(RowId::TranslationModel, 1);
    let proc_check = ElemId::SettingRow(RowId::ProcessorCheck);

    let before_code = translate_auto.code();
    let (before_info, _) =
        settings_elem_info(&panel, translate_auto).expect("TranslateAuto present");
    assert_eq!(
        before_info.automation_id,
        format!("Setting{}", RowId::TranslateAuto as usize)
    );
    assert!(
        settings_elem_info(&panel, proc_check).is_none(),
        "ProcessorCheck absent on 12 GiB GPU"
    );
    assert_eq!(settings_elem_parent(&panel, proc_check), None);

    // Rebuild with ProcessorCheck inserted directly before TranslateAuto.
    panel.set_rows(rows_with(&s, &cpu_view));
    assert_eq!(translate_auto.code(), before_code);
    let (after_info, _) =
        settings_elem_info(&panel, translate_auto).expect("TranslateAuto still resolves to itself");
    assert_eq!(after_info.name, before_info.name);
    assert_eq!(after_info.automation_id, before_info.automation_id);
    assert_eq!(
        settings_elem_parent(&panel, tr_light),
        Some(ElemId::SettingRow(RowId::TranslationModel))
    );
    let (proc_info, _) =
        settings_elem_info(&panel, proc_check).expect("ProcessorCheck now available");
    assert_eq!(
        proc_info.automation_id,
        format!("Setting{}", RowId::ProcessorCheck as usize)
    );
    assert!(settings_elem_children(&panel, ElemId::SettingsPane).contains(&proc_check));

    // Rebuild back without ProcessorCheck: its provider becomes unavailable, never aliasing TranslateAuto.
    panel.set_rows(rows_with(&s, &gpu_view));
    assert!(
        settings_elem_info(&panel, proc_check).is_none(),
        "vanished row must be unavailable"
    );
    assert_eq!(settings_elem_parent(&panel, proc_check), None);
    assert!(settings_elem_children(&panel, proc_check).is_empty());
    assert_eq!(
        settings_elem_info(&panel, translate_auto)
            .unwrap()
            .0
            .automation_id,
        before_info.automation_id
    );
}

#[test]
fn a_disabled_segment_is_reported_not_enabled_nor_focusable() {
    let s = Settings::default();
    // 6 GiB discrete GPU: TranslationModel Accurate (choice 2) is disabled; Auto (0) and Light (1) enabled.
    let view_6gb = ModelsView::from_hardware(Some(make_hw(Gpu::Discrete, 6 * GIB)), 8 * GIB, None);
    let panel_6gb = rows_panel(PanelKind::Settings, rows_with(&s, &view_6gb), 700.0);

    let (disabled_seg, disabled_rect) = settings_elem_info(
        &panel_6gb,
        ElemId::SettingSegment(RowId::TranslationModel, 2),
    )
    .unwrap();
    assert!(!disabled_seg.enabled);
    assert!(!disabled_seg.focusable);
    assert_eq!(disabled_seg.selected, Some(false));
    assert!(!disabled_seg.focused);
    assert!(disabled_rect.is_some());

    let (enabled_seg, _) = settings_elem_info(
        &panel_6gb,
        ElemId::SettingSegment(RowId::TranslationModel, 0),
    )
    .unwrap();
    assert!(enabled_seg.enabled);
    assert!(enabled_seg.focusable);
    assert_eq!(enabled_seg.selected, Some(true));

    // Info row (GraphicsCard) is never focusable.
    let (gpu_info, _) =
        settings_elem_info(&panel_6gb, ElemId::SettingRow(RowId::GraphicsCard)).unwrap();
    assert_eq!(gpu_info.role, Role::Text);
    assert!(!gpu_info.focusable);
    assert!(!gpu_info.focused);

    // No GPU: SpeechModel Accurate (choice 1) is disabled and not focusable.
    let view_no_gpu = ModelsView::from_hardware(Some(make_hw(Gpu::None, 0)), 8 * GIB, None);
    let panel_no_gpu = rows_panel(PanelKind::Settings, rows_with(&s, &view_no_gpu), 700.0);
    let (speech_acc, _) =
        settings_elem_info(&panel_no_gpu, ElemId::SettingSegment(RowId::SpeechModel, 1)).unwrap();
    assert!(!speech_acc.enabled);
    assert!(!speech_acc.focusable);
    assert_eq!(speech_acc.selected, Some(false));
}

#[test]
fn bar_elem_ids_have_distinct_codes() {
    let ids = [
        ElemId::Bar(WidgetId::Previous),
        ElemId::Bar(WidgetId::PlayPause),
        ElemId::Bar(WidgetId::Next),
        ElemId::Bar(WidgetId::Elapsed),
        ElemId::Bar(WidgetId::Seek),
        ElemId::Bar(WidgetId::Total),
        ElemId::Bar(WidgetId::Mute),
        ElemId::Bar(WidgetId::Volume),
        ElemId::Bar(WidgetId::Subtitles),
        ElemId::Bar(WidgetId::Settings),
        ElemId::Bar(WidgetId::Pip),
        ElemId::Bar(WidgetId::Cast),
        ElemId::Bar(WidgetId::Fullscreen),
    ];
    let mut codes: Vec<i32> = ids.iter().map(|id| id.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), ids.len());
}

#[test]
fn gear_panel_exposes_menu_items_values_selected_and_expand_collapse() {
    use super::gear::{gear_elem_children, gear_elem_info, gear_elem_parent, gear_part};
    use crate::menus::menu::{MenuFacts, MenuState, TrackItem};
    use crate::panels::gear::gear_panel::{GearKey, GearPage, GearPanel};
    use crate::strings;

    strings::set_language(strings::Lang::En);
    let state = MenuState {
        facts: MenuFacts {
            has_media: true,
            ..MenuFacts::default()
        },
        speed: 1.25,
        subtitles: vec![TrackItem {
            id: 10,
            label: "English".into(),
        }],
        subtitle_current: Some(10),
        ..MenuState::default()
    };
    let mut panel = GearPanel::new(&state, 400.0, None, true);

    let (pane_info, _) = gear_elem_info(&panel, ElemId::GearPane).unwrap();
    assert_eq!(pane_info.role, Role::Menu);
    let root_children = gear_elem_children(&panel, ElemId::GearPane);
    assert_eq!(root_children.len(), 3);
    let speed = root_children[0];
    let (speed_info, _) = gear_elem_info(&panel, speed).unwrap();
    assert_eq!(
        speed_info.name,
        strings::accessibility_time(strings::menu_speed(), &strings::speed_label(1.25))
    );
    assert_eq!(speed_info.role, Role::MenuItem);
    assert_eq!(speed_info.value.as_deref(), Some("1.25×"));
    assert_eq!(speed_info.expand_collapse, Some(false));
    assert_eq!(speed_info.selected, None);
    assert!(speed_info.focused);

    // Open Speed sub-panel
    panel.key(GearKey::Right, &state);
    assert_eq!(panel.view, GearPage::Speed);
    assert_eq!(gear_elem_children(&panel, ElemId::GearPane), vec![speed]);
    assert_eq!(
        gear_elem_info(&panel, speed).unwrap().0.expand_collapse,
        Some(true)
    );
    assert!(gear_part(&panel, speed).is_none());
    assert!(gear_elem_info(&panel, root_children[1]).is_none());
    let sub_children = gear_elem_children(&panel, speed);
    let back = ElemId::GearBack(panel.back_id);
    assert_eq!(sub_children[0], back);
    assert_eq!(gear_elem_parent(&panel, back), Some(speed));
    let (back_info, _) = gear_elem_info(&panel, back).unwrap();
    assert_eq!(back_info.role, Role::Button);
    assert_eq!(back_info.value.as_deref(), Some(strings::menu_speed()));

    let checked_idx = panel
        .items
        .iter()
        .position(|it| it.checked() == Some(true))
        .unwrap();
    let choice = ElemId::GearRow(panel.item_id(checked_idx).unwrap());
    assert_eq!(gear_elem_parent(&panel, choice), Some(speed));
    let (choice_info, _) = gear_elem_info(&panel, choice).unwrap();
    assert_eq!(choice_info.role, Role::MenuItem);
    assert_eq!(choice_info.selected, Some(true));
    assert_eq!(choice_info.expand_collapse, None);
    assert!(choice_info.focused);
    panel.close_subpanel(GearPage::Speed, &state);
    assert_eq!(
        gear_elem_info(&panel, speed).unwrap().0.expand_collapse,
        Some(false)
    );
    assert!(gear_elem_info(&panel, choice).is_none());
    assert!(gear_part(&panel, back).is_none());
}

#[test]
fn gear_refresh_reports_value_name_and_checked_choice_changes() {
    use super::gear::gear_elem_info;
    use crate::a11y::events::{Change, Snapshot, changes};
    use crate::menus::menu::{MenuFacts, MenuState, SleepMenu};
    use crate::panels::gear::gear_panel::{GearPage, GearPanel};
    use lanterna_core::media::sleep::SleepSetting;

    let mut state = MenuState {
        facts: MenuFacts {
            has_media: true,
            ..MenuFacts::default()
        },
        speed: 1.0,
        sleep: SleepMenu {
            setting: SleepSetting::Minutes(30),
            minutes_left: Some(12),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut panel = GearPanel::new(&state, 500.0, None, true);
    let snap = |p: &GearPanel, id: ElemId| Snapshot::of(id, &gear_elem_info(p, id).unwrap().0);
    let sleep = ElemId::GearRow(panel.item_id(2).unwrap());
    let before = snap(&panel, sleep);
    state.sleep.minutes_left = Some(11);
    panel.refresh(&state);
    let after = snap(&panel, sleep);
    let events = changes(&[before], &[after]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Change::Name { id, .. } if *id == sleep))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Change::TextValue { id, .. } if *id == sleep))
    );

    panel.open_subpanel(GearPage::Speed, &state);
    let selected = match panel.focus {
        crate::panels::gear::gear_panel::Stop::Item(i) => {
            ElemId::GearRow(panel.item_id(i).unwrap())
        }
        _ => panic!("a speed is checked"),
    };
    let before = snap(&panel, selected);
    state.speed = 1.5;
    panel.refresh(&state);
    let after = snap(&panel, selected);
    assert_eq!(
        changes(&[before], &[after]),
        vec![Change::Selected {
            id: selected,
            old: true,
            new: false
        }]
    );
}

#[test]
fn a_layer_row_of_a_model_gear_is_a_switch_that_a_screen_reader_hears_change() {
    use super::gear::{gear_elem_info, gear_part};
    use crate::a11y::events::{Change, Snapshot, changes};
    use crate::menus::menu::{MenuFacts, MenuState};
    use crate::panels::gear::gear_panel::{GearPanel, Outcome, Part};
    use lanterna_core::ModelViewState;
    use lanterna_core::media::profile::MediaProfile;
    use lanterna_core::model3d::{ModelLayer, ModelLayers};

    let state = |layers| MenuState {
        facts: MenuFacts {
            has_media: true,
            profile: MediaProfile::for_kind(lanterna_core::MediaKind::Model),
            model: Some(ModelViewState {
                wireframe: false,
                triangles: true,
                auto_rotate: false,
                layers,
                available: ModelLayers::only(ModelLayer::Color).with(ModelLayer::Glow),
            }),
            ..MenuFacts::default()
        },
        ..MenuState::default()
    };
    let mut panel = GearPanel::new(
        &state(ModelLayers::only(ModelLayer::Color)),
        500.0,
        None,
        true,
    );
    let rows: Vec<_> = (0..panel.items.len())
        .map(|i| ElemId::GearRow(panel.item_id(i).unwrap()))
        .collect();
    assert_eq!(rows.len(), 2, "colour and glow");
    let info = |p: &GearPanel, id| gear_elem_info(p, id).unwrap().0;
    // A switch has a toggle state and no selection; it can be invoked like any row.
    let (colour, glow) = (info(&panel, rows[0]), info(&panel, rows[1]));
    assert_eq!((colour.toggle, glow.toggle), (Some(true), Some(false)));
    assert!(colour.selected.is_none() && glow.invoke);
    assert!(gear_part(&panel, rows[1]).is_some());
    // Pressing it asks the app to switch, and the row keeps its identity when the state changes.
    let on = state(ModelLayers::ALL);
    assert!(matches!(
        panel.click(Part::Item(1), &on),
        Outcome::Switch(_)
    ));
    let before = Snapshot::of(rows[1], &glow);
    panel.refresh(&on);
    assert_eq!(
        panel.item_id(1),
        Some(match rows[1] {
            ElemId::GearRow(id) => id,
            _ => unreachable!(),
        })
    );
    let after = Snapshot::of(rows[1], &info(&panel, rows[1]));
    assert_eq!(
        changes(&[before], &[after]),
        vec![Change::Toggle {
            id: rows[1],
            old: false,
            new: true
        }]
    );
}

#[test]
fn the_seek_bar_reads_its_position_of_the_duration_in_whole_seconds() {
    use crate::strings;

    strings::set_language(strings::Lang::En);
    assert_eq!(super::bar::seek_value(83.9, 600.0), "01:23 of 10:00");
    assert_eq!(super::bar::seek_value(5.0, 0.0), "00:00 of 00:00");
    strings::set_language(strings::Lang::It);
    assert_eq!(super::bar::seek_value(83.0, 600.0), "01:23 di 10:00");
    strings::set_language(strings::Lang::En);
}
