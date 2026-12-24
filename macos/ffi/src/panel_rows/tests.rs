use super::*;
use crate::strings::{Lang, set_language};
use lanterna_core::speech::TranslationChoice;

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

fn row(rows: &[PanelRow], id: RowId) -> &PanelRow {
    rows.iter().find(|r| r.id == id).expect("the row")
}

#[test]
fn a_mac_is_told_what_its_translation_models_can_do_in_its_own_words() {
    set_language(Lang::En);
    let settings = lanterna_core::Settings {
        translation_choice: TranslationChoice::Accurate,
        ..Default::default()
    };
    let rows = |hardware| settings_rows(settings.clone().into(), hardware, 0);

    let all = rows(mac(
        "Apple M2 Pro",
        ModelAvailability::Available,
        ModelAvailability::Available,
    ));
    assert_eq!(
        row(&all, RowId::GraphicsCard).control,
        PanelControl::Info {
            value: "Apple M2 Pro \u{b7} 16 GB".into()
        }
    );
    assert!(!all.iter().any(|r| r.id == RowId::ProcessorCheck));
    assert!(!all.iter().any(|r| r.id == RowId::AutoUpdate));

    let missing = ModelAvailability::NoAppleChip;
    let intel = rows(mac("", missing, missing));
    let model = row(&intel, RowId::TranslationModel);
    let detail = model.detail.as_deref().expect("why neither can run");
    assert_eq!(detail.matches("Apple chip").count(), 2, "{detail}");
    let PanelControl::Segmented {
        selected,
        disabled,
        stored,
        ..
    } = &model.control
    else {
        panic!("{:?}", model.control)
    };
    assert_eq!((*selected, *stored), (0, Some(2)), "Automatic stands in");
    assert_eq!(disabled, &[false, true, true]);
}

#[test]
fn a_choice_gives_the_new_settings_and_a_button_none() {
    let settings: Settings = lanterna_core::Settings::default().into();
    let changed = settings_after_choice(settings.clone(), RowId::SeekStep, 1).expect("a change");
    assert_eq!(changed.seek_step_secs, 10);
    assert_eq!(settings_after_choice(changed, RowId::SeekStep, 1), None);
    assert_eq!(settings_after_choice(settings, RowId::SpeechSpace, 1), None);
}

#[test]
fn the_picture_facts_make_the_round_trip() {
    set_language(Lang::En);
    let facts = [
        lanterna_core::InfoRow {
            field: lanterna_core::InfoField::FileName,
            value: lanterna_core::InfoValue::Text("a.jpg".into()),
        },
        lanterna_core::InfoRow {
            field: lanterna_core::InfoField::Location,
            value: lanterna_core::InfoValue::Present,
        },
    ];
    let rows = image_info_rows(facts.map(InfoRow::from).to_vec());
    let ids: Vec<_> = rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, [RowId::ImageInfoName, RowId::ImageInfoLocation]);
}
