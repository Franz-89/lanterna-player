use super::*;

fn tree(e: ElemId) -> Vec<ElemId> {
    match e {
        ElemId::Root => vec![
            ElemId::Bar(WidgetId::PlayPause),
            ElemId::Bar(WidgetId::Seek),
            ElemId::SettingsPane,
        ],
        ElemId::SettingsPane => vec![
            ElemId::SettingsClose,
            ElemId::SettingRow(RowId::RememberPosition),
        ],
        _ => Vec::new(),
    }
}

fn parent(e: ElemId) -> Option<ElemId> {
    match e {
        ElemId::Root => None,
        ElemId::SettingsClose | ElemId::SettingRow(_) => Some(ElemId::SettingsPane),
        _ => Some(ElemId::Root),
    }
}

#[test]
fn navigation_walks_the_tree() {
    let go = |from, dir| navigate(from, dir, &parent, &tree);
    assert_eq!(
        go(ElemId::Root, NavigateDirection_FirstChild),
        Some(ElemId::Bar(WidgetId::PlayPause))
    );
    assert_eq!(
        go(ElemId::Root, NavigateDirection_LastChild),
        Some(ElemId::SettingsPane)
    );
    assert_eq!(
        go(
            ElemId::Bar(WidgetId::PlayPause),
            NavigateDirection_NextSibling
        ),
        Some(ElemId::Bar(WidgetId::Seek))
    );
    assert_eq!(
        go(
            ElemId::Bar(WidgetId::PlayPause),
            NavigateDirection_PreviousSibling
        ),
        None
    );
    assert_eq!(
        go(
            ElemId::SettingRow(RowId::RememberPosition),
            NavigateDirection_Parent
        ),
        Some(ElemId::SettingsPane)
    );
    assert_eq!(
        go(
            ElemId::SettingRow(RowId::RememberPosition),
            NavigateDirection_NextSibling
        ),
        None
    );
    assert_eq!(go(ElemId::Root, NavigateDirection_Parent), None);
    assert_eq!(
        go(ElemId::Bar(WidgetId::Seek), NavigateDirection_FirstChild),
        None
    );
}

#[test]
fn runtime_ids_are_unique() {
    use lanterna_core::panels::photo_edit::PartId;
    let ids = [
        ElemId::Root,
        ElemId::Bar(WidgetId::PlayPause),
        ElemId::Bar(WidgetId::Close),
        ElemId::SettingsPane,
        ElemId::SettingsClose,
        ElemId::SettingRow(RowId::AudioLanguage),
        ElemId::SettingRow(RowId::SeekStep),
        ElemId::SettingRow(RowId::TranslationModel),
        ElemId::SettingRow(RowId::GraphicsCard),
        ElemId::SettingRow(RowId::ProcessorCheck),
        ElemId::SettingSegment(RowId::SubtitleMode, 1),
        ElemId::SettingSegment(RowId::TranslationModel, 2),
        ElemId::AboutPane,
        ElemId::AboutClose,
        ElemId::AboutVersion,
        ElemId::AboutLicences,
        ElemId::AboutNotices,
        ElemId::AboutItem(0),
        ElemId::AboutItem(40),
        ElemId::ShortcutsPane,
        ElemId::ShortcutsClose,
        ElemId::ShortcutsItem(0),
        ElemId::ShortcutsItem(60),
        ElemId::GearPane,
        ElemId::GearBack(20_000),
        ElemId::GearRow(20_001),
        ElemId::GearRow(20_020),
        ElemId::EditPane,
        ElemId::EditPart(PartId::Title),
        ElemId::EditPart(PartId::CropFrame),
        ElemId::EditPart(PartId::PageBack),
    ];
    let mut codes: Vec<i32> = ids.iter().map(|i| i.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), ids.len());
}

#[test]
fn no_two_controls_share_a_number() {
    let outside_the_bar = [
        WidgetId::OpenFile,
        WidgetId::Convert,
        WidgetId::Skip,
        WidgetId::NextPlay,
        WidgetId::Recent(0),
    ];
    let mut codes: Vec<i32> = WidgetId::BAR
        .into_iter()
        .chain(outside_the_bar)
        .map(|id| ElemId::Bar(id).code())
        .collect();
    let all = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), all);
}
