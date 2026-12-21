use std::sync::Arc;

use super::settings::settings_elem_children;
use super::settings::settings_elem_info;
use super::settings::settings_elem_parent;
use crate::panels::settings::settings_panel::RowId;
use crate::panels::settings::settings_panel::SettingsPanel;
use lanterna_core::Settings;

use super::*;
use crate::panels::settings::settings_panel::{ModelsView, UpdateCheckStatus, rows_with};
use crate::speech::gpu::{CpuInfo, GIB, GpuInfo, Hardware};
use crate::speech::logic::Gpu;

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

    let mut panel = SettingsPanel::new(
        rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_view),
        700.0,
    );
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
    panel.set_rows(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &cpu_view));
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
    panel.set_rows(rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &gpu_view));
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
    let panel_6gb = SettingsPanel::new(
        rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &view_6gb),
        700.0,
    );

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
    let panel_no_gpu = SettingsPanel::new(
        rows_with(&s, true, 0, &UpdateCheckStatus::Idle, &view_no_gpu),
        700.0,
    );
    let (speech_acc, _) =
        settings_elem_info(&panel_no_gpu, ElemId::SettingSegment(RowId::SpeechModel, 1)).unwrap();
    assert!(!speech_acc.enabled);
    assert!(!speech_acc.focusable);
    assert_eq!(speech_acc.selected, Some(false));
}

#[test]
fn bar_elem_ids_have_distinct_codes() {
    let ids = [
        ElemId::Bar(WidgetId::PlayPause),
        ElemId::Bar(WidgetId::Next),
        ElemId::Bar(WidgetId::Time),
        ElemId::Bar(WidgetId::Seek),
        ElemId::Bar(WidgetId::Chapter),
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
